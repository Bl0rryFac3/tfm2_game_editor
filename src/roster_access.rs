//! Dashboard help follows the semantic control, never a reusable click slot.
//! Input remains with the game's text field in every editing workspace.
use super::*;

#[derive(Clone, Copy)]
struct Tip {
    order: u8,
    title: &'static str,
    detail: &'static str,
}

// Opt in only to navigation and opening a local draft. In particular a newly
// added action cannot acquire keyboard activation merely by being visible.
fn tip(action: Input) -> Option<Tip> {
    use Input::*;
    let (order, title, detail) = match action {
        Tab(0) => (0, "stats", "tip_stats"),
        Group(Section::Traits) => (1, "tab_traits", "tip_traits"),
        Group(Section::Hidden) => (2, "tab_hidden", "tip_hidden"),
        Tab(2) => (3, "positions", "tip_roles"),
        Group(Section::Mastery) => (4, "tab_mastery", "tip_mastery"),
        Tab(3) => (5, "comparison", "tip_peers"),
        Tab(4) => (6, "rv_progress", "tip_progress"),
        Tab(5) => (7, "contracts", "tip_terms"),
        Tab(6) => (8, "pf_details", "pf_tip"),
        Edit => (8, "rv_edit", "tip_edit"),
        Group(Section::Positions) => (8, "rv_roles_edit", "tip_roles"),
        Tab(1) => (9, "rv_style", "tip_style"),
        Toggle => (10, "rv_range", "tip_range"),
        Compare(_) => (11, "rv_compare", "tip_radar"),
        Profile => (12, "rv_profile", "tip_profile"),
        Overlay(_) => (13, "rv_compare", "tip_overlay"),
        Progress(Track::Training) => (14, "tr_xp", "tr_tip"),
        Progress(Track::Mastery) => (14, "tab_mastery", "tip_progress"),
        Progress(Track::Career) => (14, "ca_tab", "ca_tip"),
        CareerValues(_) => (14, "ca_values", "ca_toggle"),
        FilterMastery => (14, "mp_changes", "mp_help"),
        TrackerPage(_) => (14, "rv_progress", "tip_pages"),
        Club => (15, "cb_open", "tip_club"),
        Scouting => (15, "sc_title", "sc_tip"),
        Sidebar(true) => (16, "roster_source", "tip_side"),
        Sidebar(false) => (16, "rv_tools", "tip_side"),
        Tool(t) => (16, t.label(), "tip_tools"),
        Back => (16, "ws_title", "tip_tools"),
        Language => (17, "tip_language", "tip_locale"),
        Refresh => (18, "rv_refresh", "tip_refresh"),
        Page(_) => (19, "roster_source", "tip_player"),
        RailPage(_) | PeerPage(_) => (20, "rv_squad", "tip_rail"),
        Player(_) => (21, "roster_source", "tip_player"),
        Pick(_) => (22, "rv_peers", "tip_pick"),
        _ => return None,
    };
    Some(Tip {
        order,
        title,
        detail,
    })
}

impl View {
    fn focusable(&self) -> Vec<Input> {
        let mut options = Vec::new();
        if self.editing() || self.data.is_none() {
            return options;
        }
        for &control in &self.slots {
            if tip(control).is_some() && !options.contains(&control) {
                options.push(control);
            }
        }
        // Stable order within a group (e.g. players in displayed order).
        options.sort_by_key(|c| tip(*c).map(|t| t.order));
        options
    }

    pub(in crate::client) fn dashboard_key(&self, name: &str) -> Option<Input> {
        if self.editing() || self.data.is_none() {
            return None;
        }
        match name {
            "Tab" | "Down" | "ArrowDown" => Some(Input::Tips(true)),
            "Up" | "ArrowUp" => Some(Input::Tips(false)),
            "Enter" | "Return" | "NumpadEnter" => self
                .focus
                .filter(|k| tip(*k).is_some() && self.slots.contains(k)),
            "Escape" | "Esc" | "Backspace" | "BackSpace" if self.focus.is_some() => {
                Some(Input::EndTips)
            }
            _ => editing::key(name),
        }
    }

    pub(in crate::client) fn handle_tips(&mut self, action: Input) -> bool {
        let old = self.focus.take();
        match action {
            Input::Tips(next) => {
                let keys = self.focusable();
                if !keys.is_empty() {
                    let index = old
                        .and_then(|k| keys.iter().position(|t| *t == k))
                        .map(|i| step(i, keys.len(), next))
                        .unwrap_or(if next { 0 } else { keys.len() - 1 });
                    self.focus = Some(keys[index]);
                }
                true
            }
            Input::EndTips => true,
            _ => false,
        }
    }

    // A fixed help area leaves the chart and all editing/identity fields visible.
    // The SDK exposes key events and hover styling but no cursor-hit query.
    pub(super) fn draw_tip(&self, u: &mut Ui, l: Locale, d: &Snapshot) -> bool {
        let Some(control) = self.focus.filter(|_| !self.editing()) else {
            return false;
        };
        let Some(t) = tip(control) else { return false };

        let title = match control {
            Input::Pick(id) | Input::Player(id) | Input::Overlay(Some(id)) => {
                let Some(m) = d.members.iter().find(|m| m.id == id) else {
                    return false;
                };
                format!("#{}  {}", id, m.name)
            }
            Input::Overlay(None) => l.text("rv_mean").into(),
            Input::Page(next)
            | Input::Compare(next)
            | Input::RailPage(next)
            | Input::PeerPage(next)
            | Input::TrackerPage(next) => {
                format!("{}  {}", l.text(t.title), if next { ">" } else { "<" })
            }
            _ => l.text(t.title).into(),
        };
        u.block(789, 94, 398, 50, INK, 8);
        u.left(806, 100, 381, 41, 23, GOLD, title);
        u.left(806, 145, 572, 36, 20, TEXT, l.text(t.detail));
        u.left(806, 184, 572, 32, 18, SOFT, l.text("tip_keys"));
        true
    }

    pub(super) fn add_tip_controls(&self, u: &mut Ui) {
        u.button(1194, 100, 56, 41, "<", false, Input::Tips(false));
        u.button(1258, 100, 56, 41, ">", false, Input::Tips(true));
        u.button(1322, 100, 56, 41, "×", false, Input::EndTips);
    }

    pub(in crate::client) fn showing_tips(&self) -> bool {
        self.focus.is_some() && !self.editing()
    }

    // Replacing only this non-interactive layer keeps the native chart,
    // portrait, icon lookups and 80 hit slots intact on repeated Tab presses.
    fn tip_layer(&self, l: Locale) -> Option<Ui> {
        let control = self.focus?;
        let i = self.slots.iter().position(|c| *c == control)?;
        let rect = *self.tip_rects.get(i)?;
        let mut u = Ui::new(self.scale);
        u.src = String::from("guide:empty {width:100%;height:100%;ignore_event:true;");
        if !self.draw_tip(&mut u, l, self.data.as_deref()?) {
            return None;
        }
        u.outline(rect);
        u.src.push('}');
        Some(u)
    }

    pub(in crate::client) fn paint_tip(&self, ctx: &mut StableClient<'_>, l: Locale) -> bool {
        let Some(layer) = self.tip_layer(l) else {
            return false;
        };
        let path = format!("{BASE}.guide");
        if ctx.ui_exists(&path) && !ctx.ui_remove_node(&path) {
            return false;
        }
        ctx.ui_spawn_source(BASE, &layer.src)
            && layer
                .labels
                .into_iter()
                .all(|(id, text)| ctx.ui_set_text(&format!("{path}.{id}"), &text))
    }
}

impl Ui {
    fn outline(&mut self, [x, y, w, h]: [i32; 4]) {
        // The dark inner edge keeps gold discernible over the active mint tab.
        for (a, b, c, d) in [
            (x + 3, y + 3, w - 6, 2),
            (x + 3, y + h - 5, w - 6, 2),
            (x + 3, y + 3, 2, h - 6),
            (x + w - 5, y + 3, 2, h - 6),
        ] {
            self.block(a, b, c, d, INK, 1);
        }
        for (a, b, c, d) in [
            (x, y, w, 3),
            (x, y + h - 3, w, 3),
            (x, y, 3, h),
            (x + w - 3, y, 3, h),
        ] {
            self.block(a, b, c, d, GOLD, 2);
        }
    }
    pub(super) fn section(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        title: &str,
        active: bool,
        action: Input,
    ) {
        if active {
            self.block(x, y, w, h, "#8bf4dfff", 8);
        }
        self.mid(
            x + 4,
            y,
            w - 8,
            h,
            18,
            if active { INK } else { SOFT },
            title,
        );
        self.hit(x, y, w, h, action);
    }
    // The host can downsample a full logical canvas even at 720p. Lift the
    // logical type ramp first, then round once and constrain by line height.
    pub(super) fn type_size(&self, design: i32, height: usize) -> usize {
        let logical = match design {
            0..=17 => design + 3,
            18..=20 => design + 2,
            21..=26 => design + 1,
            _ => design,
        };
        let base = self.px(design) as usize;
        // Fractional UI scales can otherwise round a one-unit lift away.
        let wanted = (self.px(logical) as usize).max(base + usize::from(logical > design));
        wanted.min(height.saturating_sub(2).max(base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn roster() -> View {
        let mut v = View::default();
        v.load(
            Box::new(Snapshot {
                id: 1,
                team_id: Some(42),
                members: (1..=13)
                    .map(|id| Member {
                        id,
                        name: "Identical".to_owned(),
                        skills: [Some(80); 12],
                        roles: [Some(50); 5],
                    })
                    .collect(),
                ..Default::default()
            }),
            None,
        );
        v.slots = vec![
            Input::Language,
            Input::Tab(0),
            Input::Tab(3),
            Input::Tab(0),
            Input::Player(2),
            Input::Player(3),
        ];
        v
    }
    #[test]
    fn visible_destinations_cycle_once_by_action_in_both_directions() {
        let mut v = roster();
        assert_eq!(v.dashboard_key("Return"), None);
        assert_eq!(
            v.focusable(),
            vec![
                Input::Tab(0),
                Input::Tab(3),
                Input::Language,
                Input::Player(2),
                Input::Player(3)
            ]
        );
        for i in v.focusable() {
            assert!(v.handle_tips(v.dashboard_key("Tab").unwrap()));
            assert_eq!(v.dashboard_key("Enter"), Some(i));
        }
        v.handle_tips(v.dashboard_key("Down").unwrap());
        assert_eq!(v.focus, Some(Input::Tab(0)));
        v.handle_tips(v.dashboard_key("ArrowUp").unwrap());
        assert_eq!(v.focus, Some(Input::Player(3)));
        assert!(v.handle_tips(v.dashboard_key("BackSpace").unwrap()));
        assert_eq!(v.dashboard_key("Enter"), None);
        assert_eq!(v.dashboard_key("Backspace"), Some(Input::Back));
    }
    #[test]
    fn no_keyboard_consent_write_undo_or_discard_even_with_injected_focus() {
        let mut v = roster();
        v.slots = vec![
            Input::Apply,
            Input::Confirm,
            Input::ConfirmDiscard,
            Input::Arm,
            Input::Sign,
            Input::Release,
            Input::Preview,
            Input::Undo,
            Input::Discard,
            Input::DeletePreset,
            Input::Restore,
            Input::StepMax,
            Input::Terms,
            Input::Pin,
            Input::ClearMastery,
            Input::PinTraining,
            Input::ClearTraining,
            Input::Leave,
            Input::Slot(1),
        ];
        assert!(v.focusable().is_empty());
        for k in v.slots.clone() {
            v.focus = Some(k);
            assert_eq!(v.dashboard_key("Return"), None);
        }
    }
    #[test]
    fn stale_or_departed_control_cannot_be_activated() {
        let mut v = roster();
        v.focus = Some(Input::Player(3));
        v.slots.retain(|k| *k != Input::Player(3));
        assert_eq!(v.dashboard_key("Enter"), None);
        assert!(v.tip_layer(Locale::Japanese).is_none());
        v.focus = Some(Input::Player(2));
        v.load(Box::new(Snapshot::default()), None);
        assert!(!v.showing_tips());
        assert_eq!(v.dashboard_key("Enter"), None);
        v.reset_workspace();
        assert_eq!(v.dashboard_key("Tab"), None);
    }
    #[test]
    fn draft_owns_keyboard_even_when_tips_were_open() {
        let mut v = roster();
        v.handle_tips(Input::Tips(true));
        v.handle(Input::Edit);
        assert!(v.editing());
        for k in [
            "Tab",
            "Up",
            "Down",
            "ArrowLeft",
            "Enter",
            "Return",
            "Backspace",
            "0",
            "Escape",
        ] {
            assert_eq!(v.dashboard_key(k), None);
        }
        assert!(v.focusable().is_empty());
        assert!(v.guarded_preview().is_none());
    }
    #[test]
    fn small_styles_grow_within_native_line_height() {
        for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.), (1024., 600.)] {
            let u = Ui::new(View::scaling(w, h));
            for base in 15..=22 {
                let height = u.px(32) as usize;
                let size = u.type_size(base, height);
                assert!(size > u.px(base) as usize && size + 2 <= height);
            }
            assert_eq!(u.type_size(38, 56), u.px(38) as usize);
            assert_eq!(u.type_size(17, u.px(17) as usize), u.px(17) as usize);
        }
    }
    #[test]
    fn guides_are_localized_and_fit_each_target_size() {
        let mut v = roster();
        let actions = [
            Input::Tab(0),
            Input::Tab(1),
            Input::Tab(2),
            Input::Tab(3),
            Input::Tab(4),
            Input::Tab(5),
            Input::Tab(6),
            Input::Edit,
            Input::Group(Section::Traits),
            Input::Group(Section::Mastery),
            Input::Group(Section::Positions),
            Input::Group(Section::Hidden),
            Input::Toggle,
            Input::Compare(true),
            Input::Profile,
            Input::Overlay(Some(2)),
            Input::TrackerPage(true),
            Input::Club,
            Input::Scouting,
            Input::Back,
            Input::Language,
            Input::Refresh,
            Input::Page(true),
            Input::RailPage(true),
            Input::Player(3),
            Input::Pick(2),
        ];
        v.slots = actions.to_vec();
        v.tip_rects = vec![[400, 500, 90, 60]; actions.len()];
        for l in Locale::ALL {
            for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
                v.scale = View::scaling(w, h);
                for key in actions {
                    v.focus = Some(key);
                    let layer = v.tip_layer(l).unwrap();
                    let t = tip(key).unwrap();
                    assert_eq!(layer.labels[1].1, l.text(t.detail), "{key:?} {l:?} {w}");
                    assert_eq!(layer.labels[2].1, l.text("tip_keys"));
                    assert!(!layer.labels.iter().any(|(_, s)| s.starts_with("tip_")));
                    assert!(layer.buttons.is_empty());
                    assert_eq!(layer.id, 9);
                    if l != Locale::English {
                        assert_ne!(l.text(t.detail), Locale::English.text(t.detail));
                    }
                }
            }
        }
    }
    #[test]
    fn focus_is_independent_of_peer_owner_and_display_name() {
        let mut v = roster();
        v.handle(Input::Tab(3));
        v.slots = vec![Input::Pick(2), Input::Pick(3)];
        v.tip_rects = vec![[40, 44, 80, 33], [40, 92, 80, 33]];
        v.scale = 1.;
        v.handle_tips(Input::Tips(false));
        assert_eq!(
            v.tip_layer(Locale::English).unwrap().labels[0].1,
            "#3  Identical"
        );
        let action = v.dashboard_key("Enter").unwrap();
        assert!(!v.handle_tips(action));
        assert_eq!(v.handle(action), None);
        assert_eq!(v.data.as_ref().unwrap().id, 1);
        assert_eq!(v.dashboard_key("Enter"), None);
    }
}

#[cfg(test)]
mod contrast {
    use super::*;
    fn luminance(rgb: &str) -> f64 {
        let channel = |i| {
            let n = u8::from_str_radix(&rgb[i..i + 2], 16).unwrap() as f64 / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }
    #[test]
    fn foregrounds_have_strong_contrast_on_their_actual_surfaces() {
        for (fg, bg) in [
            (TEXT, PANEL),
            (SOFT, PANEL),
            (MINT, "#1b4247ff"),
            (VIOLET, "#372f55ff"),
            (GOLD, INK),
            (INK, "#8bf4dfff"),
            (SOFT, "#22314aff"),
            (INK, MINT),
        ] {
            let (a, b) = (luminance(fg), luminance(bg));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.5, "{fg} {bg} {contrast}");
        }
    }
}
