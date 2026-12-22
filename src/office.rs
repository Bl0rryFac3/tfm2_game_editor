//! Global player, staff and team records. Scouting owns the search, never the draft.
use super::super::{display_field, parse_value, MasterySubset, PendingKind, State};
use super::*;
use crate::protocol::{
    Edit, Field, OfficeLine, OfficePlan, OfficeReview, OfficeScope, OfficeTask, RecordDetail,
    RecordKind, Request, SectionBatchAction as Batch, Subject, OFFICE_ROWS,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use Cmd::*;
use Input::Office as O;
use RecordKind::{Athlete, Staff, Team};
#[path = "office_panel.rs"]
mod panel;
#[path = "player_tools.rs"]
mod player_tools;
#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
use player_tools::PlayerTools;
const ROWS: usize = 9;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::client) enum Cmd {
    Back,
    Language,
    Reload,
    Special,
    Players,
    Colleagues,
    Tab(usize),
    Row(usize),
    Page(bool),
    Scope(usize),
    Reset,
    Choice,
    CopyCurrent,
    ToggleTrait,
    ClearTrait,
    ToggleRegion,
    MaxRegion,
    CycleChampions,
    CheckChampion(usize),
    ClearChampions,
    Discard,
    Undo,
    Preview,
    Ack,
    Apply,
    Cancel,
    Rule(usize),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    Discard,
    Undo,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Overview,
    Stats,
    Traits,
    Hidden,
    Roles,
    Languages,
    Champions,
    MasteryRule,
    Money,
    Shop,
    Averages,
    Skills,
    Terms,
    Tools,
}
impl Group {
    fn rule(self) -> bool {
        matches!(self, Self::Tools | Self::MasteryRule)
    }
    fn key(self, kind: RecordKind) -> &'static str {
        match self {
            Self::Stats => "stats",
            Self::Traits => "traits",
            Self::Hidden => "hidden_stats",
            Self::Roles => "positions",
            Self::Languages => "communication_languages",
            Self::Champions => "tab_mastery",
            Self::MasteryRule => "pl_champ_rule",
            Self::Tools if kind == Athlete => "pl_stats_rule",
            Self::Overview => "of_profile",
            Self::Money => "of_accounts",
            Self::Shop => "of_shop",
            Self::Averages => "team_averages",
            Self::Skills => "of_skills",
            Self::Terms => "contracts",
            Self::Tools => {
                if kind == Team {
                    "of_budget_set"
                } else {
                    "of_group"
                }
            }
        }
    }
    fn of(f: &Field) -> Self {
        match f.section {
            Section::Stats if f.key.starts_with("stat.") => return Self::Stats,
            Section::Traits => return Self::Traits,
            Section::Hidden => return Self::Hidden,
            Section::Positions => return Self::Roles,
            Section::Languages => return Self::Languages,
            Section::Mastery => return Self::Champions,
            _ => {}
        }
        if f.section == Section::Averages {
            return Self::Averages;
        }
        if f.section == Section::Contracts {
            return Self::Terms;
        }
        if f.key.starts_with("staff.") && f.key != "staff.role" {
            return Self::Skills;
        }
        if f.key.starts_with("team.merchandise") {
            return Self::Shop;
        }
        if crate::club::KEYS.contains(&f.key.as_str())
            || f.key.contains("payroll")
            || f.key == "team.scout_budget"
        {
            return Self::Money;
        }
        Self::Overview
    }
}
pub(in crate::client) struct Desk {
    player: PlayerTools,
    ticket: u64,
    data: Box<RecordDetail>,
    groups: Vec<Group>,
    tab: usize,
    page: usize,
    selected: Option<usize>,
    scopes: Vec<OfficeScope>,
    scope: usize,
    draft: BTreeMap<usize, String>,
    rule: usize,
    arg: String,
    review: Option<OfficeReview>,
    // Index the first accepted page for each canonical field. A trip back
    // must show the same review and must not count a row twice.
    reviewed: BTreeMap<(usize, String), (usize, OfficeLine)>,
    modal: Option<Modal>,
    armed: bool,
    visible: bool,
}
fn proposed(f: &Field, s: &str) -> Option<Value> {
    let s = s.trim();
    if !f.editable {
        return None;
    }
    let after = if f.section == Section::Languages && s == player_tools::REMOVE {
        Value::Null
    } else if f.value.is_f64() {
        let v = contracts::money(s.strip_prefix('-').unwrap_or(s))?;
        Value::from(if s.starts_with('-') { -v } else { v })
    } else {
        parse_value(f, s)?
    };
    crate::records::preview_value(
        f,
        &Edit {
            kind: Staff,
            id: 0,
            key: f.key.clone(),
            before: f.value.clone(),
            after,
        },
    )
    .ok()
}
fn original(f: &Field) -> String {
    if f.section == Section::Languages && f.value.is_null() {
        return String::new();
    }
    if f.key == "name" {
        if let Some(name) = f.value.as_str() {
            return name.to_owned();
        }
    }
    contracts::text(&f.value)
}
impl Desk {
    fn new(ticket: u64, data: Box<RecordDetail>, checked: Vec<usize>) -> Self {
        let mut scopes = vec![OfficeScope::One];
        if !checked.is_empty() {
            scopes.push(OfficeScope::Checked(checked))
        }
        if data.summary.kind != Team {
            if let Some(club) = data.summary.team_id {
                scopes.push(OfficeScope::Club(club))
            }
        }
        use Group::*;
        let order = if data.summary.kind == Athlete {
            vec![
                Overview,
                Stats,
                Traits,
                Hidden,
                Roles,
                Languages,
                Champions,
                Tools,
                MasteryRule,
            ]
        } else {
            vec![Overview, Skills, Terms, Money, Shop, Averages, Tools]
        };
        let groups = order
            .into_iter()
            .filter(|&g| {
                g == Tools
                    || data
                        .fields
                        .iter()
                        .any(|f| Group::of(f) == if g == MasteryRule { Champions } else { g })
            })
            .collect();
        let mut d = Self {
            player: PlayerTools::default(),
            ticket,
            data,
            groups,
            scopes,
            tab: 0,
            page: 0,
            selected: None,
            scope: 0,
            draft: BTreeMap::new(),
            rule: 0,
            arg: String::new(),
            review: None,
            reviewed: BTreeMap::new(),
            modal: None,
            armed: false,
            visible: false,
        };
        d.select_page(0);
        d
    }
    fn subject(&self) -> Subject {
        Subject(self.data.summary.kind, self.data.summary.id)
    }
    fn group(&self) -> Group {
        self.groups[self.tab]
    }
    fn indices(&self) -> Vec<usize> {
        self.data
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| Group::of(f) == self.group() && self.player.includes(f))
            .map(|(i, _)| i)
            .collect()
    }
    fn select_page(&mut self, page: usize) {
        let ids = self.indices();
        self.page = page.min(ids.len().saturating_sub(1) / ROWS);
        self.selected = ids.get(self.page * ROWS).copied()
    }
    fn changed(&self) -> bool {
        !self.draft.is_empty() || !self.arg.is_empty()
    }
    fn raw(&self, i: usize) -> String {
        self.staged(i)
            .map(|s| {
                if s == player_tools::REMOVE {
                    String::new()
                } else {
                    s
                }
            })
            .unwrap_or_else(|| original(&self.data.fields[i]))
    }
    fn read(&mut self, text: String) -> bool {
        if !self.visible || self.review.is_some() || self.modal.is_some() {
            return false;
        }
        if self.group().rule() {
            if self.arg == text {
                return false;
            }
            self.arg = text;
            return true;
        }
        let Some(i) = self.selected else { return false };
        let f = &self.data.fields[i];
        if text.contains('\0') || !f.editable || self.raw(i) == text {
            return false;
        }
        self.unmirror(i);
        let f = &self.data.fields[i];
        if text == original(f) {
            self.draft.remove(&i);
        } else {
            self.draft.insert(i, text);
        }
        true
    }
    fn plan(&self) -> Result<OfficePlan, &'static str> {
        let subject = self.subject();
        let scope = self.scopes[self.scope].clone();
        let task = if self.group().rule() && subject.0 == Athlete {
            self.player_rule()?
        } else if self.group().rule() {
            if !self.draft.is_empty() {
                return Err("rv_pending");
            }
            let parse = || self.arg.trim().parse::<i64>().map_err(|_| "invalid_value");
            let action = match self.rule {
                0 => {
                    let n = parse()?;
                    let (a, b) = if subject.0 == Team {
                        (0, crate::economy::MAX_MONEY)
                    } else {
                        (1, 100)
                    };
                    if !(a..=b).contains(&n) {
                        return Err("bulk_value_out_of_range");
                    }
                    Batch::Set(n)
                }
                1 if subject.0 == Staff => {
                    let n = parse()?;
                    if n == 0 || !(-100..=100).contains(&n) {
                        return Err("bulk_value_out_of_range");
                    }
                    Batch::Adjust(n)
                }
                2 if subject.0 == Staff => Batch::Max,
                _ => return Err("invalid_value"),
            };
            OfficeTask::Section(action)
        } else {
            self.validate_player()?;
            let mut edits = Vec::new();
            for (&i, s) in &self.draft {
                let f = &self.data.fields[i];
                let after = proposed(f, s).ok_or("invalid_edit_value")?;
                if after != f.value || scope != OfficeScope::One {
                    edits.push(Edit {
                        kind: subject.0,
                        id: subject.1,
                        key: f.key.clone(),
                        before: f.value.clone(),
                        after,
                    });
                }
            }
            if edits.is_empty() {
                return Err("no_change");
            }
            if scope != OfficeScope::One && edits.len() != 1 {
                return Err("of_single");
            }
            edits.sort_by_key(crate::records::write_order);
            OfficeTask::Fields(edits)
        };
        Ok(OfficePlan {
            subject,
            ticket: self.ticket,
            scope,
            task,
        })
    }
    fn valid(&self, r: &OfficeReview) -> bool {
        let Ok(p) = self.plan() else { return false };
        if r.subject != p.subject
            || r.ticket != p.ticket
            || r.token == 0
            || r.total == 0
            || r.total > 40000
            || r.page > r.last()
            || r.affected == 0
            || r.affected > r.scoped
            || r.affected > r.total
            || r.lines.len() != OFFICE_ROWS.min(r.total - r.page * OFFICE_ROWS)
        {
            return false;
        }
        if let Some(old) = &self.review {
            if (r.token, r.total, r.affected, r.scoped)
                != (old.token, old.total, old.affected, old.scoped)
                || r.page.abs_diff(old.page) != 1
            {
                return false;
            }
        } else if r.page != 0 {
            return false;
        }
        let mut seen = BTreeSet::new();
        for (i, line) in r.lines.iter().enumerate() {
            let e = &line.edit;
            let key = (e.id, crate::records::canonical_key(&e.key).to_owned());
            if self
                .reviewed
                .get(&key)
                .is_some_and(|(pos, prev)| *pos != r.page * OFFICE_ROWS + i || prev != line)
            {
                return false;
            }
            if e.kind != p.subject.0
                || e.before == e.after
                || !seen.insert(key)
                || line.label.is_empty()
            {
                return false;
            }
            match &p.scope {
                OfficeScope::One if e.id != p.subject.1 || r.scoped != 1 => return false,
                OfficeScope::Checked(ids) if ids.len() != r.scoped || !ids.contains(&e.id) => {
                    return false
                }
                _ => {}
            }
            if let Some(field) = self.data.fields.iter().find(|f| f.key == e.key) {
                if field.label != line.label || (e.id == p.subject.1 && field.value != e.before) {
                    return false;
                }
            } else {
                return false;
            }
            if e.kind == Athlete && !self.valid_player_line(line) {
                return false;
            }
            match &p.task {
                OfficeTask::PlayerRule { champions, action } => {
                    if !player_tools::valid_rule(line, champions.as_deref(), *action) {
                        return false;
                    }
                }
                OfficeTask::Fields(es) if p.scope == OfficeScope::One => {
                    if es.len() != r.total || es.get(r.page * OFFICE_ROWS + i) != Some(e) {
                        return false;
                    }
                }
                OfficeTask::Fields(es) => {
                    if es.len() != 1
                        || es[0].key != e.key
                        || es[0].after != e.after
                        || r.total != r.affected
                    {
                        return false;
                    }
                }
                OfficeTask::Section(action) => {
                    if e.kind == Staff
                        && !crate::staff::SKILLS
                            .iter()
                            .any(|s| e.key == format!("staff.{s}"))
                        || e.kind == Team && !crate::club::KEYS.contains(&e.key.as_str())
                    {
                        return false;
                    }
                    let want = match action {
                        Batch::Max => 100,
                        Batch::Set(v) => *v,
                        Batch::Adjust(v) => {
                            let Some(n) = e.before.as_i64() else {
                                return false;
                            };
                            n.saturating_add(*v).clamp(1, 100)
                        }
                    };
                    if e.after.as_f64() != Some(want as f64) {
                        return false;
                    }
                }
            }
        }
        if r.page == r.last() {
            let count = self.reviewed.len()
                + seen
                    .iter()
                    .filter(|k| !self.reviewed.contains_key(*k))
                    .count();
            let affected = self
                .reviewed
                .keys()
                .chain(seen.iter())
                .map(|k| k.0)
                .collect::<BTreeSet<_>>();
            if count != r.total || affected.len() != r.affected {
                return false;
            }
        }
        true
    }
    fn accept_page(&mut self, r: OfficeReview) {
        for (i, line) in r.lines.iter().enumerate() {
            let e = &line.edit;
            self.reviewed.insert(
                (e.id, crate::records::canonical_key(&e.key).to_owned()),
                (r.page * OFFICE_ROWS + i, line.clone()),
            );
        }
        self.review = Some(r);
        self.armed = false;
        self.visible = false;
    }
    fn cancel(&mut self) {
        self.reviewed.clear();
        self.armed = false;
        self.review = None;
        self.modal = None;
    }
    fn reset_all(&mut self) {
        self.cancel();
        self.draft.clear();
        self.arg.clear();
        self.rule = 0;
        self.scope = 0;
    }
}
impl State {
    pub(in crate::client) fn office_locked(&self) -> bool {
        self.office
            .as_ref()
            .is_some_and(|d| d.changed() || d.review.is_some() || d.modal.is_some())
    }
    pub(in crate::client) fn revoke_office(&mut self) {
        if let Some(d) = self.office.as_mut() {
            d.cancel();
            d.visible = false;
        }
    }
    pub(in crate::client) fn read_office(&mut self, ctx: &StableClient<'_>) {
        if let Some(d) = self.office.as_mut().filter(|d| d.visible) {
            if let Some(raw) = ctx.ui_text_edit_text(&scout::field_path(0)) {
                if d.read(raw) {
                    self.status("ready")
                }
            }
        }
    }
    pub(in crate::client) fn open_office(&mut self, ctx: &mut StableClient<'_>, s: Subject) {
        if !self.staged.is_empty() {
            self.status("rv_pending");
            return;
        }
        if self.office_locked() || self.pending.is_some() {
            return;
        }
        if s.0 == Athlete {
            self.active_champions = ctx.champion_names().into_iter().collect()
        }
        self.request(ctx, PendingKind::OfficeRead(s), Request::OfficeRead(s))
    }
    pub(in crate::client) fn office_card(
        &mut self,
        p: PendingKind,
        ticket: u64,
        data: Box<RecordDetail>,
    ) {
        let s = Subject(data.summary.kind, data.summary.id);
        if p != PendingKind::OfficeRead(s)
            || s.0 != self.kind
            || ticket == 0
            || !self.open
            || !self.scout.originates_here()
        {
            return self.request_failed("stale_preview");
        }
        let mut d = Desk::new(
            ticket,
            data,
            self.browse.selection.iter().copied().collect(),
        );
        if s.0 == Athlete {
            d.player.active = self.active_champions.clone();
        }
        if let Some(old) = self.office.as_ref().filter(|o| o.subject() == s) {
            d.player.restore(&old.player, &d.data.fields);
            if let Some(t) = d.groups.iter().position(|g| *g == old.group()) {
                d.tab = t;
                d.select_page(old.page);
            }
        }
        self.pending = None;
        self.office = Some(d);
        self.status("ready")
    }
    pub(in crate::client) fn office_review(&mut self, p: PendingKind, r: OfficeReview) {
        let wanted = if r.page == 0 && self.office.as_ref().is_some_and(|d| d.review.is_none()) {
            PendingKind::OfficePreview
        } else {
            PendingKind::OfficeNext(r.token, r.page)
        };
        if p != wanted || !self.open || !self.office.as_ref().is_some_and(|d| d.valid(&r)) {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        let d = self.office.as_mut().unwrap();
        d.accept_page(r);
        self.status("ready")
    }
    pub(in crate::client) fn office_written(
        &mut self,
        ctx: &mut StableClient<'_>,
        p: PendingKind,
        count: usize,
    ) {
        let PendingKind::OfficeWrite(s, token, expected, affected) = p else {
            return;
        };
        if self.office.as_ref().is_none_or(|d| d.subject() != s) || count == 0 || count != expected
        {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.roster.invalidate_undo();
        self.office_undo = token.map(|t| (s, t, count, affected));
        self.browse.loaded = false;
        self.browse.clear_detail();
        for b in self.browser_cache.values_mut() {
            b.loaded = false
        }
        self.transfer_source = None;
        self.transfer_destination = None;
        if let Some(d) = self.office.as_mut() {
            d.reset_all();
            d.visible = false
        }
        self.open_office(ctx, s)
    }
    pub(in crate::client) fn office_action(&mut self, ctx: &mut StableClient<'_>, input: Input) {
        if self.pending.is_some() || !self.roster.slots.contains(&input) {
            return;
        }
        let O(cmd) = input else { return };
        self.read_office(ctx);
        self.status("ready");
        let Some(d) = self.office.as_mut() else {
            return;
        };
        let s = d.subject();
        if cmd == Cancel {
            d.cancel();
            return;
        }
        if let Some(m) = d.modal {
            if cmd == Apply {
                if m == Modal::Discard {
                    d.reset_all();
                    return;
                }
                if let Some((_, token, count, n)) = self.office_undo.filter(|v| v.0 == s) {
                    self.request(
                        ctx,
                        PendingKind::OfficeWrite(s, None, count, n),
                        Request::OfficeUndo {
                            token,
                            subject: s,
                            count,
                        },
                    )
                }
            }
            return;
        }
        if let Some(r) = &d.review {
            let Ok(plan) = d.plan() else {
                return self.status("stale_preview");
            };
            let token = r.token;
            match cmd {
                Page(next) => {
                    let index = if next {
                        r.page + 1
                    } else {
                        r.page.saturating_sub(1)
                    };
                    if index <= r.last() && index != r.page {
                        d.armed = false;
                        self.request(
                            ctx,
                            PendingKind::OfficeNext(token, index),
                            Request::OfficePage { token, page: index },
                        )
                    }
                }
                Ack if r.page == r.last() && r.needs_ack(&plan) => d.armed = !d.armed,
                Apply if r.page == r.last() && d.armed == r.needs_ack(&plan) => {
                    let (total, n, acknowledged) = (r.total, r.affected, d.armed);
                    self.request(
                        ctx,
                        PendingKind::OfficeWrite(s, Some(token), total, n),
                        Request::OfficeConfirm {
                            token,
                            plan: Box::new(plan),
                            acknowledged,
                        },
                    )
                }
                _ => {}
            }
            return;
        }
        match cmd {
            Language => self.act(ctx, Action::Locale),
            Back | Reload | Special | Players | Colleagues | Undo if d.changed() => {
                d.modal = Some(Modal::Discard)
            }
            Back => {
                self.office = None;
                self.browse_page(ctx, self.browse.page, true)
            }
            Reload => self.open_office(ctx, s),
            Special => {
                self.office = None;
                if s.0 == Athlete {
                    self.finish_scout(ctx, false);
                    self.dashboard(ctx, Some(s.1))
                } else if s.0 == Staff {
                    self.open_staff(ctx, crate::staff::Selection::Person(s.1))
                } else {
                    self.open_club(ctx, s.1)
                }
            }
            Players | Colleagues if s.0 == Team => {
                self.office = None;
                self.office_roster(ctx, s.1, if cmd == Players { Athlete } else { Staff })
            }
            Undo if self.office_undo.is_some_and(|v| v.0 == s) => d.modal = Some(Modal::Undo),
            Discard => d.modal = Some(Modal::Discard),
            ToggleTrait | ClearTrait | ToggleRegion | MaxRegion | CycleChampions
            | CheckChampion(_) | ClearChampions
                if s.0 == Athlete =>
            {
                d.player_action(cmd)
            }
            Rule(n) if n <= 2 && s.0 != Team => {
                d.rule = n;
                d.arg.clear()
            }
            Tab(t) if t < d.groups.len() => {
                if t == d.tab {
                    return;
                }
                if (d.groups[t].rule() || d.group().rule()) && d.changed() {
                    return self.status("rv_pending");
                }
                d.rule = 0;
                d.tab = t;
                d.select_page(0)
            }
            Page(next) => d.select_page(if next {
                d.page + 1
            } else {
                d.page.saturating_sub(1)
            }),
            Row(i)
                if d.indices()
                    .iter()
                    .skip(d.page * ROWS)
                    .take(ROWS)
                    .any(|x| *x == i) =>
            {
                d.selected = Some(i)
            }
            Scope(i) if i < d.scopes.len() => d.scope = i,
            Reset => {
                if d.group().rule() {
                    d.arg.clear();
                    d.rule = 0
                } else if let Some(i) = d.selected {
                    d.unmirror(i);
                    d.draft.remove(&i);
                }
            }
            CopyCurrent if d.scope != 0 && d.draft.is_empty() => {
                if let Some(i) = d.selected {
                    let f = &d.data.fields[i];
                    if f.editable {
                        d.draft.insert(
                            i,
                            if f.value.is_null() {
                                player_tools::REMOVE.into()
                            } else {
                                original(f)
                            },
                        );
                    }
                }
            }
            Choice => {
                if let Some(i) = d.selected {
                    let f = &d.data.fields[i];
                    if let Some(keys) = crate::records::field_options(&f.key).filter(|_| f.editable)
                    {
                        if let Some(at) = keys.iter().position(|s| *s == d.raw(i)) {
                            d.visible = true;
                            d.read(keys[(at + 1) % keys.len()].into());
                            d.visible = false
                        }
                    }
                }
            }
            Preview => match d.plan() {
                Ok(plan) => self.request(
                    ctx,
                    PendingKind::OfficePreview,
                    Request::OfficePreview(Box::new(plan)),
                ),
                Err(key) => self.status(key),
            },
            _ => {}
        }
    }
}
