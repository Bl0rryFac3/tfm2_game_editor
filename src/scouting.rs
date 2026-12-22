//! Design A front end for the existing Search browser and career workspace.
//! A visible record is identified by kind and ID. Paging never infers a selection.
use super::super::{
    date_only, parse_filters, region_label, sort_key, workspace_label, Area, Browser, PendingKind, State,
    COMPARISON_COLUMNS, EDITOR_FONT,
};
use super::*;
use crate::protocol::{BrowseFilters, BrowseSort, RecordKind, RecordSummary};
use std::collections::BTreeSet;
use RecordKind::{Athlete, Staff, Team};

#[path = "scouting_panel.rs"]
mod panel;
#[path = "selection_review.rs"]
mod checks;
use checks::CheckReview;
pub(super) use panel::cell;
#[cfg(test)]
#[path = "scouting_tests.rs"]
mod tests;
const ROWS: usize = 12;
const FIELDS: usize = 9;
const QUERY: usize = 0;
const DRAFT_NODE: &str = "main.tfm2_roster.visual.card.search_draft";
const REFOCUS_NODE: &str = "main.tfm2_roster.visual.card.search_draft.refocus";
#[path = "search_focus.rs"]
mod focus;
use focus::Prompt;
const SAMPLE_US: u64 = 125_000;

// One transition per change. There is no need to rebuild the list or
// touch the caret to show that its current contents belong to another query.
#[derive(Default)]
struct SearchNotice {
    visible: Option<Prompt>,
    elapsed: u64,
}

impl SearchNotice {
    fn bind(&mut self, draft: Option<Prompt>) {
        self.visible = draft;
        self.elapsed = 0;
    }
    fn due(&mut self, dt: u64) -> bool {
        if self.visible.is_none() {
            return false;
        }
        self.elapsed = self.elapsed.saturating_add(dt);
        if self.elapsed < SAMPLE_US {
            return false;
        }
        self.elapsed = 0;
        true
    }
}
const LIST: usize = 7;
const TAG: usize = 8;
#[derive(Default, Copy, Clone, Debug, Eq, PartialEq)]
pub(in crate::client) enum Pane {
    #[default]
    Filters,
    Lists,
    Columns,
    Card(RecordKind, usize),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum Command {
    Pane(Pane),
    Kind(RecordKind),
    Check(RecordKind, usize),
    Economy,
    Directory,
    Manage(usize),
    Coach(usize),
    Finance(usize),
    Batch(RecordKind, usize),
    Open(RecordKind, usize),
    Go,
    Reset,
    Clear,
    Order(BrowseSort),
    Position,
    Free,
    SortNext,
    Page(bool),
    All,
    None,
    ReviewChecks,
    ReviewPage(bool),
    ToggleKeep(RecordKind, usize),
    KeepPage,
    ResetChecks,
    DropChecks,
    UpdateChecks,
    Bulk,
    Cycle,
    Use,
    Unlink,
    Save,
    Delete,
    Tag(usize, bool),
    Column(usize),
    Defaults,
    Cancel,
    Confirm,
    Workspace,
    Home,
    Close,
    Language,
    Refresh,
}
#[derive(Clone, Debug, Eq, PartialEq)]
enum Consent {
    Checks(Box<CheckReview>),
    Delete(String, BTreeSet<usize>),
    Replace(String, BTreeSet<usize>, BTreeSet<usize>),
}
// The SDK reuses native controls. A pending read owns only the fields
// actually mounted for this exact directory, pane and request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SearchForm {
    serial: u64,
    area: Area,
    kind: RecordKind,
    pane: Pane,
}

#[derive(Default)]
pub(in crate::client) struct Scout {
    home: Option<(Area, RecordKind)>,
    // The last ordinary directory is independent of the temporary picker,
    // the current card and the route back to the dashboard.
    last_directory: Option<(Area, RecordKind)>,
    kind: Option<RecordKind>,
    pane: Pane,
    draft: BrowseFilters,
    values: [String; FIELDS],
    shown: Vec<usize>,
    loading_form: Option<SearchForm>,
    notice: SearchNotice,
    pending_page: usize,
    consent: Option<Consent>,
}

impl Browser {
    pub(in crate::client) fn align(&mut self, size: usize) {
        if let Some(index) = self.anchor {
            self.page = index / size;
        }
    }
    pub(in crate::client) fn accept_anchor(&mut self, page: usize, size: usize, total: usize) {
        if self.anchor.is_none_or(|n| n / size != page || n >= total) {
            self.anchor = Some(page * size);
        }
    }
    fn visible(&self, k: RecordKind, id: usize) -> Option<&RecordSummary> {
        if !self.loaded {
            return None;
        }
        self.records.iter().find(|r| r.kind == k && r.id == id)
    }
    fn counts(&self) -> (usize, usize, usize) {
        let here = self
            .records
            .iter()
            .filter(|r| self.selection.contains(&r.id))
            .count();
        (
            here,
            self.selection
                .len()
                .saturating_sub(here + self.hidden_selected),
            self.hidden_selected,
        )
    }
    fn reflow(&mut self, size: usize) {
        self.align(size);
        self.loaded = false;
        self.records.clear();
        self.hidden_selected = 0;
    }
}

impl Scout {
    pub(in crate::client) fn clear_query(&mut self) {
        self.values[QUERY].clear()
    }
    pub(in crate::client) fn originates_here(&self) -> bool {
        self.home.is_some()
    }
    fn sync(&mut self, b: &Browser) {
        self.draft = b.filters.clone();
        self.values[QUERY] = b.query.clone();
        let f = &b.filters;
        let fields = [
            f.team.map(|v| v.to_string()),
            f.region.map(|v| v.to_string()),
            f.age_min.map(|v| v.to_string()),
            f.age_max.map(|v| v.to_string()),
            f.potential_min.map(|v| v.to_string()),
            f.potential_max.map(|v| v.to_string()),
        ];
        for (i, v) in fields.into_iter().enumerate() {
            self.values[i + 1] = v.unwrap_or_default();
        }
    }
    fn capture_submission(&mut self, mut read: impl FnMut(usize) -> Option<String>) -> bool {
        if !self.shown.contains(&QUERY) {
            return false;
        }
        let mut fields = Vec::with_capacity(self.shown.len());
        for &i in &self.shown {
            let Some(value) = read(i) else { return false };
            fields.push((i, value));
        }
        for (i, value) in fields {
            self.values[i] = value;
        }
        true
    }

    fn submitted(&self, b: &Browser) -> Result<(String, BrowseFilters), &'static str> {
        let q = self.values[QUERY].trim();
        if q.chars().count() > 100 {
            return Err("bx_query_limit");
        }
        let mut f = parse_filters(
            &self.draft,
            std::array::from_fn(|i| self.values[i + 1].clone()),
        )
        .map_err(|_| "invalid_filter")?;
        // Lists belong to the live browser. A filter draft cannot restore a
        // deleted or replaced list snapshot.
        f.ids = b.filters.ids.clone();
        Ok((q.to_owned(), f))
    }
}
impl State {
    pub(in crate::client) fn scouting(&self) -> bool {
        self.office.is_none()
            && self.market.is_none()
            && self.scout.home.is_some()
            && !self.roster.active()
            && !self.gate()
            && self.receipt.is_none()
    }
    pub(in crate::client) fn result_size(&self) -> usize {
        if self.scout.home.is_some() {
            ROWS
        } else {
            self.page_size
        }
    }
    pub(in crate::client) fn prepare_results(&mut self, page: usize, size: usize) {
        let b = &mut self.browse;
        if b.anchor.is_none_or(|n| n / size != page) {
            b.anchor = Some(page.saturating_mul(size))
        }
        if self.scout.home.is_some() {
            self.scout.loading_form = None;
            self.scout.pending_page = page;
            b.loaded = false;
            b.records.clear();
            b.hidden_selected = 0;
        }
    }
    pub(in crate::client) fn valid_results(
        &self,
        page: usize,
        pages: usize,
        total: usize,
        records: &[RecordSummary],
        hidden: usize,
    ) -> bool {
        let count = total.div_ceil(ROWS).max(1);
        let expected = self.scout.pending_page.min(count - 1);
        let mut ids = BTreeSet::new();
        if pages != count
            || page != expected
            || records.len() != ROWS.min(total - expected * ROWS)
            || !records
                .iter()
                .all(|r| r.kind == self.kind && ids.insert(r.id))
        {
            return false;
        }
        let selected = &self.browse.selection;
        let shown = selected.intersection(&ids).count();
        hidden <= selected.len() - shown && selected.len() - hidden - shown <= total - records.len()
    }
    pub(in crate::client) fn reconcile_scout(&mut self) {
        if let Pane::Card(k, id) = self.scout.pane {
            if self.browse.visible(k, id).is_none() {
                self.scout.pane = Pane::Filters;
                self.scout.values[TAG].clear();
            }
        }
    }
    pub(super) fn office_roster(
        &mut self,
        ctx: &mut StableClient<'_>,
        id: usize,
        kind: RecordKind,
    ) {
        self.scout_switch(kind);
        self.browse.query.clear();
        self.browse.active_saved_list = None;
        self.browse.filters = BrowseFilters {
            team: Some(id),
            ..Default::default()
        };
        self.browse.anchor = None;
        self.browse.clear_detail();
        self.scout.sync(&self.browse);
        self.browse_page(ctx, 0, true);
    }
    pub(super) fn scout_destination(&self) -> (Area, RecordKind) {
        self.scout.last_directory.unwrap_or_else(|| {
            let kind = if self.area == Area::Search { self.kind } else { Athlete };
            (Area::Search, kind)
        })
    }
    pub(super) fn can_resume_scout(&self) -> bool {
        self.scout.last_directory.is_some()
    }
    // Read just the checked IDs. Cached pages and hidden counts must be
    // refreshed by the server before they can be shown or acted on.
    pub(super) fn checked_count(&self, area: Area, kind: RecordKind) -> usize {
        if (area, kind) == (self.area, self.kind) {
            self.browse.selection.len()
        } else {
            self.browser_cache.get(&(area, kind)).map_or(0, |b| b.selection.len())
        }
    }
    fn park_directory(&mut self) {
        let (area, kind) = self.scout_destination();
        self.home_and_visit(area, kind);
    }
    fn home_and_visit(&mut self, area: Area, kind: RecordKind) {
        self.scout.home = Some((self.area, self.kind));
        self.scout_area(area, kind);
    }
    fn scout_switch(&mut self, kind: RecordKind) {
        self.scout_area(Area::Search, kind)
    }
    fn scout_area(&mut self, area: Area, kind: RecordKind) {
        {
            self.browse.reflow(self.page_size);
        }
        self.exchange_browser(area, kind);
        if matches!(
            (area, kind),
            (Area::Search, _) | (Area::Players, Athlete) | (Area::Staff, Staff) | (Area::Teams, Team)
        ) {
            self.scout.last_directory = Some((area, kind));
        }
        self.scout.kind = Some(kind);
        self.scout.pane = Pane::Filters;
        self.scout.values[TAG].clear();
        self.browse.reflow(ROWS);
        self.scout.sync(&self.browse);
    }
    pub(in crate::client) fn start_scout(&mut self, ctx: &mut StableClient<'_>) {
        if self.nav.alert
            || self.pending.is_some()
            || self.roster.editing()
            || self.scout.home.is_some()
            || self.review.is_some()
            || self.receipt.is_some()
            || self.performance_review
        {
            return;
        }
        self.remember();
        self.cancel_read();
        self.roster.hide(ctx);
        self.park_directory();
        self.browse_page(ctx, self.browse.page, true);
    }
    fn unpark_directory(&mut self, tools: bool) {
        let Some((area, kind)) = self.scout.home.take() else {
            return;
        };
        self.scout.consent = None;
        self.scout.shown.clear();
        self.scout.notice.bind(None);
        self.scout.loading_form = None;
        self.scout.values[TAG].clear();
        self.browse.reflow(self.page_size);
        if tools {
            self.scout.kind = Some(self.kind);
        } else {
            self.exchange_browser(area, kind);
        }
    }
    pub(in crate::client) fn finish_scout(&mut self, ctx: &mut StableClient<'_>, tools: bool) {
        if self.scout.home.is_none() {
            return;
        }
        self.unpark_directory(tools);
        self.roster.conceal(ctx);
        if tools {
            self.studio = Default::default();
            self.transfer_source = None;
            self.transfer_destination = None;
            self.status("ready");
        }
    }
    pub(super) fn directory(&mut self, ctx: &mut StableClient<'_>, area: Area, kind: RecordKind) {
        self.home_and_visit(area, kind);
        self.browse_page(ctx, self.browse.page, true);
    }
    fn inspect(&mut self, p: Pane) {
        if p == self.scout.pane {
            return;
        }
        match p {
            Pane::Card(k, id) => {
                if k != self.kind || self.browse.visible(k, id).is_none() {
                    return;
                }
                self.scout.values[TAG] = self
                    .workspace
                    .as_ref()
                    .and_then(|w| w.tags.get(&id))
                    .cloned()
                    .unwrap_or_default();
            }
            Pane::Lists if self.kind != Athlete => return,
            _ => {}
        }
        self.scout.pane = p;
    }
    fn consent_for(&self, delete: bool) -> Option<Consent> {
        if self.kind != Athlete || self.scout.pane != Pane::Lists {
            return None;
        }
        let name = if delete {
            self.selected_list.as_deref()?
        } else {
            workspace_label(&self.scout.values[LIST])?
        };
        let old = self.workspace.as_ref()?.lists.get(name)?.clone();
        Some(if delete {
            Consent::Delete(name.into(), old)
        } else {
            Consent::Replace(name.into(), old, self.browse.selection.clone())
        })
    }
    fn confirm_list(&mut self, ctx: &mut StableClient<'_>, c: Consent) {
        let delete = matches!(c, Consent::Delete(..));
        if self.consent_for(delete) != Some(c) {
            self.status("stale_preview");
            return;
        }
        if delete {
            self.delete_list(ctx)
        } else {
            self.save_named_list(ctx, self.scout.values[LIST].clone())
        }
    }
    fn can_tag(&self, id: usize) -> bool {
        self.kind == Athlete
            && self.scout.pane == Pane::Card(Athlete, id)
            && self.browse.visible(Athlete, id).is_some()
    }
    fn scout_tag(&mut self, ctx: &mut StableClient<'_>, id: usize, clear: bool) {
        if !self.can_tag(id) {
            return;
        }
        let Some(mut workspace) = self.workspace.clone() else {
            self.status("list_unavailable");
            return;
        };
        if clear {
            workspace.tags.remove(&id);
        } else {
            let Some(t) = workspace_label(&self.scout.values[TAG]) else {
                self.status("tag_invalid");
                return;
            };
            workspace.tags.insert(id, t.to_owned());
        }
        if self.write_workspace(ctx, workspace) {
            self.scout.values[TAG] = self
                .workspace
                .as_ref()
                .and_then(|w| w.tags.get(&id))
                .cloned()
                .unwrap_or_default();
            self.status("tag_saved");
            if self.tag_query().is_some() {
                self.list(ctx, self.browse.page)
            }
        }
    }
    fn inspect_open(&mut self, ctx: &mut StableClient<'_>, k: RecordKind, id: usize) {
        if k != self.kind || self.browse.visible(k, id).is_none() {
            return;
        }
        if self.area == Area::Transfers {
            self.pick_transfer(ctx, id);
            return;
        }
        if k == Athlete {
            self.finish_scout(ctx, false);
            self.dashboard(ctx, Some(id))
        } else {
            self.open_office(ctx, crate::protocol::Subject(k, id))
        }
    }
    pub(in crate::client) fn scout_action(&mut self, ctx: &mut StableClient<'_>, input: Input) {
        use Command as C;
        if !self.roster.slots.contains(&input) || self.pending.is_some() || !self.scouting() {
            return;
        }
        let Input::Scout(cmd) = input else { return };
        if matches!(cmd, C::Go | C::ReviewChecks | C::None) && self.scout.consent.is_none() {
            // A search or a review that hides the directory needs all mounted
            // inputs. A missing SDK value is not an empty string. Leave the
            // native controls in place for a deliberate retry.
            if !self.scout.capture_submission(|i| ctx.ui_text_edit_text(&field_path(i))) {
                self.display_notice(ctx, Prompt::Refocus);
                return;
            }
        } else {
            self.read_scout_fields(ctx);
        }
        self.status("ready");
        if let Some(c) = self.scout.consent.take() {
            if let Consent::Checks(review) = c {
                if self.review_checks(review, cmd) {
                    // Off-page IDs can be a mix of matches and non-matches.
                    // Only the original Browse request can recount them.
                    self.list(ctx, self.browse.page);
                }
            } else if cmd == C::Confirm {
                self.confirm_list(ctx, c);
            }
            return;
        }
        match cmd {
            C::Home => {
                self.finish_scout(ctx, false);
                self.dashboard(ctx, None)
            }
            C::Close if self.locked() => self.status("rv_pending"),
            C::Close => self.close(ctx),
            C::Economy => self.start_market(ctx, false),
            C::Coach(id)
                if self.kind == Staff
                    && self.scout.pane == Pane::Card(Staff, id)
                    && self.browse.visible(Staff, id).is_some() =>
            {
                self.open_staff(ctx, crate::staff::Selection::Person(id))
            }
            C::Manage(id)
                if self.kind == Athlete
                    && self.scout.pane == Pane::Card(Athlete, id)
                    && self.browse.visible(Athlete, id).is_some() =>
            {
                self.open_office(ctx, crate::protocol::Subject(Athlete, id))
            }
            C::Directory if self.area != Area::Transfers => {
                let separate = match self.kind {
                    Athlete => Area::Players,
                    Staff => Area::Staff,
                    Team => Area::Teams,
                };
                self.scout_area(
                    if self.area == Area::Search {
                        separate
                    } else {
                        Area::Search
                    },
                    self.kind,
                );
                self.browse_page(ctx, self.browse.page, true)
            }
            C::Workspace => {
                let transfer = self.area == Area::Transfers;
                self.finish_scout(ctx, !transfer);
                if transfer {
                    self.studio.page = studio::Page::Move;
                }
            }
            C::Language => self.act(ctx, Action::Locale),
            C::Refresh => self.browse_page(ctx, self.browse.page, true),
            C::Kind(k) => {
                if k != self.kind && self.area != Area::Transfers {
                    self.scout_switch(k);
                    self.list(ctx, self.browse.page)
                }
            }
            C::Pane(p) => self.inspect(p),
            C::Check(k, id) => {
                if k == self.kind && self.browse.visible(k, id).is_some() {
                    if !self.browse.selection.remove(&id) {
                        self.browse.selection.insert(id);
                    }
                }
            }
            C::Open(k, id) => self.inspect_open(ctx, k, id),
            C::Batch(k, id)
                if self.scout.pane == Pane::Card(k, id)
                    && self.kind == k
                    && self.browse.visible(k, id).is_some() =>
            {
                self.finish_scout(ctx, true);
                self.batch_record(ctx, k, id, None);
            }
            C::Finance(id)
                if self.kind == Team
                    && self.scout.pane == Pane::Card(Team, id)
                    && self.browse.visible(Team, id).is_some() =>
            {
                self.open_club(ctx, id)
            }
            C::All => self.act(ctx, Action::SelectPage),
            C::None | C::ReviewChecks => self.start_check_review(cmd == C::None),
            C::Bulk if self.kind == Athlete && self.browse.loaded => {
                self.group_action(ctx, Input::GroupOpen);
            }
            C::Go => match self.scout.submitted(&self.browse) {
                Ok((q, f)) => {
                    self.browse.query = q;
                    self.browse.filters = f;
                    self.scout.sync(&self.browse);
                    self.browse.anchor = None;
                    self.list(ctx, 0)
                }
                Err(msg) => {
                    self.scout.pane = Pane::Filters;
                    self.status(msg)
                }
            },
            C::Clear => {
                if !self.browse.clear_empty_query() {
                    self.browse.query.clear()
                }
                self.scout.values[QUERY].clear();
                self.browse.anchor = None;
                self.list(ctx, 0)
            }
            C::Reset => {
                self.browse.active_saved_list = None;
                self.browse.filters = BrowseFilters::default();
                self.scout.sync(&self.browse);
                self.browse.anchor = None;
                self.list(ctx, 0)
            }
            C::Free => self.scout.draft.free_agents = !self.scout.draft.free_agents,
            C::Position => {
                let current = &self.scout.draft.position;
                self.scout.draft.position = match current {
                    None => Some(POSITIONS[0].into()),
                    Some(key) => POSITIONS
                        .iter()
                        .position(|v| *v == key)
                        .and_then(|i| POSITIONS.get(i + 1))
                        .map(|v| (*v).to_owned()),
                }
            }
            C::Order(s) => {
                self.browse.sort = s;
                self.browse.anchor = None;
                self.list(ctx, 0)
            }
            C::SortNext => {
                self.browse.anchor = None;
                self.act(ctx, Action::Sort)
            }
            C::Page(next) => self.act(ctx, Action::Page(next)),
            C::Column(i) => self.act(ctx, Action::ToggleColumn(i)),
            C::Defaults => self.act(ctx, Action::ResetColumns),
            C::Tag(id, clear) => self.scout_tag(ctx, id, clear),
            C::Cycle => self.act(ctx, Action::CycleSavedList),
            C::Use => {
                self.browse.anchor = None;
                self.use_list(ctx)
            }
            C::Unlink => self.clear_list_filter(ctx),
            C::Save | C::Delete if self.kind == Athlete && self.scout.pane == Pane::Lists => {
                if cmd == C::Save && self.browse.selection.is_empty() {
                    self.status("list_invalid")
                } else if let Some(c) = self.consent_for(cmd == C::Delete) {
                    self.scout.consent = Some(c)
                } else if cmd == C::Save {
                    self.save_named_list(ctx, self.scout.values[LIST].clone())
                }
            }
            _ => {}
        }
    }
}

pub(super) fn native_fields(root: &mut String) {
    for i in 0..FIELDS {
        let _ = write!(
            root,
            r#"#sc{i}:text_edit {{ @"asset/base/style/main#text_edit"; visible:false; width:110px;height:48px;font:"{EDITOR_FONT}";size:21;align_y:Center; }}"#
        );
    }
}
pub(super) fn field_path(i: usize) -> String {
    format!("{ROOT}.hits.sc{i}")
}
impl Ui {
    pub(super) fn scout_field(&mut self, i: usize, x: i32, y: i32, w: i32, h: i32, value: &str) {
        self.block(x - 2, y - 2, w + 4, h + 4, "#536d8aff", 8);
        self.fields.push((i, [x, y, w, h], value.to_owned()));
    }
    pub(super) fn mount_fields(&self, ctx: &mut StableClient<'_>) -> bool {
        for i in 0..FIELDS {
            let path = field_path(i);
            let Some((_, rect, value)) = self.fields.iter().find(|(n, ..)| *n == i) else {
                ctx.ui_set_visible(&path, false);
                continue;
            };
            let [x, y, w, h] = *rect;
            let [x, y, w, h, size, pad] = [x, y, w, h, 22, 10].map(|n| self.px(n));
            if !ctx.ui_set_properties(&path,&format!("x:{x}px;y:{y}px;width:{w}px;height:{h}px;size:{size};padding:{{left:{pad}px;right:6px;}}")) || !ctx.ui_set_visible(&path,true){return false}
            if ctx.ui_text_edit_text(&path).as_ref() != Some(value)
                && !ctx.ui_set_text_edit_text(&path, value)
            {
                return false;
            }
        }
        true
    }
}
impl State {
    pub(in crate::client) fn read_scout_fields(&mut self, ctx: &StableClient<'_>) {
        for &i in &self.scout.shown {
            if let Some(text) = ctx.ui_text_edit_text(&field_path(i)) {
                self.scout.values[i] = text
            }
        }
    }
    fn has_search_notice(&self) -> bool {
        self.open && !self.nav.suspended && self.scouting() && self.pending.is_none()
            && self.scout.consent.is_none() && self.browse.loaded
    }

    // Sampling native values catches paste and deletions as well as typing.
    // Do not poll controls that edit saved lists or a card's tag. Recompute
    // the semantic comparison only when a search field actually changed.
    fn update_notice(
        &mut self,
        dt: u64,
        background: impl FnOnce() -> bool,
        mut read: impl FnMut(usize) -> Option<String>,
    ) -> Option<Prompt> {
        if !self.has_search_notice() || !self.scout.notice.due(dt) {
            return None;
        }
        let mut changed = false;
        for &i in &self.scout.shown {
            if i >= LIST { continue; }
            if let Some(value) = read(i) {
                if self.scout.values[i] != value {
                    self.scout.values[i] = value;
                    changed = true;
                }
            }
        }
        let previous = self.scout.notice.visible?;
        let draft = if changed || previous == Prompt::Refocus {
            self.changed_search()
        } else {
            previous == Prompt::Draft
        };
        let next = Prompt::choose(draft, background);
        (previous != next).then_some(next)
    }

    pub(in crate::client) fn tick_scout(&mut self, ctx: &mut StableClient<'_>, dt: u64) {
        if let Some(next) = self.update_notice(dt, focus::background, |i| {
            ctx.ui_text_edit_text(&field_path(i))
        }) {
            self.display_notice(ctx, next);
        }
    }

    fn display_notice(&mut self, ctx: &mut StableClient<'_>, next: Prompt) {
        let visible = next.display(self.scout.notice.visible, |path, show| {
            ctx.ui_set_visible(path, show)
        });
        // An absent visual tree is rebound by the next normal draw. No
        // failure to draw a hint can manufacture a click or issue a request.
        self.scout.notice.bind(visible);
    }

    fn search_form(&self) -> Option<SearchForm> {
        let pending = self.pending.as_ref()?;
        if pending.kind != PendingKind::List
            || !self.open
            || !self.scouting()
            || self.scout.consent.is_some()
            || self.nav.suspended
        {
            return None;
        }
        Some(SearchForm {
            serial: pending.serial,
            area: self.area,
            kind: self.kind,
            pane: self.scout.pane,
        })
    }

    fn owns_search_fields(&self) -> bool {
        self.scout.loading_form.is_some() && self.scout.loading_form == self.search_form()
    }

    // Read before the matching response, timeout or resize changes the tree.
    // Never turn the new text into a submitted request on the user's behalf.
    pub(in crate::client) fn capture_search(&mut self, ctx: &StableClient<'_>) {
        if self.owns_search_fields() && ctx.ui_visible(ROOT) == Some(true) {
            self.read_scout_fields(ctx);
        }
    }

    pub(in crate::client) fn draw_scout(
        &mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.roster.scale = self.roster.fitted(w, h);
        let mut u = Ui::new(self.roster.scale);
        self.scout.loading_form = self.search_form();
        self.scout_panel(&mut u, self.workspace.is_some() && ctx.save_can_write());
        self.scout.shown = u.fields.iter().map(|(i, ..)| *i).collect();
        self.roster.slots = u.buttons.iter().map(|(_, a)| *a).collect();
        let mounted = u.mount(ctx, actions, None, false);
        let notice = (mounted && self.has_search_notice())
            .then(|| Prompt::choose(self.changed_search(), || false));
        self.scout.notice.bind(notice);
        mounted
    }
}

impl State {
    pub(super) fn directory_for_market(&mut self, ctx: &mut StableClient<'_>) {
        self.park_directory();
        self.start_market(ctx, false);
    }
    pub(super) fn team_directory(&mut self, ctx: &mut StableClient<'_>, team: usize) {
        self.home_and_visit(Area::Players, Athlete);
        self.browse.filters = BrowseFilters {
            team: Some(team),
            ..Default::default()
        };
        self.browse.query.clear();
        self.browse.anchor = None;
        self.browse.active_saved_list = None;
        self.browse.clear_detail();
        self.scout.sync(&self.browse);
        self.browse_page(ctx, 0, true)
    }
}
