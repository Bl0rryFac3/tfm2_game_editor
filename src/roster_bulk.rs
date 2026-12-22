//! Design A bulk attribute workspace. Keep explicit selection separate from any filter.
use super::super::{workspace_label, Area, PendingKind, State};
use super::*;
use crate::bulk::{self, Cell, Plan, Player, Recipe, Rule, FIELDS, ROWS};
use crate::protocol::{RecordKind, Request};
use std::collections::BTreeMap;

#[path = "bulk_panel.rs"]
mod panel;
#[cfg(test)]
#[path = "bulk_client_tests.rs"]
mod tests;

const MAX_PRESETS: usize = 8;
type Library = BTreeMap<String, Recipe>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Edit,
    Save,
    Library,
}
struct Review {
    armed: bool,
    token: u64,
    page: usize,
}
pub(super) struct Page {
    from_scout: bool,
    players: Vec<Player>,
    hidden: usize,
    field: usize,
    raw: [String; FIELDS],
    adjust: [bool; FIELDS],
    page: usize,
    mode: Mode,
    review: Option<Review>,
    library: Library,
    writable: bool,
    pick: usize,
    name: String,
    deleting: bool,
    notice: Option<&'static str>,
}

fn parse(raw: &str, adjust: bool) -> Result<Option<Rule>, ()> {
    let s = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let digits = if adjust {
        s.strip_prefix(['+', '-']).unwrap_or(s)
    } else {
        s
    };
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|x| x.is_ascii_digit()) {
        return Err(());
    }
    let r = if adjust {
        Rule::Adjust(s.parse().map_err(|_| ())?)
    } else {
        Rule::Set(s.parse().map_err(|_| ())?)
    };
    r.valid().then_some(Some(r)).ok_or(())
}

impl Page {
    fn new(players: Vec<Player>, hidden: usize, library: Library, writable: bool) -> Self {
        Self {
            from_scout: false,
            players,
            hidden,
            field: 0,
            raw: Default::default(),
            adjust: [false; FIELDS],
            page: 0,
            mode: Mode::Edit,
            review: None,
            library,
            writable,
            pick: 0,
            name: String::new(),
            deleting: false,
            notice: None,
        }
    }
    fn ids(&self) -> Vec<usize> {
        self.players.iter().map(|p| p.id).collect()
    }
    fn clean(&self) -> bool {
        self.raw.iter().all(String::is_empty)
    }
    fn rules(&self) -> Option<Recipe> {
        let mut rules = [None; FIELDS];
        for (i, r) in rules.iter_mut().enumerate() {
            *r = parse(&self.raw[i], self.adjust[i]).ok()?;
        }
        Some(rules)
    }
    fn plan(&self) -> Option<Box<Plan>> {
        let rules = self.rules()?;
        if !bulk::valid(&rules) {
            return None;
        }
        let plan = Box::new(Plan {
            players: self.players.clone(),
            rules,
        });
        (!plan.edits().is_empty()).then_some(plan)
    }
    fn allowed_undo(&self, v: &View) -> Option<(u64, usize)> {
        let (ids, t, n) = v.group_undo.as_ref()?;
        (self.clean() && self.mode == Mode::Edit && self.review.is_none() && *ids == self.ids())
            .then_some((*t, *n))
    }
    fn load(&mut self, r: Recipe) {
        if !bulk::valid(&r) || !self.clean() {
            return;
        }
        self.field = r.iter().position(Option::is_some).unwrap();
        for (i, rule) in r.iter().enumerate() {
            self.adjust[i] = matches!(rule, Some(Rule::Adjust(_)));
            self.raw[i] = match rule {
                Some(Rule::Set(x)) => x.to_string(),
                Some(Rule::Adjust(x)) => format!("{x:+}"),
                None => String::new(),
            };
        }
        self.page = 0;
        self.mode = Mode::Edit;
        self.notice = Some("bx_loaded");
    }
    fn selected(&self) -> Option<(&String, &Recipe)> {
        self.library.iter().nth(self.pick)
    }
    fn modified_presets(&self, save: bool) -> Result<Library, &'static str> {
        if !self.writable || self.review.is_some() {
            return Err("bx_locked");
        }
        let mut lib = self.library.clone();
        if save && self.mode == Mode::Save {
            let name = workspace_label(&self.name)
                .filter(|n| n.chars().count() <= 24)
                .ok_or("bx_name")?;
            if lib.len() >= MAX_PRESETS {
                return Err("bx_full");
            }
            if lib.keys().any(|k| k.to_lowercase() == name.to_lowercase()) {
                return Err("bx_exists");
            }
            let r = self
                .rules()
                .filter(bulk::valid)
                .ok_or("invalid_edit_value")?;
            lib.insert(name.to_owned(), r);
        } else if !save && self.mode == Mode::Library && self.deleting {
            let key = self.selected().ok_or("bx_locked")?.0;
            lib.remove(key);
        } else {
            return Err("bx_locked");
        }
        Ok(lib)
    }
    pub(super) fn entry(&self) -> Option<String> {
        if self.review.is_some() {
            return None;
        }
        match self.mode {
            Mode::Edit => Some(self.raw[self.field].clone()),
            Mode::Save => Some(self.name.clone()),
            Mode::Library => None,
        }
    }
    pub(super) fn type_text(&mut self, value: String) -> bool {
        if self.entry().is_none_or(|old| value == old) {
            return false;
        }
        if self.mode == Mode::Save {
            self.name = value
        } else {
            self.raw[self.field] = value
        }
        self.notice = None;
        true
    }
    fn accept(
        &mut self,
        k: PendingKind,
        token: u64,
        page: usize,
        total: usize,
        cells: Vec<Cell>,
    ) -> bool {
        let Some(plan) = self.plan() else {
            return false;
        };
        if token == 0 || self.mode != Mode::Edit {
            return false;
        }
        let expected = plan.cells();
        let ok = match (&self.review, k) {
            (None, PendingKind::GroupPreview) => page == 0,
            (Some(r), PendingKind::GroupNext(t, i)) => {
                t == r.token && token == t && page == i && r.page.abs_diff(i) == 1
            }
            _ => false,
        };
        if !ok
            || expected.len() != total
            || page >= total.div_ceil(ROWS)
            || cells != expected[page * ROWS..total.min((page + 1) * ROWS)]
        {
            return false;
        }
        self.review = Some(Review {
            token,
            page,
            armed: false,
        });
        self.notice = None;
        true
    }
    fn confirm(&self) -> Option<(u64, Box<Plan>)> {
        let r = self.review.as_ref()?;
        let p = self.plan()?;
        (r.armed && r.page + 1 == p.cells().len().div_ceil(ROWS)).then_some((r.token, p))
    }
    pub(super) fn local(&mut self, input: Input) {
        if self.review.is_some() {
            if input == Input::CancelReview {
                self.review = None;
            } else if input == Input::Arm {
                if let Some(p) = self.plan() {
                    let r = self.review.as_mut().unwrap();
                    if r.page + 1 == p.cells().len().div_ceil(ROWS) {
                        r.armed = !r.armed
                    }
                }
            }
            return;
        }
        self.notice = None;
        if self.mode != Mode::Edit {
            match input {
                Input::CancelReview => {
                    self.mode = Mode::Edit;
                    self.deleting = false;
                }
                Input::PickPreset(i) if self.mode == Mode::Library && i < self.library.len() => {
                    self.pick = i;
                    self.deleting = false;
                }
                Input::LoadPreset if self.mode == Mode::Library && !self.deleting => {
                    if let Some((_, r)) = self.selected() {
                        self.load(*r)
                    }
                }
                Input::DeletePreset if self.mode == Mode::Library && self.writable => {
                    self.deleting = true
                }
                _ => {}
            }
            return;
        }
        match input {
            Input::Select(i) if i < FIELDS => self.field = i,
            Input::SetMode(adj) if self.adjust[self.field] != adj => {
                self.adjust[self.field] = adj;
                self.raw[self.field].clear();
            }
            Input::Restore => self.raw[self.field].clear(),
            Input::Discard => {
                self.raw = Default::default();
                self.adjust = [false; FIELDS];
            }
            Input::Page(next) => {
                self.page = if next {
                    (self.page + 1).min((self.players.len() - 1) / ROWS)
                } else {
                    self.page.saturating_sub(1)
                }
            }
            Input::Presets if self.clean() && !self.library.is_empty() => {
                self.mode = Mode::Library;
                self.pick = 0;
                self.deleting = false;
            }
            Input::SaveAs if self.writable && self.rules().is_some_and(|r| bulk::valid(&r)) => {
                self.mode = Mode::Save;
                self.name.clear();
            }
            _ => {}
        }
    }
}
impl State {
    pub(in crate::client) fn group_action(
        &mut self,
        ctx: &mut StableClient<'_>,
        input: Input,
    ) -> bool {
        if self.roster.group.is_none() {
            if input != Input::GroupOpen
                || self.roster.active()
                || self.kind != RecordKind::Athlete
                || !matches!(self.area, Area::Search | Area::Players)
            {
                return false;
            }
            let ids: Vec<_> = self.browse.selection.iter().copied().collect();
            if !self.staged.is_empty() {
                self.status("rv_pending")
            } else if !bulk::valid_ids(&ids) {
                self.status("bx_limit")
            } else {
                self.request(ctx, PendingKind::Group(None), Request::Group(ids))
            }
            return true;
        }
        let p = self.roster.group.as_ref().unwrap();
        let ids = p.ids();
        if !self
            .browse
            .selection
            .iter()
            .copied()
            .eq(ids.iter().copied())
            || self.kind != RecordKind::Athlete
            || !self.staged.is_empty()
        {
            self.status("stale_preview");
            return true;
        }
        self.dirty = true;
        let edit = p.review.is_none() && p.mode == Mode::Edit;
        match input {
            Input::Language => self.act(ctx, Action::Locale),
            Input::Back if edit && p.clean() => {
                self.roster.hide(ctx);
                self.status("ready");
                if !self.browse.loaded {
                    self.list(ctx, self.browse.page);
                }
            }
            Input::Preview if edit => {
                if let Some(plan) = p.plan() {
                    self.request(ctx, PendingKind::GroupPreview, Request::GroupPreview(plan))
                }
            }
            Input::Page(next) if p.review.is_some() => {
                let r = p.review.as_ref().unwrap();
                let page = if next {
                    r.page + 1
                } else {
                    r.page.saturating_sub(1)
                };
                if page != r.page
                    && p.plan()
                        .is_some_and(|q| page < q.cells().len().div_ceil(ROWS))
                {
                    let token = r.token;
                    self.request(
                        ctx,
                        PendingKind::GroupNext(token, page),
                        Request::GroupPage { token, page },
                    )
                }
            }
            Input::Apply => {
                if let Some((token, plan)) = p.confirm() {
                    self.request(
                        ctx,
                        PendingKind::GroupWrite(Some(token), plan.edits().len()),
                        Request::GroupConfirm { token, plan },
                    )
                }
            }
            Input::Undo => {
                if let Some((token, count)) = p.allowed_undo(&self.roster) {
                    self.request(
                        ctx,
                        PendingKind::GroupWrite(None, count),
                        Request::GroupUndo { token, ids },
                    )
                }
            }
            Input::SaveRecipe | Input::DeletePreset if input == Input::SaveRecipe || p.deleting => {
                let save = input == Input::SaveRecipe;
                let update = p.modified_presets(save);
                let result = match (update, self.workspace.clone()) {
                    (Ok(lib), Some(mut work)) => {
                        work.attribute_presets = lib.clone();
                        if self.write_workspace(ctx, work) {
                            let p = self.roster.group.as_mut().unwrap();
                            p.library = lib;
                            p.mode = Mode::Edit;
                            p.deleting = false;
                            if save {
                                "bx_saved"
                            } else {
                                "bx_deleted"
                            }
                        } else {
                            "bx_locked"
                        }
                    }
                    (Err(e), _) => e,
                    _ => "bx_locked",
                };
                self.status("ready");
                self.roster.group.as_mut().unwrap().notice = Some(result)
            }
            _ => self.roster.group.as_mut().unwrap().local(input),
        }
        true
    }
    pub(in crate::client) fn group_received(
        &mut self,
        ctx: &mut StableClient<'_>,
        k: PendingKind,
        players: Vec<Player>,
    ) {
        let PendingKind::Group(msg) = k else {
            return self.request_failed("stale_preview");
        };
        let ids: Vec<_> = players.iter().map(|p| p.id).collect();
        if !bulk::valid_ids(&ids)
            || self.kind != RecordKind::Athlete
            || !ids
                .iter()
                .copied()
                .eq(self.browse.selection.iter().copied())
            || players
                .iter()
                .any(|p| p.name.is_empty() || p.stats.iter().any(|&n| n > 100))
        {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        if self.open {
            let lib = self
                .workspace
                .as_ref()
                .map(|w| w.attribute_presets.clone())
                .unwrap_or_default();
            let mut p = Page::new(
                players,
                self.browse.hidden_selected,
                lib,
                self.workspace.is_some() && ctx.save_can_write(),
            );
            p.from_scout = self.scout.originates_here();
            p.notice = msg;
            self.roster.group = Some(p);
        }
        self.status("ready")
    }
    pub(in crate::client) fn group_review(
        &mut self,
        k: PendingKind,
        token: u64,
        page: usize,
        total: usize,
        cells: Vec<Cell>,
    ) {
        if self.open
            && !self
                .roster
                .group
                .as_mut()
                .is_some_and(|p| p.accept(k, token, page, total, cells))
        {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.status("ready")
    }
    pub(in crate::client) fn group_written(
        &mut self,
        ctx: &mut StableClient<'_>,
        k: PendingKind,
        count: usize,
    ) {
        let PendingKind::GroupWrite(token, n) = k else {
            return self.request_failed("stale_preview");
        };
        if count == 0 || n != count {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.roster.invalidate_undo();
        self.browse.loaded = false;
        for b in self.browser_cache.values_mut() {
            b.loaded = false
        }
        let msg = if token.is_some() {
            "rv_applied"
        } else {
            "rv_undone"
        };
        if let Some(p) = self.roster.group.as_ref().filter(|_| self.open) {
            let ids = p.ids();
            self.roster.group_undo = token.map(|t| (ids.clone(), t, n));
            self.request(ctx, PendingKind::Group(Some(msg)), Request::Group(ids))
        } else {
            self.status(msg)
        }
    }
}
