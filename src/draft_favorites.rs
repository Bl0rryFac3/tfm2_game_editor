//! Saved search terms for the native ban/pick champion browser.
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api_stable::{ClientSceneKindV1, SceneKindV1, StableClient};

use crate::client::{button, game_locale};

const KEY: &str = "draft_favorite_queries_v1";

#[derive(Default)]
pub(crate) struct DraftFavorites {
    elapsed: AtomicU64,
}

impl DraftFavorites {
    pub(crate) fn update(&self, ctx: &mut StableClient<'_>, dt: u64) {
        if self.elapsed.fetch_add(dt, Ordering::Relaxed).saturating_add(dt) < 500_000 {
            return;
        }
        self.elapsed.store(0, Ordering::Relaxed);
        if ctx.client_scene_kind() != Some(ClientSceneKindV1::Match)
            && ctx.scene_kind() != Some(SceneKindV1::Exhibition) {
            return;
        }
        for parent in ["body", "main", "body.main", "body.match", "body.match.main"] {
            let search = format!("{parent}.champion_search");
            if !ctx.ui_exists(&search) { continue; }
            let root = format!("{parent}.editor_favorites");
            if ctx.ui_exists(&root) || !ctx.save_can_write() { return; }
            // The strip sits in the left margin beneath the header, outside the
            // native search, turn timer, and pick confirmation controls.
            let mut layout = String::from("editor_favorites:empty { x: 8px; y: 66px; width: 292px; height: 38px;");
            button(&mut layout, "save", (0, 0, 144, 34), false);
            button(&mut layout, "next", (148, 0, 144, 34), false);
            layout.push('}');
            if !ctx.ui_spawn_source(parent, &layout) { return; }
            for (id, toggle) in [("save", true), ("next", false)] {
                let control = format!("{root}.{id}");
                let search = search.clone();
                let locale = game_locale(ctx);
                ctx.ui_set_text(&format!("{control}.caption"), locale.text(if toggle { "draft_toggle_favorite" } else { "draft_next_favorite" }));
                if !ctx.ui_register_click(&control, "", move |ctx| {
                    let Some(query) = ctx.ui_text_edit_text(&search) else { return };
                    let query = query.trim();
                    let mut saved: Vec<String> = match ctx.save_get_string(KEY) {
                        Some(raw) => match serde_json::from_str(&raw) { Ok(list) => list, Err(_) => return },
                        None => Vec::new(),
                    };
                    if toggle {
                        if query.is_empty() || !ctx.save_can_write() { return; }
                        if let Some(index) = saved.iter().position(|term| term == query) {
                            saved.remove(index);
                        } else {
                            saved.push(query.to_owned());
                        }
                        if let Ok(raw) = serde_json::to_string(&saved) { ctx.save_set_string(KEY, &raw); }
                    } else if !saved.is_empty() {
                        let next = saved.iter().position(|term| term == query)
                            .map_or(0, |current| (current + 1) % saved.len());
                        ctx.ui_set_text_edit_text(&search, &saved[next]);
                    }
                }) {
                    ctx.ui_remove_node(&root);
                    return;
                }
            }
            return;
        }
    }
}
