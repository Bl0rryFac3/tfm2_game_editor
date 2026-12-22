//! Design A staff workspace. All proposals stay local through review.
use super::super::{PendingKind, State};
use super::*;
use crate::{
    economy,
    protocol::{Edit, RecordKind, Request},
    staff::{self, Club, Plan, Profile, Report, Selection, Task},
};
use serde_json::Value;

#[path = "staff_panel.rs"]
mod panel;
const ROWS: usize = 8;
enum Mode {
    Home,
    Skills(usize),
    Terms(usize),
    Move {
        clubs: Vec<Club>,
        query: String,
        page: usize,
        pick: Option<Club>,
    },
    Release,
}
pub(super) struct Page {
    from_scout:bool,
    data: Box<Report>,
    raw: [String; 13],
    mode: Mode,
    token: Option<u64>,
    armed: bool,
    notice: Option<&'static str>,
}
impl Page {
    fn new(data: Box<Report>) -> Self {
        let raw = std::array::from_fn(|i| contracts::text(data.profile.value(i)));
        Self {
            from_scout:false,
            data,
            raw,
            mode: Mode::Home,
            token: None,
            armed: false,
            notice: None,
        }
    }
    fn person(&self) -> &Profile {
        &self.data.profile
    }
    fn home(&self) -> bool {
        matches!(self.mode, Mode::Home)
    }
    fn moving(&self) -> bool {
        matches!(self.mode, Mode::Move { .. } | Mode::Release)
    }
    fn selected(&self) -> Option<usize> {
        match self.mode {
            Mode::Skills(i) | Mode::Terms(i) => Some(i),
            _ => None,
        }
    }
    fn results(&self) -> Vec<&Club> {
        let Mode::Move { clubs, query, .. } = &self.mode else {
            return vec![];
        };
        let q = query.trim().to_lowercase();
        clubs
            .iter()
            .filter(|(id, n)| n.to_lowercase().contains(&q) || id.to_string() == q)
            .collect()
    }
    pub(super) fn entry(&self) -> Option<String> {
        if self.token.is_some() {
            return None;
        }
        if let Mode::Move {
            query, pick: None, ..
        } = &self.mode
        {
            return Some(query.clone());
        }
        self.selected().map(|i| self.raw[i].clone())
    }
    pub(super) fn type_text(&mut self, text: String) -> bool {
        if self.entry().is_none_or(|s| s == text) {
            return false;
        }
        if let Mode::Move { query, page, .. } = &mut self.mode {
            *query = text;
            *page = 0
        } else if let Some(i) = self.selected() {
            self.raw[i] = text
        }
        true
    }
    fn proposal(&self, i: usize) -> Option<Value> {
        let before = self.person().value(i);
        let raw = self.raw[i].trim();
        if !self.person().available(i) || raw == contracts::text(before) {
            return Some(before.clone());
        }
        if i < 10 {
            return (raw.len() <= 3 && raw.bytes().all(|c| c.is_ascii_digit()))
                .then(|| raw.parse::<u8>().ok())
                .flatten()
                .filter(|v| (1..=100).contains(v))
                .map(Value::from);
        }
        if i == 10 {
            let v = contracts::money(raw)?;
            return if before.is_f64() {
                Some(Value::from(v))
            } else {
                (v.fract() == 0.).then(|| Value::from(v as i64))
            };
        }
        if raw.len() != 10 {
            return None;
        }
        economy::rewrite_contract_date(before.as_str()?, raw).map(Value::String)
    }
    fn edits(&self) -> Result<Vec<Edit>, &'static str> {
        let p = self.person();
        let mut edits = vec![];
        let range = match self.mode {
            Mode::Skills(_) => 0..10,
            Mode::Terms(_) => 10..13,
            _ => return Ok(edits),
        };
        for i in range {
            let before = p.value(i);
            let after = self.proposal(i).ok_or(if i < 10 {
                "sf_range"
            } else if i == 10 {
                "invalid_edit_value"
            } else {
                "unsupported_contract_date"
            })?;
            if &after != before {
                edits.push(Edit {
                    kind: RecordKind::Staff,
                    id: p.id,
                    key: staff::key(i),
                    before: before.clone(),
                    after,
                });
            }
        }
        if !edits.is_empty() {
            p.project(&edits)?;
        }
        Ok(edits)
    }
    fn plan(&self) -> Option<Box<Plan>> {
        let task = match &self.mode {
            Mode::Move { pick: Some(c), .. } => Task::Move(c.clone()),
            Mode::Release => Task::Release,
            Mode::Skills(_) | Mode::Terms(_) => {
                let edits = self.edits().ok()?;
                if edits.is_empty() {
                    return None;
                }
                Task::Edit(edits)
            }
            _ => return None,
        };
        Some(Box::new(Plan {
            base: self.person().clone(),
            task,
        }))
    }
    fn accept(&mut self, token: u64, plan: Box<Plan>) -> bool {
        if token == 0 || self.token.is_some() || self.plan() != Some(plan) {
            return false;
        }
        self.token = Some(token);
        self.armed = false;
        true
    }
    fn confirm(&self) -> Option<(Option<u64>, usize, &'static str, Request)> {
        let token = self.token?;
        let plan = self.plan()?;
        let (undo, n, msg) = match &plan.task {
            Task::Edit(edits) => (Some(token), edits.len(), "rv_applied"),
            _ if !self.armed => return None,
            Task::Move(_) => (None, 1, "ct_moved"),
            Task::Release => (None, 1, "ct_ended"),
        };
        Some((undo, n, msg, Request::StaffConfirm { token, plan }))
    }
    pub(super) fn local(&mut self, input: Input) {
        if self.token.is_some() {
            match input {
                Input::CancelReview => {
                    self.token = None;
                    self.armed = false
                }
                Input::Arm if self.moving() => self.armed = !self.armed,
                _ => {}
            }
            return;
        }
        match input {
            Input::Edit | Input::Terms if self.home() => {
                let skills = input == Input::Edit;
                if let Some(i) =
                    (if skills { 0..10 } else { 10..13 }).find(|&i| self.person().available(i))
                {
                    self.mode = if skills {
                        Mode::Skills(i)
                    } else {
                        Mode::Terms(i)
                    };
                    self.notice = None;
                }
            }
            Input::Release if self.home() && self.person().clear_offers() => {
                self.mode = Mode::Release;
                self.notice = None
            }
            Input::Discard => {
                self.mode = Mode::Home;
                self.raw = std::array::from_fn(|i| contracts::text(self.person().value(i)));
                self.armed = false;
            }
            Input::Select(i) if i < 13 && self.person().available(i) => match &mut self.mode {
                Mode::Skills(row) if i < 10 => *row = i,
                Mode::Terms(row) if i >= 10 => *row = i,
                _ => {}
            },
            Input::Restore => {
                if let Some(i) = self.selected() {
                    self.raw[i] = contracts::text(self.person().value(i))
                }
                if let Mode::Move { pick, .. } = &mut self.mode {
                    *pick = None
                }
            }
            Input::Destination(id) => {
                let found = self.results().into_iter().find(|p| p.0 == id).cloned();
                if let Mode::Move { pick, .. } = &mut self.mode {
                    *pick = found
                }
            }
            Input::Page(next) => {
                let max = self.results().len().saturating_sub(1) / ROWS;
                if let Mode::Move { page, .. } = &mut self.mode {
                    *page = if next {
                        (*page + 1).min(max)
                    } else {
                        page.saturating_sub(1)
                    }
                }
            }
            _ => {}
        }
    }
}
impl State {
    pub(in crate::client) fn open_staff(&mut self, ctx: &mut StableClient<'_>, who: Selection) {
        self.request(ctx, PendingKind::StaffCard(who), Request::StaffCard(who))
    }
    pub(in crate::client) fn staff_action(
        &mut self,
        ctx: &mut StableClient<'_>,
        input: Input,
    ) -> bool {
        if self.roster.staff.is_none() {
            return false;
        }
        let page = self.roster.staff.as_mut().unwrap();
        let id = page.person().id;
        self.dirty = true;
        match input {
            Input::Language => self.act(ctx, Action::Locale),
            Input::Back if page.home() => {
                if let Some(d) = &self.roster.desk {
                    self.open_club(ctx, d.id())
                } else {
                    self.roster.hide(ctx);
                    self.status("ready");
                    if self.scouting() && !self.browse.loaded {
                        self.list(ctx, self.browse.page)
                    }
                }
            }
            Input::Refresh if page.home() => self.open_staff(ctx, Selection::Person(id)),
            Input::Player(other)
                if page.home() && page.person().members.iter().any(|m| m.id == other) =>
            {
                self.open_staff(ctx, Selection::Person(other))
            }
            Input::Edit
            | Input::Terms
            | Input::Preview
            | Input::Apply
            | Input::Clubs
            | Input::Release
            | Input::Confirm
            | Input::Undo
                if !self.staged.is_empty() =>
            {
                page.notice = Some("rv_pending")
            }
            Input::Clubs if page.home() && page.person().clear_offers() => self.request(
                ctx,
                PendingKind::StaffDestinations(id),
                Request::StaffDestinations { staff: id },
            ),
            Input::Preview if page.token.is_none() => {
                if let Some(plan) = page.plan() {
                    self.request(
                        ctx,
                        PendingKind::StaffPreview(id),
                        Request::StaffPreview(plan),
                    )
                }
            }
            Input::Confirm | Input::Apply if (input == Input::Confirm) == page.moving() => {
                if let Some((token, count, msg, req)) = page.confirm() {
                    self.request(ctx, PendingKind::StaffWrite(id, token, count, msg), req)
                }
            }
            Input::Undo if page.home() => {
                if let Some((_, token, count)) = self.roster.staff_undo.filter(|x| x.0 == id) {
                    self.request(
                        ctx,
                        PendingKind::StaffWrite(id, None, count, "rv_undone"),
                        Request::StaffUndo { staff: id, token },
                    )
                }
            }
            _ => page.local(input),
        }
        true
    }
    pub(in crate::client) fn receive_staff(
        &mut self,
        ctx: &mut StableClient<'_>,
        kind: PendingKind,
        data: Box<Report>,
    ) {
        let p = &data.profile;
        let same = match kind {
            PendingKind::StaffCard(Selection::Person(id)) => p.id == id,
            PendingKind::StaffCard(Selection::Team(id)) => {
                p.club.as_ref().is_some_and(|c| c.0 == id)
            }
            _ => false,
        };
        if !same {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        if self.open {
            let mut page = Page::new(data);
            page.from_scout=self.scout.originates_here();
            page.notice = self
                .roster
                .staff
                .as_ref()
                .filter(|old| old.person().id == page.person().id)
                .and_then(|old| old.notice)
                .filter(|n| *n != "rv_pending");
            self.roster.staff = Some(page);
            self.roster.date = ctx.game_date();
        }
        self.status("ready");
    }
    pub(in crate::client) fn receive_destinations(
        &mut self,
        kind: PendingKind,
        id: usize,
        clubs: Vec<Club>,
    ) {
        let Some(page) = self.roster.staff.as_mut().filter(|p| {
            self.open
                && p.home()
                && p.person().id == id
                && kind == PendingKind::StaffDestinations(id)
        }) else {
            return self.request_failed("stale_preview");
        };
        page.mode = Mode::Move {
            clubs,
            query: String::new(),
            page: 0,
            pick: None,
        };
        page.notice = None;
        self.pending = None;
        self.status("ready")
    }
    pub(in crate::client) fn receive_staff_review(
        &mut self,
        kind: PendingKind,
        token: u64,
        plan: Box<Plan>,
    ) {
        if !self.open
            || kind != PendingKind::StaffPreview(plan.base.id)
            || !self
                .roster
                .staff
                .as_mut()
                .is_some_and(|p| p.accept(token, plan))
        {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.status("ready")
    }
    pub(in crate::client) fn staff_written(
        &mut self,
        ctx: &mut StableClient<'_>,
        kind: PendingKind,
        count: usize,
    ) {
        let PendingKind::StaffWrite(id, token, expected, msg) = kind else {
            return;
        };
        if expected != count || count == 0 {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.roster.invalidate_undo();
        self.roster.staff_undo = token.map(|t| (id, t, count));
        self.browse.loaded = false;
        for b in self.browser_cache.values_mut() {
            b.loaded = false
        }
        self.transfer_source = None;
        self.transfer_destination = None;
        if let Some(page) = self
            .roster
            .staff
            .as_mut()
            .filter(|p| self.open && p.person().id == id)
        {
            page.notice = Some(msg);
            self.open_staff(ctx, Selection::Person(id));
        } else {
            self.status("ready")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> Page {
        let profile = Profile {
            id: 1,
            name: "Coach".into(),
            age: Some(41),
            role: "TrainingCoach".into(),
            club: Some((2, "Rapid Storm".into())),
            contract: json!({"InContract":{"team_id":2,"weekly_salary":4000000.25,"start_date":"2025-01-01T09:00:00","end_date":"2026-12-31","transfer_requests":[],"recruit_requests":[]}}),
            skills: std::array::from_fn(|_| json!(60)),
            members: vec![staff::Colleague {
                id: 1,
                name: "Coach".into(),
                role: "TrainingCoach".into(),
                weekly: Some(4000000.25),
            }],
        };
        Page::new(Box::new(Report {
            profile,
            crest: None,
        }))
    }
    #[test]
    fn skill_cancel_reset_and_discard_keep_identity() {
        let mut p = sample();
        p.local(Input::Edit);
        p.type_text("100".into());
        p.local(Input::Select(9));
        p.type_text("1".into());
        p.local(Input::Select(10));
        assert_eq!(p.entry().unwrap(), "1");
        assert_eq!(p.edits().unwrap().len(), 2);
        assert!(p.accept(3, p.plan().unwrap()));
        assert_eq!(p.entry(), None);
        assert!(!p.type_text("75".into()));
        p.local(Input::Discard);
        assert!(p.token.is_some());
        p.local(Input::CancelReview);
        assert_eq!(p.entry().unwrap(), "1");
        assert!(p.confirm().is_none());
        p.local(Input::Restore);
        assert_eq!(p.edits().unwrap().len(), 1);
        p.local(Input::Discard);
        assert!(p.home());
        assert_eq!(p.person().id, 1);
        p.local(Input::Edit);
        assert_eq!(p.entry().unwrap(), "60");
    }
    #[test]
    fn preview_blocks_invalid_number_overflow_zero_skill_and_inverted_dates() {
        let mut p = sample();
        p.local(Input::Edit);
        for input in ["0", "101", "3.1", "a", "-1", ""] {
            p.type_text(input.into());
            assert!(p.plan().is_none())
        }
        p.local(Input::Discard);
        p.local(Input::Terms);
        for input in ["-1", "1e3", "5.0000000000000001", "1,000", ""] {
            p.type_text(input.into());
            assert!(p.plan().is_none())
        }
        p.type_text("0".into());
        assert_eq!(p.proposal(10), Some(json!(0.0)));
        p.local(Input::Select(11));
        p.type_text("2030-02-01".into());
        assert!(p.plan().is_none());
        p.local(Input::Select(12));
        p.type_text("2032-02-29".into());
        assert_eq!(p.edits().unwrap()[1].after, json!("2030-02-01T09:00:00"));
    }
    #[test]
    fn altered_preview_never_arms_an_edit() {
        let mut p = sample();
        p.local(Input::Edit);
        p.type_text("91".into());
        let plan = p.plan().unwrap();
        let mut other = plan.clone();
        other.base.id = 4;
        assert!(!p.accept(1, other));
        let mut other = plan.clone();
        other.task = Task::Release;
        assert!(!p.accept(1, other));
        assert!(!p.accept(0, plan.clone()));
        let mut changed = plan.clone();
        if let Task::Edit(e) = &mut changed.task {
            e[0].after = json!(90)
        }
        assert!(!p.accept(1, changed));
        assert!(p.confirm().is_none());
        assert!(p.accept(1, plan));
        assert_eq!(p.confirm().unwrap().0, Some(1))
    }
    fn chooser(p: &mut Page) {
        p.mode = Mode::Move {
            clubs: (10..31).map(|id| (id, format!("Club {id}"))).collect(),
            query: String::new(),
            page: 0,
            pick: None,
        }
    }
    #[test]
    fn club_search_and_confirmation_are_explicit_and_cancel_resets_acknowledgement() {
        let mut p = sample();
        chooser(&mut p);
        p.local(Input::Page(true));
        p.type_text("CLUB 24".to_owned());
        assert_eq!(p.results().len(), 1);
        p.local(Input::Destination(10));
        assert!(p.plan().is_none());
        p.local(Input::Destination(24));
        let plan = p.plan().unwrap();
        assert_eq!(plan.task, Task::Move((24, "Club 24".into())));
        for task in [plan.task, Task::Release] {
            if task == Task::Release {
                p.local(Input::Discard);
                p.local(Input::Release)
            }
            assert!(p.accept(5, p.plan().unwrap()));
            assert!(p.confirm().is_none());
            p.local(Input::Arm);
            assert_eq!(p.confirm().unwrap().0, None);
            p.local(Input::CancelReview);
            assert!(!p.armed);
            assert!(p.confirm().is_none());
        }
    }
    #[test]
    fn all_views_fit_the_control_pool_and_hide_navigation_during_review() {
        let mut p = sample();
        for stage in 0..9 {
            match stage {
                1 => {
                    p.local(Input::Edit);
                    p.type_text("7".into());
                }
                2 | 4 | 7 | 8 => {
                    if stage == 8 {
                        p.local(Input::CancelReview);
                        p.local(Input::Discard);
                        p.local(Input::Release)
                    }
                    assert!(p.accept(4, p.plan().unwrap()));
                }
                3 => {
                    p.local(Input::CancelReview);
                    p.local(Input::Discard);
                    p.local(Input::Terms);
                    p.type_text("0".into());
                }
                5 => {
                    p.local(Input::CancelReview);
                    chooser(&mut p)
                }
                6 => p.local(Input::Destination(10)),
                _ => {}
            }
            for l in Locale::ALL {
                for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.), (2560., 1440.)] {
                    let mut u = Ui::new(View::scaling(w, h));
                    p.draw(&mut u, l, &View::default());
                    assert!(u.buttons.len() <= SLOTS);
                    assert!(u
                        .labels
                        .iter()
                        .all(|(_, s)| !s.starts_with("sf_") && !s.starts_with("field.")));
                    let has = |ev| u.buttons.iter().any(|(_, e)| *e == ev);
                    assert_eq!(has(Input::Back), stage == 0);
                    assert_eq!(has(Input::Apply), stage == 2 || stage == 4);
                    assert_eq!(has(Input::Arm), stage == 7 || stage == 8);
                    assert!(!has(Input::Confirm));
                }
            }
        }
    }
}
