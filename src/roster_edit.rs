//! Drafts live only in Design A. Use the same guarded requests as the main editor.
use super::*;
use crate::protocol::{Change, Edit, RecordKind, Request};
use serde_json::Value;
#[path = "roster_fields.rs"]
mod extended;
use extended::Sheet;

pub(super) fn key(s: &str) -> Option<Input> {
    match s {
        "Left" | "ArrowLeft" => Some(Input::Page(false)),
        "Right" | "ArrowRight" => Some(Input::Page(true)),
        "Backspace" | "BackSpace" => Some(Input::Back),
        _ => None,
    }
}

pub(super) fn axes(tab: usize) -> &'static [usize] {
    match tab {
        1 => &[0, 2, 10, 11, 9, 6],
        2 => &[0, 1, 2, 3, 4],
        _ => &[5, 1, 7, 8, 4, 3],
    }
}

#[derive(Debug)]
pub(super) struct Draft {
    pub(super) sheet: Option<Sheet>,
    pub(super) before: [Option<u8>; 12],
    values: [Option<u8>; 12],
    selected: usize,
    typing: bool,
    entry: Option<String>,
    limit: bool,
    review: Option<u64>,
}

impl Draft {
    pub(super) fn changed(&self, n: usize) -> bool {
        self.values[n] != self.before[n]
    }
    fn count(&self) -> usize {
        self.sheet.as_ref().map_or_else(
            || (0..12).filter(|&i| self.changed(i)).count(),
            Sheet::count,
        )
    }
    pub(super) fn project(&self, data: &Snapshot, index: usize) -> Snapshot {
        let mut projected = data.clone();
        projected.members[index].skills = self.values;
        if let Some(s) = &self.sheet {
            s.project(&mut projected, index);
        }
        projected
    }
    fn edits(&self, data: &Snapshot) -> Vec<(Edit, Option<usize>)> {
        (0..12)
            .filter(|&i| self.changed(i))
            .map(|i| {
                (
                    Edit {
                        kind: RecordKind::Athlete,
                        id: data.id,
                        key: format!("stat.{}", PLAYER_STATS[i]),
                        before: Value::from(self.before[i]),
                        after: Value::from(self.values[i]),
                    },
                    data.team_id,
                )
            })
            .collect()
    }
    fn entry_text(&self) -> String {
        if let Some(s) = &self.sheet {
            return s.text();
        }
        self.entry
            .clone()
            .unwrap_or_else(|| optional(self.values[self.selected]))
    }
    fn typed(&mut self, raw: String) -> bool {
        if self.review.is_some() || self.entry_text() == raw {
            return false;
        }
        if let Some(s) = &mut self.sheet {
            return s.type_text(raw);
        }
        let parsed = raw
            .parse::<u8>()
            .ok()
            .filter(|v| *v <= 100 && raw.len() <= 3 && raw.bytes().all(|c| c.is_ascii_digit()));
        self.limit = parsed.is_none();
        self.typing = false;
        self.entry = Some(raw);
        self.values[self.selected] = parsed.or(self.before[self.selected]);
        true
    }
    fn select(&mut self, i: usize) -> bool {
        if self.before.get(i).copied().flatten().is_none() {
            return false;
        }
        self.selected = i;
        self.typing = false;
        self.limit = false;
        true
    }
    fn enter(&mut self, digit: u8) {
        if digit > 9 {
            return;
        }
        let n = if self.typing {
            self.values[self.selected].unwrap_or(0) as u16
        } else {
            0
        };
        let value = n * 10 + digit as u16;
        self.limit = value > 100;
        if self.limit {
            // Do not turn a rejected 101 into an accidental edit to 10.
            self.values[self.selected] = self.before[self.selected];
            self.typing = false;
        } else {
            self.values[self.selected] = Some(value as u8);
            self.typing = true;
        }
    }
}

impl View {
    pub(in crate::client) fn editing(&self) -> bool {
        self.group.is_some()
            || self.staff.is_some()
            || self.desk.is_some()
            || self.draft.is_some()
            || self.terms.is_some()
            || self.movement.is_some()
    }
    pub(super) fn entry_text(&self) -> Option<String> {
        if let Some(m) = &self.movement {
            return m.entry();
        }
        if let Some(t) = &self.terms {
            return t.entry();
        }
        self.draft
            .as_ref()
            .filter(|d| self.tab != 3 && d.review.is_none())
            .map(Draft::entry_text)
    }
    pub(in crate::client) fn read_entry(&mut self, ctx: &StableClient<'_>) -> bool {
        if let Some(p) = &mut self.group {
            return ctx
                .ui_text_edit_text(NUMBER)
                .is_some_and(|s| p.type_text(s));
        }
        if let Some(p) = &mut self.staff {
            return ctx
                .ui_text_edit_text(NUMBER)
                .is_some_and(|s| p.type_text(s));
        }
        if let Some(d) = &mut self.desk {
            return ctx
                .ui_text_edit_text(NUMBER)
                .is_some_and(|s| d.type_text(s));
        }
        if let Some(m) = &mut self.movement {
            return ctx
                .ui_text_edit_text(NUMBER)
                .is_some_and(|s| m.type_text(s));
        }
        if let Some(t) = &mut self.terms {
            return ctx
                .ui_text_edit_text(NUMBER)
                .is_some_and(|s| t.type_text(s));
        }
        let Some(d) = self
            .draft
            .as_mut()
            .filter(|d| self.tab != 3 && d.review.is_none())
        else {
            return false;
        };
        if ctx
            .ui_text_edit_text(NUMBER)
            .is_some_and(|raw| d.typed(raw))
        {
            if d.sheet.is_none() {
                self.tab = usize::from(axes(1).contains(&d.selected));
            }
            return true;
        }
        false
    }
    pub(super) fn can_pick_peers(&self) -> bool {
        self.draft
            .as_ref()
            .is_none_or(|d| d.review.is_none() && d.sheet.is_none())
    }
    pub(super) fn begin_edit(&mut self) {
        if self.editing() {
            return;
        }
        let Some(data) = &self.data else { return };
        let Some(p) = data.members.iter().find(|p| p.id == data.id) else {
            return;
        };
        let Some(i) = axes(self.tab)
            .iter()
            .copied()
            .find(|&i| p.skills[i].is_some())
            .or_else(|| p.skills.iter().position(Option::is_some))
        else {
            return;
        };
        self.show_original = false;
        self.tab = usize::from(axes(1).contains(&i));
        self.draft = Some(Draft {
            sheet: None,
            before: p.skills,
            values: p.skills,
            selected: i,
            typing: false,
            entry: None,
            limit: false,
            review: None,
        });
    }

    // Never change the target by paging, refreshing or following another row
    // during a draft. A review locks the values until explicitly canceled.
    pub(super) fn edit_input(&mut self, input: Input) -> bool {
        let Some(d) = &mut self.draft else {
            return false;
        };
        if let Some(sheet) = &mut d.sheet {
            match input {
                Input::CancelReview => d.review = None,
                Input::Discard if d.review.is_none() => {
                    self.draft = None;
                    self.tab = 0;
                }
                Input::Compare(_) if sheet.section == Section::Positions && d.review.is_none() => {
                    return true
                }
                _ => sheet.move_input(input, d.review.is_some()),
            }
            return false;
        }
        if d.review.is_some() {
            match input {
                Input::CancelReview => {
                    d.review = None;
                    d.typing = false;
                }
                Input::Tab(0 | 1) | Input::Compare(_) => return true,
                _ => {}
            }
            return false;
        }
        // The comparison has no numeric input. Ignore delayed edit events,
        // including steppers, even if a caller bypasses the visible slots.
        if self.tab == 3 && input != Input::Discard {
            return matches!(
                input,
                Input::Pick(_)
                    | Input::PeerPage(_)
                    | Input::ClearPeers
                    | Input::Overlay(_)
                    | Input::Profile
                    | Input::Tab(0 | 1 | 3)
                    | Input::Compare(_)
            );
        }
        if matches!(
            input,
            Input::Select(_)
                | Input::Step(..)
                | Input::Digit(_)
                | Input::StepMax
                | Input::Restore
                | Input::Erase
        ) {
            d.entry = None;
        }
        match input {
            Input::Tab(0 | 1 | 3) | Input::Compare(_) => {
                // Navigation must not silently accept or erase invalid native input.
                d.typing = false;
                return true;
            }
            Input::Discard => {
                self.draft = None;
                return false;
            }
            Input::Select(i) | Input::Step(i, _) if d.select(i) => {
                if let Input::Step(_, up) = input {
                    let v = d.values[i].unwrap_or_default();
                    d.values[i] = Some(if up {
                        (v + 1).min(100)
                    } else {
                        v.saturating_sub(1)
                    });
                }
            }
            Input::StepMax => {
                d.values[d.selected] = Some(100);
                d.typing = false;
                d.limit = false;
            }
            Input::Digit(v) => d.enter(v),
            Input::Restore => {
                d.values[d.selected] = d.before[d.selected];
                d.typing = false;
                d.limit = false;
            }
            Input::Erase => {
                d.values[d.selected] = d.values[d.selected].map(|v| v / 10);
                d.typing = true;
                d.limit = false;
            }
            _ => return false,
        }
        self.tab = usize::from(axes(1).contains(&d.selected));
        false
    }
    pub(in crate::client) fn preview(&self) -> Option<Request> {
        let d = self.draft.as_ref()?;
        if d.sheet.is_some() || d.review.is_some() || d.limit || d.count() == 0 {
            return None;
        }
        Some(Request::DraftPreview {
            drafts: d.edits(self.data.as_ref()?),
        })
    }
    pub(in crate::client) fn review(&mut self, token: u64, changes: &[Change]) -> bool {
        let Some(Request::DraftPreview { drafts }) = self.preview() else {
            return false;
        };
        // One player, at most twelve changes. Refuse partial, reordered or
        // normalized results rather than showing an inaccurate review.
        if changes.len() != drafts.len()
            || token == 0
            || !changes.iter().zip(&drafts).all(|(c, (e, _))| {
                c.label == format!("field.{}", e.key) && c.before == e.before && c.after == e.after
            })
        {
            return false;
        }
        let d = self.draft.as_mut().unwrap();
        d.review = Some(token);
        d.typing = false;
        if self.tab == 3 {
            self.tab = usize::from(axes(1).contains(&d.selected));
        }
        true
    }
    pub(in crate::client) fn apply_target(&self) -> Option<(usize, u64)> {
        if let Some(t) = &self.terms {
            return Some((self.data.as_ref()?.id, t.token?));
        }
        let d = self.draft.as_ref()?;
        if d.sheet.as_ref().is_some_and(|s| !s.reviewed()) {
            return None;
        }
        Some((self.data.as_ref()?.id, d.review?))
    }
    pub(in crate::client) fn undo_target(&self) -> Option<(usize, u64)> {
        let id = self.data.as_ref()?.id;
        self.undo
            .filter(|(player, _)| *player == id && !self.editing())
    }
    pub(in crate::client) fn invalidate_undo(&mut self) {
        self.group_undo = None;
        self.staff_undo = None;
        self.club_undo = None;
        self.undo = None;
        self.notice = None;
    }
    pub(in crate::client) fn completed(&mut self, id: usize, token: Option<u64>) {
        self.terms = None;
        self.group_undo = None;
        self.staff_undo = None;
        self.club_undo = None;
        self.undo = token.map(|t| (id, t));
        self.draft = None;
        self.notice = Some(if token.is_some() {
            "rv_applied"
        } else {
            "rv_undone"
        });
    }
    pub(in crate::client) fn queue_pending(&mut self) {
        self.notice = Some("rv_pending");
    }
}

impl Ui {
    pub(super) fn primary(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str, input: Input) {
        self.block(x, y, w, h, MINT, 8);
        self.mid(x + 6, y, w - 12, h, Self::action_size(w, h), INK, title);
        self.hit(x, y, w, h, input);
    }
    pub(super) fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, input: Input) {
        self.rects.push([x, y, w, h]);
        let [a, b, right, bottom] = [x, y, x + w, y + h].map(|v| self.px(v));
        let (d, e) = (right - a, bottom - b);
        self.buttons
            .push((format!("x:{a}px;y:{b}px;width:{d}px;height:{e}px;"), input));
    }
    pub(super) fn passive(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str) {
        self.block(x, y, w, h, "#192639ff", 8);
        self.mid(x + 4, y, w - 8, h, 20, "#9dacc2ff", title);
    }
}

impl View {
    pub(super) fn header(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        if self.draft.is_some() || self.terms.is_some() {
            // The language control starts at 1284. Split the hint so neither
            // line competes with the player, change count or action targets.
            u.mid(1054, 10, 221, 24, 17, GOLD, l.text("native_save"));
            u.mid(1054, 35, 221, 24, 17, GOLD, l.text("native_advance"));
        }
        if let Some(m) = &self.movement {
            m.header(u, l, p);
        } else if self.terms.is_some() {
            self.contract_header(u, l, p);
        } else if let Some(draft) = &self.draft {
            let review = draft.review.is_some();
            u.left(
                264,
                14,
                265,
                48,
                24,
                TEXT,
                l.text(if review {
                    "review_changes"
                } else if let Some(s) = &draft.sheet {
                    s.section.key()
                } else {
                    "rv_edit"
                }),
            );
            u.mid(
                530,
                17,
                192,
                41,
                21,
                MINT,
                super::super::short(&format!("#{}  {}", p.id, p.name), 16),
            );
            let changed = draft.count();
            u.block(
                759,
                17,
                287,
                41,
                if changed > 0 { "#403436ff" } else { PANEL },
                8,
            );
            u.mid(
                767,
                17,
                271,
                41,
                18,
                if changed > 0 { GOLD } else { SOFT },
                format!("{}  ·  {changed}", l.text("rv_changes")),
            );
            if review {
                u.button(
                    1461,
                    17,
                    392,
                    41,
                    l.text("rv_resume"),
                    false,
                    Input::CancelReview,
                );
            } else {
                u.button(
                    1461,
                    17,
                    162,
                    41,
                    l.text("rv_discard"),
                    false,
                    Input::Discard,
                );
                if changed > 0
                    && !draft.limit
                    && draft.sheet.as_ref().is_none_or(|s| s.issue().is_none())
                {
                    u.primary(1635, 17, 218, 41, l.text("preview"), Input::Preview);
                } else {
                    u.passive(1635, 17, 218, 41, l.text("preview"));
                }
            }
        } else {
            if self.quick_roster || self.tab == 3 {
                u.link(254, 14, 153, 45, l.text("ws_title"), Input::Back);
            } else {
                u.left(265, 14, 142, 45, 19, SOFT, l.text("players"));
            }
            u.frame(412, 14, 342, 45, LINE, "#1c293bff", 8);
            if d.members.len() > 1 {
                for (x, next) in [(412, false), (709, true)] {
                    u.mid(x, 14, 45, 45, 21, SOFT, if next { ">" } else { "<" });
                    u.hit(x, 14, 45, 45, Input::Page(next));
                }
                u.block(458, 15, 1, 43, LINE, 0);
                u.block(706, 15, 1, 43, LINE, 0);
                u.hit(461, 14, 243, 45, Input::Sidebar(true));
            }
            u.mid(
                464,
                14,
                238,
                45,
                19,
                MINT,
                super::super::short(&format!("#{}  {}", p.id, p.name), 18),
            );
            if self.focus.is_none() {
                u.mid(803, 15, 157, 43, 16, SOFT, l.text("tip_start"));
                u.hit(803, 15, 157, 43, Input::Tips(true));
            }
            u.mid(967, 15, 160, 43, 17, TEXT, l.text("sc_title"));
            u.hit(967, 15, 160, 43, Input::Scouting);
            u.button(
                1314,
                15,
                133,
                43,
                l.text("rv_refresh"),
                false,
                Input::Refresh,
            );
            if self.tab == 6 {
                u.mid(1462, 14, 263, 45, 20, VIOLET, l.text(if self.journal.is_some() { "br_tools" } else { "pf_read" }));
            } else if self.tab == 5 {
                u.mid(1462, 14, 263, 45, 20, VIOLET, l.text("contracts"));
            } else if self.tab == 2 && d.fields.iter().any(|f| f.section == Section::Positions) {
                u.primary(
                    1462,
                    14,
                    263,
                    45,
                    l.text("rv_roles_edit"),
                    Input::Group(Section::Positions),
                );
            } else if p.skills.iter().any(Option::is_some) {
                u.primary(1462, 14, 263, 45, l.text("rv_edit"), Input::Edit);
            } else {
                u.passive(1462, 14, 263, 45, l.text("rv_missing"));
            }
            if self.undo_target().is_some() {
                u.button(14, 851, 210, 41, l.text("undo"), false, Input::Undo);
            }
            u.mid(1740, 14, 120, 45, 18, SOFT, l.text("close"));
            u.hit(1740, 14, 120, 45, Input::Leave);
        }
        if let Some(y) = d.retiring {
            u.mid(
                14, 64, 210, 24,
                17,
                GOLD,
                l.text("retiring_year").replace("{year}", &y.to_string()),
            );
        }
        if self.editing() {
            u.button(1284, 17, 165, 41, l.native_name(), false, Input::Language);
        } else {
            u.mid(1136, 15, 162, 43, 17, TEXT, l.native_name());
            u.hit(1136, 15, 162, 43, Input::Language);
        }
    }
    pub(super) fn draft_tabs(&self, u: &mut Ui, l: Locale, d: &Snapshot) {
        if let Some(d) = self.draft.as_ref().filter(|d| d.sheet.is_some()) {
            self.sheet_tabs(u, l, d);
            return;
        }
        let review = self.draft.as_ref().is_some_and(|dr| dr.review.is_some());
        if review {
            u.left(280, 259, 692, 49, 20, MINT, l.text("rv_review_hint"));
        } else {
            let focus = self.draft.as_ref().map(|d| d.selected).unwrap_or_default();
            let tab = if self.tab == 3 {
                usize::from(axes(1).contains(&focus))
            } else {
                self.tab
            };
            u.panel(256, 253, if d.members.len() > 1 { 594 } else { 298 }, 62);
            u.section(
                261,
                259,
                287,
                49,
                l.text("stats"),
                self.tab != 3,
                Input::Tab(tab),
            );
            if d.members.len() > 1 {
                u.section(
                    557,
                    259,
                    287,
                    49,
                    l.text("comparison"),
                    self.tab == 3,
                    Input::Tab(3),
                );
            }
        }
        u.mid(
            860,
            259,
            996,
            49,
            19,
            SOFT,
            l.text(if review {
                "rv_confirm"
            } else if self.tab == 3 {
                "rv_projection"
            } else {
                "rv_hint"
            }),
        );
    }
    pub(super) fn edit_rows(&self, u: &mut Ui, l: Locale, d: &Draft) {
        let locked = d.review.is_some();
        u.image(283, 358, 23, 23, "edit");
        u.left(316, 345, 345, 46, 25, TEXT, l.text("rv_attributes"));
        u.mid(686, 349, 135, 38, 18, SOFT, "0 – 100");
        u.left(284, 405, 220, 32, 17, SOFT, l.text("rv_attribute"));
        u.mid(494, 405, 100, 32, 17, SOFT, l.text("current"));
        u.mid(614, 405, 202, 32, 17, MINT, l.text("proposed"));
        for i in 0..12 {
            let y = 448 + i as i32 * 46;
            let changed = d.changed(i);
            let focus = d.selected == i && !locked;
            let color = if changed { MINT } else { TEXT };
            if focus || changed {
                u.block(
                    271,
                    y,
                    561,
                    44,
                    if focus { "#1c383eff" } else { "#19343fff" },
                    6,
                );
            } else {
                u.block(282, y, 538, 1, LINE, 0);
            }
            u.left(
                284,
                y,
                209,
                44,
                19,
                if focus { MINT } else { TEXT },
                skill(l, i),
            );
            if changed && !locked {
                let delta = i16::from(d.values[i].unwrap_or_default())
                    - i16::from(d.before[i].unwrap_or_default());
                u.mid(495, y, 52, 44, 18, SOFT, optional(d.before[i]));
                u.mid(
                    547,
                    y,
                    56,
                    44,
                    17,
                    if delta < 0 { GOLD } else { MINT },
                    format!("{delta:+}"),
                );
            } else {
                u.mid(499, y, 90, 44, 20, SOFT, optional(d.before[i]));
            }
            let Some(value) = d.values[i] else {
                u.mid(610, y, 206, 44, 18, SOFT, "—");
                continue;
            };
            if locked {
                if changed {
                    u.mid(597, y, 42, 44, 20, MINT, "→");
                }
                u.mid(654, y, 100, 44, 22, color, value.to_string());
                if changed {
                    let delta = value as i16 - d.before[i].unwrap_or(value) as i16;
                    u.mid(
                        754,
                        y,
                        68,
                        44,
                        19,
                        if delta < 0 { GOLD } else { MINT },
                        format!("{delta:+}"),
                    );
                }
                continue;
            }
            u.hit(280, y, 305, 44, Input::Select(i));
            u.button(605, y + 4, 45, 36, "−", false, Input::Step(i, false));
            u.block(658, y + 4, 99, 36, if focus { MINT } else { LINE }, 6);
            let edge = if focus { 3 } else { 1 };
            u.block(
                658 + edge,
                y + 4 + edge,
                99 - 2 * edge,
                36 - 2 * edge,
                INK,
                4,
            );
            u.mid(658, y + 4, 99, 36, 22, color, value.to_string());
            u.hit(654, y, 107, 44, Input::Select(i));
            u.button(765, y + 4, 45, 36, "+", false, Input::Step(i, true));
        }
    }

    pub(super) fn edit_panel(&self, u: &mut Ui, l: Locale, d: &Draft, p: &Member) {
        let x = 1444;
        if d.review.is_some() {
            u.panel(x, 328, 412, 691);
            u.left(1466, 346, 369, 43, 25, TEXT, l.text("review_changes"));
            u.left(
                1466,
                389,
                369,
                34,
                19,
                MINT,
                format!("{}  ·  {}", super::super::short(&p.name, 16), d.count()),
            );
            let mut row = 0;
            for i in 0..12 {
                if !d.changed(i) {
                    continue;
                }
                let y = 439 + row * 35;
                u.block(1466, y, 366, 1, LINE, 0);
                u.left(1466, y, 215, 35, 17, TEXT, skill(l, i));
                u.mid(1683, y, 55, 35, 18, SOFT, optional(d.before[i]));
                u.mid(1739, y, 27, 35, 18, MINT, "→");
                u.mid(1769, y, 61, 35, 20, MINT, optional(d.values[i]));
                row += 1;
            }
            u.mid(1463, 868, 374, 49, 17, SOFT, l.text("rv_save_hint"));
            u.button(
                1466,
                935,
                164,
                57,
                l.text("cancel"),
                false,
                Input::CancelReview,
            );
            u.primary(1642, 935, 191, 57, l.text("apply"), Input::Apply);
            return;
        }
        let i = d.selected;
        let before = d.before[i].unwrap_or(0);
        let value = d.values[i].unwrap_or(0);
        let delta = value as i16 - before as i16;
        u.panel(x, 328, 412, 221);
        u.left(1466, 348, 259, 39, 23, TEXT, skill(l, i));
        u.block(
            1738,
            348,
            93,
            38,
            if delta < 0 { "#483633ff" } else { "#1b4043ff" },
            7,
        );
        u.mid(
            1738,
            348,
            93,
            38,
            20,
            if delta < 0 { GOLD } else { MINT },
            format!("{delta:+}"),
        );
        u.mid(1465, 399, 152, 33, 17, SOFT, l.text("current"));
        u.mid(1678, 399, 152, 33, 17, MINT, l.text("proposed"));
        u.mid(1465, 431, 152, 60, 36, SOFT, before.to_string());
        u.mid(1614, 431, 42, 60, 26, MINT, "→");
        u.block(1657, 429, 176, 63, if d.limit { GOLD } else { MINT }, 8);
        let px = |v: u8| (v as i32 * 358 + 50) / 100;
        u.block(1469, 511, 358, 10, LINE, 5);
        u.block(1469, 511, px(value), 10, MINT, 5);
        u.block(1467 + px(before), 506, 4, 20, TEXT, 2);
        u.panel(x, 563, 412, 456);
        u.left(1466, 581, 230, 41, 21, TEXT, l.text("rv_enter"));
        u.button(1707, 581, 124, 39, l.text("reset"), false, Input::Restore);
        for (n, key) in [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 11].iter().enumerate() {
            let (title, input) = match key {
                10 => ("←".into(), Input::Erase),
                11 => ("100".into(), Input::StepMax),
                k => (k.to_string(), Input::Digit(*k)),
            };
            u.button(
                1466 + 125 * (n as i32 % 3),
                641 + 76 * (n as i32 / 3),
                115,
                65,
                title,
                false,
                input,
            );
        }
        u.mid(
            1464,
            951,
            371,
            48,
            17,
            if d.limit { GOLD } else { SOFT },
            l.text(if d.limit { "rv_limit" } else { "rv_type" }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn roster() -> Box<Snapshot> {
        let members = (0..14)
            .map(|id| Member {
                id,
                name: format!("Member {id}"),
                skills: [Some(50); 12],
                roles: [Some(30); 5],
            })
            .collect();
        Box::new(Snapshot {
            id: 5,
            team_id: Some(7),
            members,
            ..Snapshot::default()
        })
    }
    fn editing() -> View {
        let mut v = View::default();
        v.load(roster(), None);
        v.handle(Input::Edit);
        v
    }
    fn changes(v: &View) -> Vec<Change> {
        let Some(Request::DraftPreview { drafts }) = v.preview() else {
            panic!()
        };
        drafts
            .into_iter()
            .map(|(e, team)| {
                assert_eq!((e.id, e.kind, team), (5, RecordKind::Athlete, Some(7)));
                Change {
                    name: "Member 5".into(),
                    label: format!("field.{}", e.key),
                    before: e.before,
                    after: e.after,
                }
            })
            .collect()
    }
    fn val(v: &View, i: usize) -> Option<u8> {
        v.draft.as_ref().unwrap().values[i]
    }

    #[test]
    fn projection_changes_only_the_selected_member_and_uses_all_twelve_axes() {
        let mut v = editing();
        for i in 0..12 {
            v.handle(Input::Step(i, true));
            assert!(axes(v.tab).contains(&i));
            assert_eq!(val(&v, i), Some(51));
        }
        let before = v.data.as_ref().unwrap();
        let projected = v.draft.as_ref().unwrap().project(before, 5);
        assert_eq!(projected.members[5].average(), Some(51.));
        assert_eq!(before.members[5].average(), Some(50.));
        assert_eq!(projected.members[6].skills, before.members[6].skills);
        assert_eq!(
            stats(projected.members.iter().map(|m| m.skills[2])).unwrap()[1],
            701. / 14.
        );
        assert_eq!(changes(&v).len(), 12);
    }

    #[test]
    fn fresh_input_replaces_the_value_and_rejects_an_out_of_range_number() {
        let mut v = editing();
        assert!(v.preview().is_none());
        v.handle(Input::Select(1));
        for digit in [1, 0, 1] {
            v.handle(Input::Digit(digit));
        }
        assert_eq!(val(&v, 1), Some(50));
        assert!(v.preview().is_none());
        v.handle(Input::Digit(0));
        v.handle(Input::Step(1, false));
        assert_eq!(val(&v, 1), Some(0));
        v.handle(Input::StepMax);
        v.handle(Input::Step(1, true));
        assert_eq!(val(&v, 1), Some(100));
        v.handle(Input::Erase);
        v.handle(Input::Erase);
        assert_eq!(val(&v, 1), Some(1));
        v.handle(Input::Restore);
        assert!(v.preview().is_none());
        assert!(key("F9").is_none());
    }

    #[test]
    fn native_input_validates_the_whole_number_and_never_commits_a_partial_prefix() {
        let mut v = editing();
        v.handle(Input::Select(0));
        for text in ["0", "10", "100"] {
            assert!(v.draft.as_mut().unwrap().typed(text.into()));
            assert_eq!(val(&v, 0), text.parse().ok());
        }
        for text in ["101", "999", "", "4.5", "-1", "+4", "4 ", "٤", "0000"] {
            assert!(v.draft.as_mut().unwrap().typed(text.into()));
            assert_eq!(val(&v, 0), Some(50));
            assert!(v.preview().is_none());
        }
        assert!(v.draft.as_mut().unwrap().typed("60".into()));
        assert_eq!(val(&v, 0), Some(60));
        let c = changes(&v);
        assert!(v.review(2, &c));
        assert!(v.entry_text().is_none());
        assert!(!v.draft.as_mut().unwrap().typed("59".into()));
        v.handle(Input::CancelReview);
        v.handle(Input::Step(0, true));
        assert_eq!(v.entry_text().as_deref(), Some("61"));
    }
    #[test]
    fn comparison_preserves_target_and_discard_does_not_change_snapshot() {
        let mut v = editing();
        v.handle(Input::Step(3, false));
        v.handle(Input::Tab(3));
        for input in [
            Input::Compare(true),
            Input::Refresh,
            Input::Player(4),
            Input::Page(true),
            Input::Digit(9),
            Input::Back,
        ] {
            assert!(v.handle(input).is_none());
        }
        assert_eq!(v.data.as_ref().unwrap().id, 5);
        assert_eq!(val(&v, 3), Some(49));
        assert!(v.compare.is_some());
        v.handle(Input::Discard);
        assert!(!v.editing());
        assert!(v.apply_target().is_none());
        assert_eq!(v.data.as_ref().unwrap().members[5].skills[3], Some(50));
    }

    #[test]
    fn review_requires_exact_delta_and_cancel_retains_only_the_draft() {
        let mut v = editing();
        v.handle(Input::Step(0, true));
        v.handle(Input::Step(11, false));
        let c = changes(&v);
        assert!(!v.review(3, &c[0..1]));
        let mut bad = c.clone();
        bad[0].after = Value::from(44);
        assert!(!v.review(3, &bad));
        assert!(!v.review(0, &c));
        assert!(v.review(3, &c));
        for input in [
            Input::Step(1, false),
            Input::Digit(9),
            Input::Discard,
            Input::Page(false),
            Input::Tab(3),
        ] {
            v.handle(input);
        }
        assert_eq!(v.apply_target(), Some((5, 3)));
        assert!(v.preview().is_none());
        v.handle(Input::CancelReview);
        assert!(v.apply_target().is_none());
        assert_eq!(changes(&v).len(), 2);
        assert!(v.review(4, &c));
        assert_eq!(v.apply_target(), Some((5, 4)));
    }

    #[test]
    fn roster_undo_tracks_only_the_last_applied_player_even_after_navigation() {
        let mut v = editing();
        v.completed(5, Some(43));
        v.load(roster(), None);
        assert_eq!(v.undo_target(), Some((5, 43)));
        let mut other = roster();
        other.id = 6;
        v.load(other, None);
        assert_eq!(v.undo_target(), None);
        v.load(roster(), None);
        v.handle(Input::Edit);
        assert_eq!(v.undo_target(), None);
        v.handle(Input::Discard);
        assert_eq!(v.undo_target(), Some((5, 43)));
        v.completed(5, None);
        assert_eq!(v.undo_target(), None);
    }

    #[test]
    fn missing_values_are_never_fabricated_and_solo_draft_stays_local() {
        let mut v = View::default();
        let mut s = roster();
        s.team_id = None;
        s.members.retain(|m| m.id == 5);
        s.members[0].skills = [None; 12];
        v.load(s, None);
        v.handle(Input::Edit);
        assert!(!v.editing());
        v.data.as_mut().unwrap().members[0].skills[8] = Some(0);
        v.handle(Input::Edit);
        v.handle(Input::Tab(3));
        v.handle(Input::Step(2, true));
        v.handle(Input::Step(99, true));
        v.handle(Input::Step(8, true));
        assert_eq!(val(&v, 2), None);
        let Some(Request::DraftPreview { drafts }) = v.preview() else {
            panic!()
        };
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].1, None);
        assert_eq!(drafts[0].0.key, "stat.order");
        v.load(roster(), None);
        assert!(v.preview().is_none());
    }

    #[test]
    fn invalid_entry_survives_overlay_and_cannot_reenable_preview() {
        let mut v = editing();
        v.handle(Input::Step(0, true));
        v.handle(Input::Select(3));
        v.draft.as_mut().unwrap().typed("101".into());
        for key in [
            Input::Original,
            Input::Tab(3),
            Input::Pick(1),
            Input::Overlay(Some(1)),
            Input::Compare(false),
            Input::Tab(1),
        ] {
            v.handle(key);
            assert!(v.preview().is_none());
        }
        assert_eq!(v.entry_text().as_deref(), Some("101"));
        assert!(v.draft.as_mut().unwrap().typed("0".into()));
        assert_eq!(val(&v, 3), Some(0));
        assert!(v.preview().is_some());
    }

    #[test]
    fn review_lock_rejects_peer_changes_and_keeps_exact_token() {
        let mut v = editing();
        v.handle(Input::Step(0, true));
        v.handle(Input::Tab(3));
        v.handle(Input::Pick(2));
        assert!(v.review(43, &changes(&v)));
        for key in [
            Input::Tab(3),
            Input::Pick(10),
            Input::Overlay(Some(2)),
            Input::ClearPeers,
            Input::Player(2),
            Input::Original,
        ] {
            v.handle(key);
            assert_ne!(v.tab, 3);
            assert_eq!(v.apply_target(), Some((5, 43)));
        }
        assert_eq!(v.compare, None);
        v.handle(Input::CancelReview);
        assert_eq!(v.apply_target(), None);
        assert_eq!(val(&v, 0), Some(51));
    }

    #[test]
    fn all_modes_fit_one_hit_layer_and_apply_is_only_live_at_review() {
        for l in Locale::ALL {
            let mut v = editing();
            for i in 0..12 {
                v.handle(Input::Step(i, true));
            }
            for phase in 0..3 {
                if phase == 1 {
                    v.handle(Input::Tab(3));
                }
                if phase == 2 {
                    assert!(v.review(8, &changes(&v)));
                }
                let data = v.data.as_ref().unwrap();
                let p = v.draft.as_ref().unwrap().project(data, 5);
                for scale in [0.667, 0.72, 1.] {
                    let mut ui = Ui::new(scale);
                    v.frame(&mut ui, l, &p, 5);
                    if v.tab == 3 {
                        v.compare_table(&mut ui, l, &p, 5)
                    } else {
                        v.profile(&mut ui, l, &p, &p.members[5])
                    }
                    assert!(ui.buttons.len() <= SLOTS);
                    assert_eq!(
                        ui.buttons
                            .iter()
                            .filter(|(_, e)| *e == Input::Apply)
                            .count(),
                        usize::from(phase == 2)
                    );
                    assert!(ui.buttons.iter().all(|(_, e)| !matches!(
                        e,
                        Input::Player(_) | Input::Refresh | Input::Page(_) | Input::Undo
                    )));
                }
            }
        }
    }
}
