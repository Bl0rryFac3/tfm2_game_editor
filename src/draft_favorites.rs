//! Saved search terms for the native ban/pick champion browser.
use std::sync::{
    atomic::{AtomicU64, AtomicU8, Ordering},
    Arc,
};

use mod_api_stable::{ClientSceneKindV1, SceneKindV1, StableClient};

use crate::client::{button, game_locale};

const KEY: &str = "draft_favorite_queries_v1";

// The native search node survives swap. Check the phase again when consuming
// every deferred click, including clicks queued just before a transition.
fn search_active(search: Option<bool>, mut visible: impl FnMut(&str) -> bool) -> bool {
    search == Some(true)
        && !visible("swap")
        && !visible("phase_indicator")
        && !visible("coach_delegation_indicator")
        && !visible("stats_popup")
        && !visible("coach_dialogue_popup")
}

// Shared space in the native 100 px footer, below team names and clear of
// coach dialogue. Console tools reach x=324 and the first ban starts at 515.
const LEFT: usize = 336;
const TOP: usize = 40;
const WIDTH: usize = 166;
const HEIGHT: usize = 27;
const GAP: usize = 4;

fn favorites_layout() -> String {
    let mut layout = format!(
        "editor_favorites:empty {{ x: {LEFT}px; anchor_y: 1; y: -{}px; width: {WIDTH}px; height: {}px;",
        100 - TOP,
        HEIGHT * 2 + GAP
    );
    // Use the editor's paired button and caption colors. A native tertiary
    // background alone may stay white when switching from Light to Classic.
    button(&mut layout, "save", (0, 0, WIDTH, HEIGHT), true);
    button(&mut layout, "next", (0, HEIGHT + GAP, WIDTH, HEIGHT), true);
    layout.push('}');
    layout
}

#[derive(Default)]
pub(crate) struct DraftFavorites {
    elapsed: AtomicU64,
    pending: Arc<AtomicU8>,
}

impl DraftFavorites {
    pub(crate) fn update(&self, ctx: &mut StableClient<'_>, dt: u64) {
        // A native click callback has limited access to the career namespace.
        // Resolve the action on the next update with the full client context.
        let action = self.pending.swap(0, Ordering::Relaxed);
        if action == 0
            && self
                .elapsed
                .fetch_add(dt, Ordering::Relaxed)
                .saturating_add(dt)
                < 100_000
        {
            return;
        }
        self.elapsed.store(0, Ordering::Relaxed);
        if ctx.client_scene_kind() != Some(ClientSceneKindV1::Match)
            && ctx.scene_kind() != Some(SceneKindV1::Exhibition)
        {
            return;
        }
        for parent in ["body", "main", "body.main", "body.match", "body.match.main"] {
            let search = format!("{parent}.champion_search");
            let search_visible = ctx.ui_visible(&search);
            // Mount after the text editor. A child of the native bottom bar
            // loses the first click when the search field still has focus.
            let root = format!("{parent}.editor_favorites");
            let shown = ctx.ui_visible(&root);
            if search_visible.is_none() && shown.is_none() {
                continue;
            }
            let active = search_active(search_visible, |name| {
                ctx.ui_visible(&format!("{parent}.{name}")) == Some(true)
            }) && ctx.ui_visible("pause_ui") != Some(true)
                && ctx.save_can_write();
            if let Some(shown) = shown {
                if shown != active {
                    ctx.ui_set_visible(&root, active);
                } else if active && action != 0 {
                    self.handle(ctx, &search, &root, action == 1);
                }
                return;
            }
            if !active || !ctx.ui_spawn_source(parent, &favorites_layout()) {
                return;
            }
            for (id, toggle) in [("save", true), ("next", false)] {
                let control = format!("{root}.{id}");
                let pending = self.pending.clone();
                let locale = game_locale(ctx);
                ctx.ui_set_text(
                    &format!("{control}.caption"),
                    locale.text(if toggle {
                        "draft_toggle_favorite"
                    } else {
                        "draft_next_favorite"
                    }),
                );
                if !ctx.ui_register_click(&control, "", move |_| {
                    pending.store(if toggle { 1 } else { 2 }, Ordering::Relaxed);
                }) {
                    ctx.ui_remove_node(&root);
                    return;
                }
            }
            return;
        }
    }

    fn handle(&self, ctx: &mut StableClient<'_>, search: &str, root: &str, toggle: bool) {
        let query = ctx.ui_text_edit_text(search).unwrap_or_default();
        let query = query.trim();
        let mut saved: Vec<String> = match ctx.save_get_string(KEY) {
            Some(raw) => match serde_json::from_str(&raw) {
                Ok(list) => list,
                Err(_) => return,
            },
            None => Vec::new(),
        };
        let index = saved.iter().position(|term| term == query);
        if toggle {
            if query.is_empty() || !ctx.save_can_write() {
                return;
            }
            if let Some(index) = index {
                saved.remove(index);
            } else {
                saved.push(query.to_owned());
            }
            let Ok(raw) = serde_json::to_string(&saved) else {
                return;
            };
            if !ctx.save_set_string(KEY, &raw) {
                return;
            }
        } else if !saved.is_empty() {
            let next = index.map_or(0, |current| (current + 1) % saved.len());
            ctx.ui_set_text_edit_text(search, &saved[next]);
        }
        let locale = game_locale(ctx);
        let caption = format!("{} ({})", locale.text("draft_next_favorite"), saved.len());
        ctx.ui_set_text(&format!("{root}.next.caption"), &caption);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_click_requires_a_visible_search() {
        assert!(!search_active(None, |_| false));
        assert!(!search_active(Some(false), |_| false));
        assert!(search_active(Some(true), |_| false));
    }

    #[test]
    fn native_overlays_block_even_a_still_visible_search() {
        for overlay in [
            "swap",
            "phase_indicator",
            "coach_delegation_indicator",
            "stats_popup",
            "coach_dialogue_popup",
        ] {
            assert!(!search_active(Some(true), |node| node == overlay));
        }
    }

    #[test]
    fn buttons_clear_native_tools_names_and_bans() {
        // v0.8.0 layout.ui, layout_d.ui and layout_c.ui, relative to #bottom.
        for (tools_right, name_bottom, first_ban, footer_height) in [
            (224, 35, 515, 100),
            (224, 34, 515, 100),
            (324, 38, 515, 100),
        ] {
            assert!(LEFT > tools_right && LEFT + WIDTH < first_ban);
            assert!(TOP > name_bottom && TOP + 2 * HEIGHT + GAP < footer_height);
        }
        let layout = favorites_layout();
        assert_eq!(layout.matches(":color_icon_button").count(), 2);
        assert!(layout.contains("#save:"));
        assert!(layout.contains("#next:"));
    }
}
