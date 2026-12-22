use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mod_api_stable::{ClientSceneKindV1, StableClient, StableExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::Locale;
use crate::performance::{self, PresetField, PresetState, PresetStatus};
use crate::protocol::{
    encode_request, BrowseFilters, BrowseSort, Change, Edit, EditScope, Field, RecordDetail,
    RecordId, RecordKind, RecordSummary, Request, Response, Section, SectionBatchAction, COMMAND,
    EVENT, PREVIEW_PAGE_SIZE,
};
use crate::records::TRAIT_ACTIVATION_VALUE;

#[path = "roster_view.rs"]
mod roster_view;

const CAREER_ROOT: &str = "main";
const LAUNCHER: &str = "main.tfm2_game_editor_open";
const LAUNCHER_CAPTION: &str = "main.tfm2_game_editor_open.caption";
const FIELD_ROWS: usize = 9;
const REQUEST_TIMEOUT_US: u64 = 10_000_000;
const LOCALE_ASSET: &str = "#asset/game_editor/text/locale?active";
const EDITOR_FONT: &str = "asset/game_editor/font/all_regular";
const WORKSPACE_SAVE_KEY: &str = "editor_workspace_v1";
const WORKSPACE_MAX_BYTES: usize = 128 * 1024;
const MAX_SAVED_LISTS: usize = 32;
const COMPARISON_COLUMNS: [(&str, usize, Option<BrowseSort>); 7] = [
    ("teams", 86, None),
    ("positions", 56, None),
    ("comparison_age", 32, None),
    ("comparison_rating", 52, Some(BrowseSort::Rating)),
    ("sort_potential", 67, Some(BrowseSort::Potential)),
    ("comparison_wage", 86, Some(BrowseSort::Salary)),
    ("comparison_end", 87, Some(BrowseSort::ContractEnd)),
];
const ATHLETE_SECTIONS: &[Section] = &[
    Section::Stats,
    Section::Traits,
    Section::Hidden,
    Section::Positions,
    Section::Languages,
    Section::Mastery,
    Section::Contracts,
];
const TEAM_SECTIONS: &[Section] = &[Section::Team, Section::Averages];
const STAFF_SECTIONS: &[Section] = &[Section::Staff, Section::Contracts];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Roster(roster_view::Input),
    Sort,
    SelectPage,
    Scope,
    MaxAll,
    SetAll,
    AdjustAll,
    ToggleColumn(usize),
    ResetColumns,
    ResetScope,
    Offer(crate::protocol::OfferAction),
    PerformancePreview,
    PerformanceApply,
    Page(bool),
    Section(usize),
    FieldPage(bool),
    Field(usize),
    Stage,
    TraitToggle,
    TraitClear,
    CommunicationToggle,
    CommunicationMax,
    MasterySubset,
    MasteryCheck(usize),
    MasteryClearChecks,
    CycleSavedList,
    NextFieldChoice,
    Preview,
    BulkPreview,
    Release,
    Transfer,
    ReviewPage(bool),
    ReviewAck,
    Cancel,
    Apply,
    Undo,
    Locale,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Area {
    Search,
    #[default]
    Players,
    Staff,
    Teams,
    Transfers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ScopeChoice {
    #[default]
    Current,
    Selected,
    Roster,
}

impl ScopeChoice {
    fn label(self) -> &'static str {
        match self {
            Self::Current => "scope_this",
            Self::Selected => "scope_selected",
            Self::Roster => "scope_roster",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MasterySubset {
    #[default]
    All,
    Active,
    Inactive,
    Checked,
}

impl MasterySubset {
    fn label(self) -> &'static str {
        match self {
            Self::All => "mastery_all",
            Self::Active => "mastery_active",
            Self::Inactive => "mastery_inactive",
            Self::Checked => "mastery_checked",
        }
    }
}

#[derive(Default)]
struct Browser {
    // Absolute row cursor survives switches between 12-row scouting and a
    // variable-height results page. Never use it as an edit target.
    anchor: Option<usize>,
    query: String,
    page: usize,
    pages: usize,
    total: usize,
    records: Vec<RecordSummary>,
    selection: BTreeSet<RecordId>,
    hidden_selected: usize,
    detail: Option<RecordDetail>,
    section_index: usize,
    field_page: usize,
    active_field: Option<String>,
    mastery_subset: MasterySubset,
    checked_mastery: BTreeSet<String>,
    filters: BrowseFilters,
    sort: BrowseSort,
    loaded: bool,
    comparison: bool,
    active_saved_list: Option<String>,
}

impl Browser {
    // Checked IDs and staged edits can span pages. The editable detail belongs
    // to a visible row, so a new result page must not leave a hidden target.
    fn reconcile_detail(&mut self) -> bool {
        let Some(detail) = &self.detail else {
            return false;
        };
        let current = &detail.summary;
        if self
            .records
            .iter()
            .any(|row| row.kind == current.kind && row.id == current.id)
        {
            return false;
        }
        self.clear_detail();
        true
    }

    fn no_matches(&self) -> bool {
        self.loaded && self.total == 0 && self.records.is_empty()
    }

    fn clear_empty_query(&mut self) -> bool {
        if !self.no_matches() || self.query.is_empty() {
            return false;
        }
        // Keep the roster, saved list, tags and edit scope intact.
        self.query.clear();
        true
    }

    fn clear_detail(&mut self) {
        self.detail = None;
        self.active_field = None;
        self.field_page = 0;
        self.checked_mastery.clear();
        if self.mastery_subset == MasterySubset::Checked {
            self.mastery_subset = MasterySubset::All;
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct EditorWorkspace {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    attribute_presets: BTreeMap<String, crate::bulk::Recipe>,
    #[serde(default)]
    compact: Option<bool>,
    #[serde(default)]
    hidden_columns: BTreeSet<String>,
    #[serde(default)]
    lists: BTreeMap<String, BTreeSet<RecordId>>,
    #[serde(default)]
    tags: BTreeMap<RecordId, String>,
}

impl EditorWorkspace {
    fn load(ctx: &StableClient<'_>) -> Option<Self> {
        match ctx.save_get_bytes(WORKSPACE_SAVE_KEY) {
            Some(bytes) if bytes.len() <= WORKSPACE_MAX_BYTES => {
                serde_json::from_slice(&bytes).ok()
            }
            Some(_) => None,
            None if !ctx.save_contains_key(WORKSPACE_SAVE_KEY) => Some(Self::default()),
            None => None,
        }
    }

    fn tagged_ids(&self, query: &str) -> BTreeSet<RecordId> {
        let query = query.trim().to_lowercase();
        self.tags
            .iter()
            .filter_map(|(&id, tag)| tag.to_lowercase().contains(&query).then_some(id))
            .collect()
    }
}

#[derive(Clone, PartialEq)]
struct Draft {
    // Presentation only. Server requests and Undo still use typed IDs and field keys.
    name_at_stage: String,
    edit: Edit,
    section: Section,
    team: Option<RecordId>,
}

impl Draft {
    fn in_scope(&self, kind: RecordKind, section: Section, scope: &EditScope) -> bool {
        self.edit.kind == kind
            && self.section == section
            && match scope {
                EditScope::Ids(ids) => ids.contains(&self.edit.id),
                EditScope::Roster(team) => self.team == Some(*team),
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditOutcome {
    Applied(usize),
    Undone(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingKind {
    OfficeRead(crate::protocol::Subject),
    OfficePreview,
    OfficeNext(u64, usize),
    OfficeWrite(crate::protocol::Subject, Option<u64>, usize, usize),
    Group(Option<&'static str>),
    GroupPreview,
    GroupNext(u64, usize),
    GroupWrite(Option<u64>, usize),
    StaffCard(crate::staff::Selection),
    StaffDestinations(usize),
    StaffPreview(usize),
    StaffWrite(usize, Option<u64>, usize, &'static str),
    Club(usize),
    ClubPreview(usize),
    ClubWrite(usize, Option<u64>, usize),
    Roster(Option<usize>),
    Support(usize, bool),
    Archive(usize),
    Fixtures(usize),
    RosterClubs(usize),
    RosterPreview,
    RosterMove(usize),
    RosterNext(u64, usize),
    RosterApply(usize, u64),
    RosterUndo(usize),
    SigningPolicy { update: bool },
    OfferRead(usize),
    List,
    Detail(RecordKind, RecordId, Option<EditOutcome>),
    Preview(PreviewKind),
    PreviewPage(u64, usize, PreviewKind),
    Apply,
    Undo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewKind {
    Staged,
    Bulk,
    Section,
    Wages,
    Release,
    Offer,
    Transfer,
}

struct Pending {
    serial: u64,
    kind: PendingKind,
    elapsed_us: u64,
}

struct Review {
    acknowledged: bool,
    kind: PreviewKind,
    token: u64,
    changes: Vec<Change>,
    page: usize,
    pages: usize,
    total: usize,
    affected: usize,
}

impl Review {
    fn irreversible(&self) -> bool {
        matches!(
            self.kind,
            PreviewKind::Transfer | PreviewKind::Release | PreviewKind::Offer
        )
    }
    fn needs_ack(&self) -> bool {
        self.pages > 1 || self.irreversible()
    }
    fn last(&self) -> bool {
        self.page + 1 == self.pages
    }
    fn apply_request(&self) -> Option<Request> {
        if !self.last() {
            return None;
        }
        if self.needs_ack() {
            return self
                .acknowledged
                .then_some(Request::ConfirmReview { token: self.token });
        }
        Some(Request::Apply { token: self.token })
    }

    fn valid(&self, previous: Option<&Review>) -> bool {
        self.token != 0
            && self.pages == self.total.div_ceil(PREVIEW_PAGE_SIZE).max(1)
            && self.page < self.pages
            && self.changes.len()
                == (self.total - self.page * PREVIEW_PAGE_SIZE).min(PREVIEW_PAGE_SIZE)
            && previous.map_or(self.page == 0, |old| {
                old.token == self.token
                    && old.page.abs_diff(self.page) == 1
                    && old.total == self.total
                    && old.affected == self.affected
                    && old.kind == self.kind
            })
    }
}

#[derive(Debug)]
enum Receipt {
    Applied(usize, Box<crate::protocol::WriteReport>),
    Warning(&'static str),
}

impl PendingKind {
    fn writing(self) -> bool {
        matches!(
            self,
            Self::OfficeWrite(..)
                | Self::Support(_, true)
                | Self::Apply
                | Self::Undo
                | Self::SigningPolicy { update: true }
                | Self::GroupWrite(..)
                | Self::StaffWrite(..)
                | Self::ClubWrite(..)
                | Self::RosterMove(_)
                | Self::RosterApply(..)
                | Self::RosterUndo(_)
        )
    }
}

struct State {
    plan: roster_view::studio::plan::Plan,
    studio: roster_view::studio::Studio,
    office: Option<roster_view::office::Desk>,
    office_undo: Option<(crate::protocol::Subject, u64, usize, usize)>,
    market: Option<roster_view::market::Desk>,
    wage_undo: Option<(u64, usize)>,
    scout: roster_view::scout::Scout,
    nav: roster_view::navigation::Navigation,
    receipt: Option<Receipt>,
    roster: roster_view::View,
    compact: bool,
    page_size: usize,
    hidden_columns: BTreeSet<String>,
    in_career: bool,
    open: bool,
    dirty: bool,
    launcher_mounted: Option<bool>,
    launcher_visible: bool,
    locale: Locale,
    locale_override: Option<Locale>,
    kind: RecordKind,
    area: Area,
    browse: Browser,
    browser_cache: BTreeMap<(Area, RecordKind), Browser>,
    workspace: Option<EditorWorkspace>,
    workspace_generation: Option<u64>,
    selected_list: Option<String>,
    transfer_source: Option<RecordSummary>,
    transfer_destination: Option<RecordSummary>,
    batch_scope: ScopeChoice,
    signing_policy: Option<crate::signing_policy::SigningPolicy>,
    performance: Option<PresetStatus>,
    performance_review: bool,
    active_champions: BTreeSet<String>,
    staged: Vec<Draft>,
    reviewed_drafts: BTreeSet<(RecordKind, RecordId, String)>,
    review: Option<Review>,
    pending: Option<Pending>,
    status_key: &'static str,
    status_message: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            plan: Default::default(),
            studio: Default::default(),
            office: None,
            office_undo: None,
            market: None,
            wage_undo: None,
            scout: Default::default(),
            nav: Default::default(),
            roster: Default::default(),
            compact: false,
            page_size: 12,
            hidden_columns: BTreeSet::new(),
            in_career: false,
            open: false,
            dirty: true,
            launcher_mounted: None,
            launcher_visible: false,
            locale: Locale::default(),
            locale_override: None,
            kind: RecordKind::Athlete,
            area: Area::default(),
            browse: Browser::default(),
            browser_cache: BTreeMap::new(),
            workspace: None,
            workspace_generation: None,
            selected_list: None,
            transfer_source: None,
            transfer_destination: None,
            batch_scope: ScopeChoice::Current,
            signing_policy: None,
            performance: None,
            performance_review: false,
            active_champions: BTreeSet::new(),
            staged: Vec::new(),
            reviewed_drafts: BTreeSet::new(),
            review: None,
            receipt: None,
            pending: None,
            status_key: "ready",
            status_message: String::new(),
        }
    }
}

#[derive(Default)]
pub struct EditorClient {
    state: Mutex<State>,
    actions: Arc<Mutex<Vec<Action>>>,
    launcher_clicked: Arc<AtomicBool>,
    new_game_rules: crate::career_rules::NewGameRules,
    draft_favorites: crate::draft_favorites::DraftFavorites,
}

impl StableExtension for EditorClient {
    fn post_update(&self, ctx: &mut StableClient<'_>, dt_micros: u64) {
        self.new_game_rules.update(ctx);
        self.draft_favorites.update(ctx, dt_micros);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if !ctx.is_in_game() {
            if state.in_career {
                if let Ok(mut actions) = self.actions.lock() {
                    actions.clear();
                }
                state.close(ctx);
                let locale_override = state.locale_override;
                *state = State {
                    locale_override,
                    compact: state.compact,
                    ..State::default()
                };
                self.launcher_clicked.store(false, Ordering::Relaxed);
            }
            return;
        }
        state.in_career = true;
        let namespace = ctx.save_namespace_ready();
        if let mod_api_stable::SaveNamespaceStatus::Ready { generation, .. } = namespace {
            if state.workspace_generation != Some(generation) {
                if state.workspace_generation.is_some() || state.open {
                    self.launcher_clicked.store(false, Ordering::Relaxed);
                    state.close(ctx);
                    *state = State {
                        in_career: true,
                        compact: state.compact,
                        locale_override: state.locale_override,
                        ..State::default()
                    };
                    if let Ok(mut actions) = self.actions.lock() {
                        actions.clear();
                    }
                }
                state.workspace = EditorWorkspace::load(ctx);
                state.hidden_columns = state
                    .workspace
                    .as_ref()
                    .map_or_else(BTreeSet::new, |workspace| workspace.hidden_columns.clone());
                if !state.open {
                    if let Some(compact) = state
                        .workspace
                        .as_ref()
                        .and_then(|workspace| workspace.compact)
                    {
                        state.compact = compact;
                    }
                }
                state.workspace_generation = Some(generation);
                state.dirty = true;
            }
        }

        let on_career_screen = ctx.client_scene_kind() == Some(ClientSceneKindV1::Main)
            && !matches!(namespace, mod_api_stable::SaveNamespaceStatus::Pending);
        if !on_career_screen && state.open && !state.nav.suspended {
            if state.locked() {
                // Keep the draft, but revoke any outstanding approval. Only
                // a deliberate launcher click can resume this exact career.
                state.nav.suspended = true;
                state.roster.conceal(ctx);
                state.dirty = true;
            } else {
                state.close(ctx);
            }
        }

        // A reply can open a different draft. Its native text field still contains
        // the previous screen until draw() below. Never import that old input.
        let awaiting_reply = state.pending.is_some();
        if let Some(pending) = state.pending.as_mut() {
            pending.elapsed_us = pending.elapsed_us.saturating_add(dt_micros);
            for event in ctx.take_events() {
                if event.event == EVENT {
                    if let Ok(reply) =
                        serde_json::from_slice::<crate::protocol::Reply>(&event.payload)
                    {
                        if state.accepts(reply.serial) {
                            state.capture_search(ctx);
                            if let Response::Applied { count } = &reply.response {
                                if state.pending.as_ref().is_some_and(|p| p.kind.writing())
                                    && *count > 0
                                {
                                    // Replace route ownership only on a confirmed change.
                                    // Sending a stale or rejected write cannot consume it.
                                    state.wage_undo = None;
                                    state.office_undo = None;
                                    state.receipt =
                                        reply.report.map(|r| Receipt::Applied(*count, r));
                                }
                            }
                            state.receive(ctx, reply.response);
                        }
                    }
                }
            }
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.elapsed_us >= REQUEST_TIMEOUT_US)
            {
                state.capture_search(ctx);
                state.request_failed("request_timeout");
            }
        }

        if !on_career_screen {
            if state.launcher_visible {
                ctx.ui_set_visible(LAUNCHER, false);
                state.launcher_visible = false;
            }
            self.launcher_clicked.store(false, Ordering::Relaxed);
            return;
        }
        self.mount_launcher(ctx, &mut state);
        let clicked = self.launcher_clicked.swap(false, Ordering::Relaxed);
        if !awaiting_reply && !state.nav.suspended && state.receipt.is_none() && !state.dirty {
            state.read_office(ctx);
        }
        if clicked {
            if state.nav.suspended {
                state.nav.suspended = false;
                if let Some(r) = state.review.as_mut() {
                    r.acknowledged = false;
                }
                if state.pending.is_none() && state.receipt.is_none() {
                    state.revoke_market();
                    state.revoke_office();
                    state.roster.cancel_authority();
                }
                if let Ok(mut q) = self.actions.lock() {
                    q.clear();
                }
                state.dirty = true;
            } else if state.open {
                if !awaiting_reply && !state.locked() {
                    state.close(ctx);
                }
            } else {
                self.open(ctx, &mut state);
            }
        }
        if !state.open || state.nav.suspended {
            return;
        }
        state.roster.cover_hints(ctx, on_career_screen);
        state.roster.compact = state.compact;
        if state.roster.resized(ctx) {
            if state.in_studio() && !state.dirty && state.pending.is_none() {
                state.read_studio(ctx);
            }
            if state.market.is_some() && state.pending.is_none() && !state.dirty {
                state.market_read(ctx);
            }
            if state.scouting() && !state.dirty {
                if state.pending.is_some() {
                    state.capture_search(ctx);
                } else {
                    state.read_scout_fields(ctx);
                }
            }
            state.dirty = true;
        }
        if !state.gate()
            && !clicked
            && state.receipt.is_none()
            && !awaiting_reply
            && state.pending.is_none()
            && state.roster.read_entry(ctx)
        {
            state.dirty = true;
        }
        let actions = self
            .actions
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue));
        let pointer_action = actions.as_ref().is_ok_and(|items| !items.is_empty());
        if let Ok(actions) = actions {
            for action in actions {
                if !state.open {
                    break;
                }
                // Slots and native text fields refer to the frame before this reply.
                if awaiting_reply || clicked || state.pending.is_some() {
                    continue;
                }
                if !matches!(action, Action::Roster(roster_view::Input::Slot(_))) {
                    continue;
                }
                if state.receipt.is_some() {
                    if !awaiting_reply
                        && state.pending.is_none()
                        && matches!(action, Action::Roster(input) if state.roster.resolve(input) == Some(roster_view::Input::DismissReceipt))
                    {
                        state.receipt = None;
                        if !state.roster.active() {
                            state.roster.hide(ctx);
                        }
                        state.dirty = true;
                        break; // no click through to the underlying editor
                    }
                    continue;
                }
                state.act(ctx, action);
                break;
            }
        }
        if !state.open {
            return;
        }
        if state.receipt.is_some() && state.pending.is_none() {
            if state.dirty || state.roster.resized(ctx) {
                // Never leave an old draft actionable after an uncertain operation or reload failure.
                if state.status_key == "error" {
                    state.roster.hide(ctx);
                    state.nav.alert = false;
                }
                let State {
                    roster,
                    receipt,
                    locale,
                    ..
                } = &mut *state;
                let shown =
                    roster.draw_receipt(ctx, *locale, receipt.as_ref().unwrap(), &self.actions);
                if shown {
                    state.dirty = false;
                } else {
                    state.receipt = None;
                    state.roster.hide(ctx);
                    state.status("write_unknown");
                }
            }
            if state.receipt.is_some() {
                return;
            }
        }
        if state.gate() && state.receipt.is_none() {
            if !state.dirty {
                return;
            }
            state.dirty = false;
            if state.draw_gate(ctx, &self.actions) {
                return;
            }
            // If native mounting fails, keep unsaved state available to resume.
            if state.locked() {
                state.nav.suspended = true;
                state.roster.conceal(ctx);
            } else {
                state.cancel_read();
                state.roster.hide(ctx);
                state.studio = Default::default();
                state.status("editor_unavailable");
            }
            return;
        }
        if !clicked
            && !awaiting_reply
            && state.receipt.is_none()
            && state.roster.active()
            && state.pending.is_none()
        {
            if state.roster.resized(ctx) {
                state.dirty = true;
            }
            // A pointer or reply wins the frame. Do not activate a second
            // control from a tree that is about to be replaced.
            if !pointer_action && !state.dirty && !state.roster.editing() {
                if let Some(key) = state.roster.shortcut(ctx) {
                    state.act(ctx, Action::Roster(key));
                }
            }
        }
        if state.office.is_some() {
            if state.dirty {
                state.dirty = false;
                if !state.draw_office(ctx, &self.actions) {
                    state.roster.conceal(ctx);
                    state.nav.suspended = true;
                    state.status("editor_unavailable");
                }
            }
            return;
        }
        if state.market.is_some() {
            if state.dirty {
                state.dirty = false;
                if !state.draw_market(ctx, &self.actions) {
                    state.revoke_market();
                    state.market = None;
                    state.roster.conceal(ctx);
                    state.studio = Default::default();
                    state.status("editor_unavailable");
                }
            }
            return;
        }
        if state.scouting() {
            if state.dirty {
                state.dirty = false;
                if !state.draw_scout(ctx, &self.actions) {
                    state.roster.conceal(ctx);
                    state.finish_scout(ctx, false);
                    state.studio = Default::default();
                    state.status("editor_unavailable");
                }
            } else if !awaiting_reply && !clicked && !pointer_action {
                state.tick_scout(ctx, dt_micros);
            }
            return;
        }
        if state.open && state.dirty {
            if state.roster.active()
                && state.pending.is_none()
                && state.status_key != "ready"
                && !state.roster.editing()
            {
                state.roster.hide(ctx);
            }
            if state.roster.active() {
                state.dirty = false;
                if state.pending.is_some() {
                    return;
                }
                let locale = state.locale;
                state.roster.queued = state.staged.len();
                if state.roster.draw(ctx, locale, &self.actions) {
                    return;
                }
                if state.roster.editing() {
                    state.nav.alert = true;
                    state.dirty = true;
                    state.status_message = state.locale.text("editor_unavailable").into();
                    return;
                }
                state.roster.hide(ctx);
                state.status("editor_unavailable");
            }
            state.dirty = false;
            if !state.draw_studio(ctx, &self.actions) {
                state.roster.conceal(ctx);
                state.nav.suspended = true;
                state.status("editor_unavailable");
            }
        }
    }
}

impl EditorClient {
    fn mount_launcher(&self, ctx: &mut StableClient<'_>, state: &mut State) {
        if ctx.ui_exists(LAUNCHER) {
            if !state.launcher_visible {
                state.launcher_visible = ctx.ui_set_visible(LAUNCHER, true);
            }
            return;
        }
        if state.launcher_mounted == Some(false) || !ctx.ui_exists(CAREER_ROOT) {
            return;
        }

        let mut source = String::from(
            r#"tfm2_game_editor_open:color_icon_button {
                @"asset/base/style/main#tertiary_button";
                x: 1190px;
                y: 19px;
                width: 220px;
                height: 42px;"#,
        );
        label(
            &mut source,
            "caption",
            (4, 0, 212, 42),
            17,
            "#edf1f6ff",
            true,
        );
        source.push('}');

        let spawned = ctx.ui_spawn_source(CAREER_ROOT, &source);
        let clicked = Arc::clone(&self.launcher_clicked);
        let registered = spawned
            && ctx.ui_register_click(LAUNCHER, "", move |_| {
                clicked.store(true, Ordering::Relaxed);
            });
        if registered {
            let locale = state.locale_override.unwrap_or_else(|| game_locale(ctx));
            ctx.ui_set_text(LAUNCHER_CAPTION, locale.text("title"));
            state.launcher_visible = true;
        } else if spawned {
            ctx.ui_remove_node(LAUNCHER);
        }
        if state.launcher_mounted != Some(registered) {
            eprintln!(
                "[Game Editor] Career button spawned={spawned}, click handler registered={registered}."
            );
            state.launcher_mounted = Some(registered);
        }
    }

    fn open(&self, ctx: &mut StableClient<'_>, state: &mut State) {
        if let Ok(mut actions) = self.actions.lock() {
            actions.clear();
        }
        state.open = true;
        state.dirty = true;
        state.locale = state.locale_override.unwrap_or_else(|| game_locale(ctx));
        state.dashboard(ctx, None);
    }
}

impl State {
    fn close(&mut self, ctx: &mut StableClient<'_>) {
        self.office = None;
        self.market = None;
        self.finish_scout(ctx, false);
        self.studio = Default::default();
        self.transfer_source = None;
        self.transfer_destination = None;
        self.remember();
        self.cancel_read();
        self.roster.hide(ctx);
        self.open = false;
        if let Some(review) = self.review.as_mut() {
            review.acknowledged = false;
        }
    }

    fn status(&mut self, key: &'static str) {
        self.status_key = key;
        self.status_message.clear();
        self.dirty = true;
    }

    fn request(&mut self, ctx: &mut StableClient<'_>, kind: PendingKind, request: Request) {
        let (serial, payload) = match encode_request(&request) {
            Ok(pair) => pair,
            Err(reason) => {
                self.reviewed_drafts.clear();
                self.reject(Some(kind), reason);
                return;
            }
        };
        {
            // Ignore delayed responses from commands whose wait expired.
            ctx.take_events();
            if ctx.send_command(COMMAND, &payload) {
                self.pending = Some(Pending {
                    serial,
                    kind,
                    elapsed_us: 0,
                });
                self.status("loading");
                return;
            }
        }
        self.reject(Some(kind), "connection_error");
    }

    fn list(&mut self, ctx: &mut StableClient<'_>, page: usize) {
        self.browse_page(ctx, page, false);
    }

    fn browse_page(&mut self, ctx: &mut StableClient<'_>, page: usize, refresh: bool) {
        let (query, filters) = self.search_request();
        let size = self.result_size();
        self.prepare_results(page, size);
        self.request(
            ctx,
            PendingKind::List,
            Request::Browse {
                refresh,
                kind: self.kind,
                query,
                page,
                page_size: Some(size),
                filters,
                sort: self.browse.sort,
                selected: self.browse.selection.iter().copied().collect(),
            },
        );
    }

    fn tag_query(&self) -> Option<&str> {
        ((self.area == Area::Search || self.scouting()) && self.kind == RecordKind::Athlete)
            .then(|| self.browse.query.strip_prefix("tag:"))
            .flatten()
    }

    fn search_request(&self) -> (String, BrowseFilters) {
        let mut filters = self.browse.filters.clone();
        if let Some(tag) = self.tag_query() {
            let mut tagged = self
                .workspace
                .as_ref()
                .map_or_else(BTreeSet::new, |workspace| workspace.tagged_ids(tag));
            if let Some(ids) = &filters.ids {
                tagged.retain(|id| ids.contains(id));
            }
            filters.ids = Some(tagged);
            (String::new(), filters)
        } else {
            (self.browse.query.clone(), filters)
        }
    }

    fn comparison_visible(&self) -> bool {
        self.kind != RecordKind::Team
            && (self.scouting() || self.browse.comparison || self.browse.detail.is_none())
    }

    fn write_workspace(&mut self, ctx: &mut StableClient<'_>, workspace: EditorWorkspace) -> bool {
        let Ok(bytes) = serde_json::to_vec(&workspace) else {
            self.status("list_unavailable");
            return false;
        };
        if bytes.len() > WORKSPACE_MAX_BYTES {
            self.status("list_limit");
            return false;
        }
        if !ctx.save_can_write() || !ctx.save_set_bytes(WORKSPACE_SAVE_KEY, &bytes) {
            self.status("list_unavailable");
            return false;
        }
        self.workspace = Some(workspace);
        true
    }

    fn save_named_list(&mut self, ctx: &mut StableClient<'_>, input: String) {
        let Some(name) = workspace_label(&input).filter(|_| !self.browse.selection.is_empty())
        else {
            self.status("list_invalid");
            return;
        };
        let Some(mut workspace) = self.workspace.clone() else {
            self.status("list_unavailable");
            return;
        };
        if workspace.lists.len() >= MAX_SAVED_LISTS && !workspace.lists.contains_key(name) {
            self.status("list_limit");
            return;
        }
        workspace
            .lists
            .insert(name.to_owned(), self.browse.selection.clone());
        if self.write_workspace(ctx, workspace) {
            self.selected_list = Some(name.to_owned());
            self.status("list_saved");
            if self.browse.active_saved_list.as_deref() == Some(name) {
                self.use_list(ctx);
            }
        }
    }

    fn clamp_mastery_page(&mut self, ctx: &mut StableClient<'_>) {
        if self
            .active()
            .is_some_and(|field| !self.mastery_matches(field))
        {
            self.browse.active_field = None;
            self.fill_active(ctx);
        }
        self.browse.field_page = self
            .browse
            .field_page
            .min(self.field_count().div_ceil(FIELD_ROWS).saturating_sub(1));
        self.dirty = true;
    }

    fn next_field_choice(&mut self, ctx: &mut StableClient<'_>) {
        let Some(field) = self.active().filter(|field| field.editable) else {
            return;
        };
        let Some(choices) = crate::records::field_options(&field.key) else {
            return;
        };
        if choices.is_empty() {
            return;
        }
        let current = self
            .staged_value(field)
            .unwrap_or_else(|| field.value.clone());
        let index = choices
            .iter()
            .position(|choice| Some(*choice) == current.as_str());
        let next = index.map_or(0, |index| (index + 1) % choices.len());
        self.stage_value(ctx, Value::from(choices[next]));
    }

    fn use_list(&mut self, ctx: &mut StableClient<'_>) {
        let Some(name) = self.selected_list.as_ref() else {
            return;
        };
        if let Some(ids) = self
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.lists.get(name))
        {
            self.browse.active_saved_list = Some(name.clone());
            self.browse.filters.ids = Some(ids.clone());
            self.browse.query.clear();
            self.scout.clear_query();
            self.list(ctx, 0);
        }
    }

    fn clear_list_filter(&mut self, ctx: &mut StableClient<'_>) {
        self.browse.active_saved_list = None;
        self.browse.filters.ids = None;
        self.list(ctx, 0);
    }

    fn delete_list(&mut self, ctx: &mut StableClient<'_>) {
        let (Some(name), Some(mut workspace)) =
            (self.selected_list.clone(), self.workspace.clone())
        else {
            return;
        };
        if workspace.lists.remove(&name).is_some() && self.write_workspace(ctx, workspace) {
            self.selected_list = None;
            self.status("list_deleted");
            if self.browse.active_saved_list == Some(name) {
                self.clear_list_filter(ctx);
            }
        }
    }

    fn load_detail(&mut self, ctx: &mut StableClient<'_>, kind: RecordKind, id: RecordId) {
        self.request(
            ctx,
            PendingKind::Detail(kind, id, None),
            Request::Detail { kind, id },
        );
    }

    fn exchange_browser(&mut self, area: Area, kind: RecordKind) -> bool {
        if (self.area, self.kind) != (area, kind) {
            {
                self.browser_cache
                    .insert((self.area, self.kind), std::mem::take(&mut self.browse));
            }
            self.browse = self.browser_cache.remove(&(area, kind)).unwrap_or_default();
            self.area = area;
            self.kind = kind;

            return true;
        }
        false
    }

    fn refresh_preset(&mut self) {
        match performance::inspect() {
            Ok(status) => {
                self.performance = Some(status);
                self.status("ready");
            }
            Err(error) => {
                self.performance = None;
                self.status(error.message_key());
            }
        }
    }

    fn accepts(&self, serial: u64) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.serial == serial)
    }

    // A failed apply consumes its token. The next attempt must create a new preview.
    // Drafts remain available to correct or narrow down. Never retry an uncertain write.
    fn request_failed(&mut self, message: &str) {
        let kind = self.pending.take().map(|p| p.kind);
        self.reject(kind, message);
    }

    fn reject(&mut self, kind: Option<PendingKind>, message: &str) {
        if matches!(kind, Some(PendingKind::Archive(_))) {
            self.plan.archive_failed();
        }
        if self.office.is_some() {
            self.revoke_office();
            if kind.is_some_and(PendingKind::writing) && message == "request_timeout"
                || matches!(kind, Some(PendingKind::OfficeRead(_))) && self.receipt.is_some()
            {
                self.office = None;
            }
        }
        if self.studio.page == roster_view::studio::Page::Move && message == "stale_preview" {
            self.studio.offer = None;
        }
        if self.market.is_some() {
            self.revoke_market();
            if kind.is_some_and(PendingKind::writing) || message == "stale_preview" {
                if matches!(kind, Some(PendingKind::Undo))
                    && matches!(message, "nothing_to_undo" | "stale_preview")
                {
                    self.wage_undo = None;
                }
                self.market_failed();
            }
        }
        if matches!(kind, Some(PendingKind::List)) {
            if !self.browse.loaded {
                self.browse.clear_detail();
            }
        }
        let uncertain = kind.is_some_and(PendingKind::writing) && message == "request_timeout";
        let warning = match message {
            "rollback_failed_restore_backup" | "readback_mismatch_restore_failed" => {
                Some("rollback_failed_restore_backup")
            }
            "transfer_wage_failed" => Some("transfer_wage_failed"),
            _ if uncertain => Some("write_unknown"),
            _ if self.receipt.is_some() => Some("reload_failed"),
            _ => None,
        };
        if matches!(kind, Some(PendingKind::Support(..))) {
            self.roster.support_failed(warning);
        }
        if let Some(key) = warning {
            self.receipt = Some(Receipt::Warning(key));
            if key != "reload_failed" {
                self.wage_undo = None;
                self.office_undo = None;
            }
            self.transfer_source = None;
            self.transfer_destination = None;
            self.roster.invalidate_undo();
        }
        if matches!(
            kind,
            Some(PendingKind::Apply | PendingKind::PreviewPage(..) | PendingKind::Preview(_))
        ) {
            self.review = None;
            self.reviewed_drafts.clear();
        }

        if matches!(
            kind,
            Some(
                PendingKind::GroupWrite(..)
                    | PendingKind::StaffWrite(..)
                    | PendingKind::ClubWrite(..)
                    | PendingKind::RosterMove(_)
                    | PendingKind::RosterApply(..)
                    | PendingKind::RosterUndo(_)
            )
        ) {
            self.roster.invalidate_undo();
        }
        if kind.is_some_and(PendingKind::writing) {
            self.browse.loaded = false;
            for browser in self.browser_cache.values_mut() {
                browser.loaded = false;
            }
        }
        if let (None, Some(PendingKind::Roster(Some(id)))) = (warning, kind) {
            self.failed_profile(id);
        }
        if warning.is_none() && self.roster.editing() {
            self.roster.cancel_authority();
            self.nav.alert = true;
        }
        self.status("error");
        if let Some(op)=kind {self.plan.record(op,warning.unwrap_or(message),None,None);}
        self.status_message = self.locale.text(warning.unwrap_or(message)).to_owned();
    }

    fn receive(&mut self, ctx: &mut StableClient<'_>, response: Response) {
        let Some(inflight) = self.pending.as_ref().map(|pending| pending.kind) else {
            return;
        };
        match &response {
            Response::Applied{count} => self.plan.record(inflight,"host_report",Some(*count),ctx.game_time().map(|(y,m,d,..)|(y,m,d))),
            Response::Support(_) | Response::SigningPolicy(_) => self.plan.record(inflight,"host_report",None,ctx.game_time().map(|(y,m,d,..)|(y,m,d))),
            _=>()
        }
        match response {
            Response::Browse {
                kind,
                query,
                page,
                pages,
                total,
                records,
                hidden_selected,
            } if inflight == PendingKind::List
                && kind == self.kind
                && query
                    == if self.tag_query().is_some() {
                        ""
                    } else {
                        self.browse.query.as_str()
                    } =>
            {
                if self.scouting()
                    && !self.valid_results(page, pages, total, &records, hidden_selected)
                {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending = None;
                let size = self.result_size();
                self.browse.accept_anchor(page, size, total);
                self.browse.page = page;
                self.browse.pages = pages;
                self.browse.total = total;
                self.browse.records = records;
                self.browse.hidden_selected = hidden_selected;
                self.browse.reconcile_detail();
                self.browse.loaded = true;
                self.status(if total == 0 { "no_results" } else { "ready" });
                self.reconcile_scout();
            }
            Response::Group(players) => self.group_received(ctx, inflight, players),
            Response::GroupReview {
                token,
                page,
                total,
                cells,
            } => self.group_review(inflight, token, page, total, cells),
            Response::Applied { count } if matches!(inflight, PendingKind::GroupWrite(..)) => {
                self.group_written(ctx, inflight, count)
            }
            Response::OfficeCard { ticket, detail } => self.office_card(inflight, ticket, detail),
            Response::OfficeReview(page) => self.office_review(inflight, *page),
            Response::Applied { count } if matches!(inflight, PendingKind::OfficeWrite(..)) => {
                self.office_written(ctx, inflight, count)
            }
            Response::StaffCard(data) => self.receive_staff(ctx, inflight, data),
            Response::StaffDestinations { staff, clubs } => {
                self.receive_destinations(inflight, staff, clubs)
            }
            Response::StaffReview { token, plan } => {
                self.receive_staff_review(inflight, token, plan)
            }
            Response::Applied { count } if matches!(inflight, PendingKind::StaffWrite(..)) => {
                self.staff_written(ctx, inflight, count)
            }
            Response::Club(report) => self.club_received(ctx, inflight, report),
            Response::ClubReview { team, token, edits } => {
                self.club_review(inflight, team, token, edits)
            }
            Response::Applied { count } if matches!(inflight, PendingKind::ClubWrite(..)) => {
                self.club_written(ctx, inflight, count)
            }
            Response::Support(panel) => {
                if !self.open || !matches!(inflight,PendingKind::Support(id, _) if id==panel.player)
                    || !self.roster.install_panel(panel){
                    self.request_failed("stale_preview");return;
                }
                if inflight.writing() {
                    self.browse.loaded = false;
                    for browser in self.browser_cache.values_mut() { browser.loaded = false; }
                }
                self.pending=None;
                self.status("ready");
            }
            Response::Archive(report) => {
                if !self.open || self.studio.page != roster_view::studio::Page::Lab
                    || !matches!(inflight, PendingKind::Archive(id) if id == report.league)
                    || !self.plan.accept_archive(report, |id| ctx.team_name(id))
                {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending = None;
                self.status("ready");
            }
            Response::Fixtures {player,games}=>{
                if !self.open || !matches!(inflight, PendingKind::Fixtures(p) if p==player)
                    || !self.roster.set_fixtures(player,games) {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending=None;
                self.status("ready");
            }
            Response::RosterClubs { player, clubs } => {
                if !self.open
                    || !matches!(inflight,PendingKind::RosterClubs(p) if p==player)
                    || !self.roster.accept_clubs(player, clubs)
                {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending = None;
                self.status("ready");
            }
            Response::RosterQuote {
                token,
                plan,
                changes,
                policy,
            } => {
                if !self.open
                    || !matches!(inflight, PendingKind::RosterPreview)
                    || !self.roster.accept_quote(token, plan, changes, policy)
                {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending = None;
                self.status("ready");
            }
            Response::Roster(data) => {
                if !matches!(inflight,PendingKind::Roster(id) if id.is_none() || id==Some(data.id))
                    || !self.accept_profile(data, ctx.game_date())
                {
                    self.request_failed("record_unavailable");
                    return;
                }
                self.pending = None;
                self.status("ready");
            }
            Response::RosterReview {
                token,
                page,
                total,
                edits,
            } => {
                let expected = match inflight {
                    PendingKind::RosterPreview => page == 0,
                    PendingKind::RosterNext(t, p) => (t, p) == (token, page),
                    _ => return,
                };
                if !self.open || !expected {
                    self.request_failed("stale_preview");
                    return;
                }
                match self.roster.verify_page(token, page, total, &edits) {
                    Ok(Some(req)) => {
                        self.pending = None;
                        self.request(ctx, PendingKind::RosterNext(token, page + 1), req);
                    }
                    Ok(None) => {
                        self.pending = None;
                        self.status("ready");
                    }
                    Err(()) => self.request_failed("stale_preview"),
                }
            }
            Response::Applied { .. }
                if matches!(
                    inflight,
                    PendingKind::RosterMove(_)
                        | PendingKind::RosterApply(..)
                        | PendingKind::RosterUndo(_)
                ) =>
            {
                let (id, token) = match inflight {
                    PendingKind::RosterApply(id, token) => (id, Some(token)),
                    PendingKind::RosterUndo(id) | PendingKind::RosterMove(id) => (id, None),
                    _ => unreachable!(),
                };
                self.pending = None;
                if matches!(inflight, PendingKind::RosterMove(_)) {
                    self.roster.moved();
                    self.transfer_source = None;
                    self.transfer_destination = None;
                } else {
                    self.roster.completed(id, token);
                }
                self.browse.loaded = false;
                for browser in self.browser_cache.values_mut() {
                    browser.loaded = false;
                }
                if self.open && self.roster.active() {
                    self.request(
                        ctx,
                        PendingKind::Roster(Some(id)),
                        Request::Roster {
                            player: Some(id),
                            club: None,
                            navigating: false,
                        },
                    );
                } else {
                    self.status("ready");
                }
            }
            Response::Detail(detail) => {
                let outcome = match inflight {
                    PendingKind::Detail(kind, id, result)
                        if kind == detail.summary.kind && id == detail.summary.id =>
                    {
                        result
                    }
                    _ => return,
                };
                let same_record = self
                    .browse
                    .detail
                    .as_ref()
                    .is_some_and(|current| current.summary.id == detail.summary.id);
                self.pending = None;
                if !same_record {
                    self.studio.batch.clear();
                    self.browse.field_page = 0;
                    self.browse.active_field = None;
                    self.browse.checked_mastery.clear();
                    if self.browse.mastery_subset == MasterySubset::Checked {
                        self.browse.mastery_subset = MasterySubset::All;
                    }
                } else {
                    let prior = self.browse.checked_mastery.len();
                    self.browse.checked_mastery.retain(|key| {
                        detail
                            .fields
                            .iter()
                            .any(|field| &field.key == key && field.editable)
                    });
                    if self.browse.checked_mastery.len() != prior {
                        self.browse.checked_mastery.clear();
                        self.browse.mastery_subset = MasterySubset::Checked;
                    }
                }
                if let Some(record) = self.browse.records.iter_mut().find(|record| {
                    record.kind == detail.summary.kind && record.id == detail.summary.id
                }) {
                    *record = detail.summary.clone();
                }
                self.browse.detail = Some(detail);
                self.active_champions = ctx.champion_names().into_iter().collect();
                if let Some(key) = self.studio.reopen.take() {
                    let pos = self.section_fields().position(|f| f.key == key);
                    if let Some(n) = pos {
                        self.browse.field_page = n / FIELD_ROWS;
                        self.browse.active_field = Some(key)
                    }
                }
                self.browse.field_page = self
                    .browse
                    .field_page
                    .min(self.field_count().div_ceil(FIELD_ROWS).saturating_sub(1));
                self.fill_active(ctx);

                if let Some(result) = outcome {
                    self.edit_status(result);
                } else {
                    self.status("ready");
                }
            }
            Response::Preview {
                token,
                changes,
                page,
                pages,
                total,
                affected,
            } => {
                let kind = match inflight {
                    PendingKind::Preview(kind) if page == 0 => kind,
                    PendingKind::PreviewPage(expected_token, expected_page, kind)
                        if token == expected_token && page == expected_page =>
                    {
                        kind
                    }
                    _ => return,
                };
                let incoming = Review {
                    acknowledged: false,
                    kind,
                    token,
                    changes,
                    page,
                    pages,
                    total,
                    affected,
                };
                if !incoming.valid(self.review.as_ref()) || !self.market_check(&incoming) {
                    self.request_failed("stale_preview");
                    return;
                }
                self.pending = None;
                if total == 0 {
                    self.revoke_market();
                    self.review = None;
                    let status = if kind == PreviewKind::Wages {
                        "no_signed_wages"
                    } else {
                        "no_change"
                    };
                    self.status(status);
                } else {
                    self.review = Some(incoming);
                    self.status("review_changes");
                }
            }
            Response::Applied { count }
                if matches!(inflight, PendingKind::Apply | PendingKind::Undo) =>
            {
                self.pending = None;
                if self.market.is_some() {
                    self.market_applied(count);
                    return;
                }
                self.roster.invalidate_undo();
                let result = if inflight == PendingKind::Undo {
                    EditOutcome::Undone(count)
                } else {
                    EditOutcome::Applied(count)
                };
                let applied_review = self.review.take();
                if let Some(review) = applied_review {
                    if review.kind == PreviewKind::Staged {
                        self.staged.retain(|draft| {
                            let edit = &draft.edit;
                            !self
                                .reviewed_drafts
                                .contains(&(edit.kind, edit.id, edit.key.clone()))
                        });
                        self.reviewed_drafts.clear();
                    }
                    if matches!(review.kind, PreviewKind::Transfer | PreviewKind::Offer) {
                        self.studio.offer = None;
                        self.transfer_source = None;
                        self.transfer_destination = None;
                        self.studio.page = roster_view::studio::Page::Home;
                    }
                }
                for browser in self.browser_cache.values_mut() {
                    browser.loaded = false;
                }
                self.browse.loaded = false;
                if self.pending.is_none() {
                    if let Some(record) = self.browse.detail.as_ref() {
                        let RecordSummary { kind, id, .. } = record.summary;
                        self.request(
                            ctx,
                            PendingKind::Detail(kind, id, Some(result)),
                            Request::Detail { kind, id },
                        );
                    }
                }
                self.edit_status(result);
            }
            Response::OfferInfo(basis) if matches!(inflight, PendingKind::OfferRead(_)) => {
                if inflight != PendingKind::OfferRead(basis.athlete)
                    || basis.owner != ctx.player_team_id()
                    || !self.offer_loaded(basis)
                {
                    return self.request_failed("stale_preview");
                }
                self.pending = None;
                self.status("ready");
            }
            Response::SigningPolicy(policy)
                if matches!(inflight, PendingKind::SigningPolicy { .. }) =>
            {
                if !self.market_loaded(
                    policy,
                    matches!(inflight, PendingKind::SigningPolicy { update: true }),
                ) {
                    return self.request_failed("stale_preview");
                }
                self.pending = None;
                self.signing_policy = policy;
                self.status(
                    if inflight == (PendingKind::SigningPolicy { update: true }) {
                        "signing_policy_saved"
                    } else {
                        "ready"
                    },
                );
            }
            Response::Error(message) => self.request_failed(&message),
            _ => {}
        }
    }

    fn edit_status(&mut self, result: EditOutcome) {
        let (key, count) = match result {
            EditOutcome::Applied(n) => ("success", n),
            EditOutcome::Undone(n) => ("undo_success", n),
        };
        self.status(key);
        self.status_message = self.locale.format_integer(count as i64);
    }

    fn sections(&self) -> &'static [Section] {
        match self.kind {
            RecordKind::Athlete => ATHLETE_SECTIONS,
            RecordKind::Team => TEAM_SECTIONS,
            RecordKind::Staff => STAFF_SECTIONS,
        }
    }

    fn section(&self) -> Section {
        self.sections()[self.browse.section_index]
    }

    fn field_count(&self) -> usize {
        self.section_fields().count()
    }

    fn section_fields(&self) -> impl Iterator<Item = &Field> {
        self.browse
            .detail
            .iter()
            .flat_map(|detail| detail.fields.iter())
            .filter(|field| {
                field.section == self.section()
                    && (field.section != Section::Mastery || self.mastery_matches(field))
            })
    }

    fn mastery_matches(&self, field: &Field) -> bool {
        let Some(champion) = field.key.strip_prefix("mastery.") else {
            return false;
        };
        match self.browse.mastery_subset {
            MasterySubset::All => true,
            MasterySubset::Active => self.active_champions.contains(champion),
            MasterySubset::Inactive => !self.active_champions.contains(champion),
            MasterySubset::Checked => self.browse.checked_mastery.contains(&field.key),
        }
    }

    fn field_at(&self, row: usize) -> Option<&Field> {
        self.section_fields().nth(
            self.browse
                .field_page
                .saturating_mul(FIELD_ROWS)
                .saturating_add(row),
        )
    }

    fn active(&self) -> Option<&Field> {
        let name = self.browse.active_field.as_ref()?;
        self.browse
            .detail
            .as_ref()?
            .fields
            .iter()
            .find(|field| &field.key == name)
    }

    fn fill_active(&mut self, _ctx: &mut StableClient<'_>) {
        let text = self.active().map_or_else(String::new, |field| {
            field_input_value(
                field,
                &self
                    .staged_value(field)
                    .unwrap_or_else(|| field.value.clone()),
            )
        });
        self.studio.value = text;
    }

    fn staged_value(&self, field: &Field) -> Option<Value> {
        let record = &self.browse.detail.as_ref()?.summary;
        let opposite = opposite_playstyle(&field.key);
        for Draft { edit, .. } in &self.staged {
            if edit.kind != record.kind || edit.id != record.id {
                continue;
            }
            if edit.key == field.key {
                return Some(edit.after.clone());
            }
            if opposite == Some(edit.key.as_str()) {
                return edit.after.as_i64()?.checked_neg().map(Value::from);
            }
        }
        None
    }

    fn act(&mut self, ctx: &mut StableClient<'_>, action: Action) {
        if let Action::Roster(input) = action {
            if self.in_studio() {
                if let Some(roster_view::Input::Studio(c)) = self.roster.resolve(input) {
                    self.studio_action(ctx, c);
                }
                return;
            }
            if self.office.is_some() {
                if let Some(i) = self.roster.resolve(input) {
                    self.office_action(ctx, i)
                }
                return;
            }
            if self.market.is_some() {
                if let Some(i) = self.roster.resolve(input) {
                    self.market_action(ctx, i)
                }
                return;
            }
            if self.pending.is_some() || self.review.is_some() || self.performance_review {
                return;
            }
            use roster_view::Input;
            let Some(input) = self.roster.resolve(input) else {
                return;
            };
            if self.scouting() {
                self.scout_action(ctx, input);
                return;
            }
            if input == Input::Back
                && self.scout.originates_here()
                && !self.gate()
                && !self.roster.editing()
                && self.roster.active()
            {
                if self.staff_action(ctx, input) || self.club_action(ctx, input) {
                    return;
                }
            }
            if self.navigate(ctx, input) {
                return;
            }
            let browsing_tips = self.roster.showing_tips();
            if self.roster.handle_tips(input) {
                if self.dirty || !browsing_tips || !self.roster.paint_tip(ctx, self.locale) {
                    self.dirty = true;
                }
                return;
            }
            if self.group_action(ctx, input)
                || self.staff_action(ctx, input)
                || self.club_action(ctx, input)
            {
                return;
            }
            if self.roster.active() {
                match input {
                    Input::Language => self.act(ctx, Action::Locale),
                    Input::Edit
                    | Input::Terms
                    | Input::Clauses
                    | Input::Clubs
                    | Input::Release
                    | Input::Group(_)
                    | Input::Undo
                        if !self.staged.is_empty() =>
                    {
                        self.roster.queue_pending();
                        self.dirty = true;
                    }
                    Input::Market(roster_view::market::Cmd::Open(offers))
                        if self.roster.slots_contain(input) =>
                    {
                        self.start_market(ctx, offers)
                    }
                    Input::Support(cmd) if self.roster.slots_contain(input) => {
                        if !self.staged.is_empty(){self.roster.queue_pending();self.dirty=true;}
                        else {self.support_action(ctx,cmd)}
                    }
                    Input::Clauses if self.roster.slots_contain(input) => {
                        self.roster.handle(input);
                        self.dirty=true;
                        if let Some(player)=self.roster.fixture_request(){
                            self.request(ctx,PendingKind::Fixtures(player),Request::Fixtures{player});
                        }
                    }
                    Input::Clubs => {
                        if let Some(player) = self.roster.club_request() {
                            self.request(
                                ctx,
                                PendingKind::RosterClubs(player),
                                Request::RosterClubs { player },
                            );
                        }
                    }
                    Input::Confirm => {
                        if let Some((player, req)) = self.roster.confirmed_move() {
                            self.request(ctx, PendingKind::RosterMove(player), req);
                        }
                    }
                    Input::Preview => {
                        if let Some(request) = self.roster.guarded_preview() {
                            self.request(ctx, PendingKind::RosterPreview, request);
                        }
                    }
                    Input::Apply => {
                        if let Some((player, token)) = self.roster.apply_target() {
                            self.request(
                                ctx,
                                PendingKind::RosterApply(player, token),
                                Request::Apply { token },
                            );
                        }
                    }
                    Input::Undo => {
                        if let Some((player, token)) = self.roster.undo_target() {
                            self.request(
                                ctx,
                                PendingKind::RosterUndo(player),
                                Request::RosterUndo { player, token },
                            );
                        }
                    }
                    _ => {
                        if let Some(id) = self.roster.handle(input) {
                            self.request(
                                ctx,
                                PendingKind::Roster(Some(id)),
                                Request::Roster {
                                    player: Some(id),
                                    club: None,
                                    navigating: input != Input::Refresh,
                                },
                            );
                        } else {
                            self.dirty = true;
                        }
                    }
                }
            }
            return;
        }
        if self.roster.active() && !matches!(action, Action::Locale) {
            return;
        }
        if action == Action::Locale {
            let current = self
                .locale_override
                .and_then(|current| Locale::ALL.iter().position(|locale| *locale == current));
            self.locale_override = Locale::ALL
                .get(current.map_or(0, |index| index + 1))
                .copied();
            self.locale = self.locale_override.unwrap_or_else(|| game_locale(ctx));
            ctx.ui_set_text(LAUNCHER_CAPTION, self.locale.text("title"));
            self.dirty = true;
            return;
        }
        if self.pending.is_some() {
            return;
        }
        if let Some(review) = self.review.as_ref() {
            match action {
                Action::Cancel => {
                    self.reviewed_drafts.clear();
                    self.review = None;
                    self.status("ready");
                }
                Action::ReviewPage(next) => {
                    let page = adjacent(review.page, review.pages, next);
                    if page != review.page {
                        self.request(
                            ctx,
                            PendingKind::PreviewPage(review.token, page, review.kind),
                            Request::PreviewPage {
                                token: review.token,
                                page,
                            },
                        );
                    }
                }
                Action::ReviewAck if review.last() && review.needs_ack() => {
                    let checked = !review.acknowledged;
                    self.review.as_mut().unwrap().acknowledged = checked;
                    self.dirty = true;
                }
                Action::Apply => {
                    if let Some(request) = review.apply_request() {
                        self.request(ctx, PendingKind::Apply, request);
                    }
                }
                _ => {}
            }
            return;
        }

        match action {
            Action::Sort => {
                self.browse.sort = match self.browse.sort {
                    BrowseSort::Name if self.kind == RecordKind::Athlete => BrowseSort::Rating,
                    BrowseSort::Name => BrowseSort::Salary,
                    BrowseSort::Rating => BrowseSort::Potential,
                    BrowseSort::Potential => BrowseSort::Salary,
                    BrowseSort::Salary => BrowseSort::ContractEnd,
                    BrowseSort::ContractEnd => BrowseSort::Name,
                };
                self.list(ctx, 0);
            }
            Action::Page(next) => {
                let page = adjacent(self.browse.page, self.browse.pages, next);
                if page != self.browse.page {
                    self.list(ctx, page);
                }
            }
            Action::SelectPage => {
                self.browse
                    .selection
                    .extend(self.browse.records.iter().map(|record| record.id));
                self.dirty = true;
            }
            Action::Section(index) if index < self.sections().len() => {
                self.studio.batch.clear();
                self.browse.section_index = index;
                self.browse.field_page = 0;
                self.browse.active_field = None;
                if self.section() == Section::Mastery {
                    self.active_champions = ctx.champion_names().into_iter().collect();
                    if self.active_champions.is_empty() {
                        self.browse.mastery_subset = MasterySubset::All;
                    }
                }
                self.status("choose_field");
            }
            Action::FieldPage(next) => {
                self.browse.active_field = None;
                self.browse.field_page = adjacent(
                    self.browse.field_page,
                    self.field_count().div_ceil(FIELD_ROWS),
                    next,
                );
                self.dirty = true;
            }
            Action::Field(row) => {
                self.browse.active_field = self.field_at(row).map(|field| field.key.clone());
                self.fill_active(ctx);
                self.status("ready");
            }
            Action::Stage => self.stage(ctx, None),
            Action::TraitToggle => {
                if let Some(field) = self
                    .active()
                    .filter(|field| field.section == Section::Traits)
                {
                    if let Some(current) = field.value.as_i64() {
                        let proposed = self
                            .staged_value(field)
                            .and_then(|value| value.as_i64())
                            .unwrap_or(current);
                        let target = if trait_active(current) != trait_active(proposed) {
                            current
                        } else if trait_active(proposed) {
                            TRAIT_ACTIVATION_VALUE - 1
                        } else {
                            TRAIT_ACTIVATION_VALUE
                        };
                        self.stage(ctx, Some(&target.to_string()));
                    }
                }
            }
            Action::TraitClear => {
                if self
                    .active()
                    .is_some_and(|field| field.section == Section::Traits && field.editable)
                {
                    self.stage_value(ctx, Value::from(0));
                }
            }
            Action::CommunicationToggle => {
                if let Some(field) = self
                    .active()
                    .filter(|field| field.section == Section::Languages && field.editable)
                {
                    let proposed = self
                        .staged_value(field)
                        .unwrap_or_else(|| field.value.clone());
                    if proposed.is_null() {
                        let value = if field.value.is_null() {
                            Value::from(1)
                        } else {
                            field.value.clone()
                        };
                        self.stage_value(ctx, value);
                    } else {
                        self.stage_value(ctx, Value::Null);
                    }
                }
            }
            Action::CommunicationMax => {
                if let Some(maximum) = self
                    .active()
                    .filter(|field| field.section == Section::Languages && field.editable)
                    .and_then(|field| field.max)
                {
                    self.stage_value(ctx, Value::from(maximum));
                }
            }
            Action::MasterySubset if self.section() == Section::Mastery => {
                self.browse.mastery_subset = match self.browse.mastery_subset {
                    MasterySubset::All if self.active_champions.is_empty() => {
                        MasterySubset::Checked
                    }
                    MasterySubset::All => MasterySubset::Active,
                    MasterySubset::Active => MasterySubset::Inactive,
                    MasterySubset::Inactive => MasterySubset::Checked,
                    MasterySubset::Checked => MasterySubset::All,
                };
                self.browse.active_field = None;
                self.browse.field_page = 0;
                self.status("ready");
            }
            Action::MasteryCheck(row) if self.section() == Section::Mastery => {
                if let Some(key) = self
                    .field_at(row)
                    .filter(|field| field.editable)
                    .map(|field| field.key.clone())
                {
                    if !self.browse.checked_mastery.remove(&key) {
                        self.browse.checked_mastery.insert(key);
                    }
                    self.clamp_mastery_page(ctx);
                }
            }
            Action::MasteryClearChecks if self.section() == Section::Mastery => {
                self.browse.checked_mastery.clear();
                self.clamp_mastery_page(ctx);
            }
            Action::CycleSavedList
                if self.comparison_visible() && self.kind == RecordKind::Athlete =>
            {
                if let Some(workspace) = &self.workspace {
                    self.selected_list = workspace
                        .lists
                        .keys()
                        .find(|name| {
                            self.selected_list
                                .as_ref()
                                .is_none_or(|current| *name > current)
                        })
                        .or_else(|| workspace.lists.keys().next())
                        .cloned();
                    self.dirty = true;
                }
            }
            Action::NextFieldChoice => self.next_field_choice(ctx),
            Action::Scope => self.cycle_scope(),
            Action::MaxAll => self.preview_section(ctx, SectionBatchAction::Max),
            Action::SetAll | Action::AdjustAll => {
                if let Ok(value) = self.studio.batch.trim().parse::<i64>() {
                    if action == Action::AdjustAll && value == 0 {
                        self.status("invalid_value");
                        return;
                    }
                    let operation = if action == Action::AdjustAll {
                        SectionBatchAction::Adjust(value)
                    } else {
                        SectionBatchAction::Set(value)
                    };
                    self.preview_section(ctx, operation);
                } else {
                    self.status("invalid_value");
                }
            }
            Action::ToggleColumn(index) if self.comparison_visible() => {
                if let Some((key, _, _)) = COMPARISON_COLUMNS.get(index) {
                    if !self.hidden_columns.remove(*key) {
                        self.hidden_columns.insert((*key).to_owned());
                    }
                    self.save_columns(ctx);
                }
            }
            Action::ResetColumns if self.comparison_visible() => {
                self.hidden_columns.clear();
                self.save_columns(ctx);
            }
            Action::ResetScope => {
                if let Some(scope) = self.record_scope() {
                    let kind = self.kind;
                    let section = self.section();
                    self.staged
                        .retain(|draft| !draft.in_scope(kind, section, &scope));
                    self.fill_active(ctx);
                    self.status("reset_drafts");
                } else {
                    self.status("no_batch_scope");
                }
            }
            Action::Preview => {
                if self.studio.page == roster_view::studio::Page::Move {
                    self.preview_transfer(ctx);
                } else if let Some(scope) = self.record_scope() {
                    let drafts = self
                        .scoped_drafts(&scope)
                        .map(|draft| (draft.edit.clone(), draft.team))
                        .collect::<Vec<_>>();
                    if drafts.is_empty() {
                        return;
                    }
                    self.reviewed_drafts = drafts
                        .iter()
                        .map(|(edit, _)| (edit.kind, edit.id, edit.key.clone()))
                        .collect();
                    self.request(
                        ctx,
                        PendingKind::Preview(PreviewKind::Staged),
                        Request::DraftPreview { drafts },
                    );
                }
            }
            Action::BulkPreview => {
                if let Some(field) = self
                    .active()
                    .filter(|field| field.editable && field.value.is_number())
                {
                    if !self.browse.selection.is_empty() {
                        if let Some(after) = parse_value(field, &self.studio.value) {
                            self.request(
                                ctx,
                                PendingKind::Preview(PreviewKind::Bulk),
                                Request::BulkPreview {
                                    kind: self.kind,
                                    ids: self.browse.selection.iter().copied().collect(),
                                    key: field.key.clone(),
                                    after,
                                },
                            );
                        } else {
                            self.status("invalid_value");
                        }
                    }
                }
            }
            Action::Release => {
                if let Some(detail) = self
                    .browse
                    .detail
                    .as_ref()
                    .filter(|d| d.summary.team_id.is_some())
                {
                    let request = Request::ReleasePreview {
                        kind: detail.summary.kind,
                        id: detail.summary.id,
                    };
                    self.request(ctx, PendingKind::Preview(PreviewKind::Release), request);
                }
            }
            Action::Transfer => {
                if let Some(detail) = self.browse.detail.as_ref().filter(|detail| {
                    detail.summary.kind == RecordKind::Athlete
                        || (detail.summary.kind == RecordKind::Staff
                            && detail.summary.team_id.is_some())
                }) {
                    self.transfer_source = Some(detail.summary.clone());
                    self.transfer_destination = None;
                    self.studio.fee = "0".into();
                    self.studio.page = roster_view::studio::Page::Move;
                    self.refresh_transfer(ctx);
                }
            }
            Action::Offer(action) => {
                let Some(request) = self.workspace_offer(action) else {
                    return self.status("stale_preview");
                };
                self.request(ctx, PendingKind::Preview(PreviewKind::Offer), request);
            }
            Action::PerformancePreview => {
                self.refresh_preset();
                self.performance_review = self.performance.as_ref().is_some_and(|status| {
                    status.state == PresetState::On
                        || (status.state == PresetState::Off && !status.changes.is_empty())
                });
            }
            Action::PerformanceApply if self.performance_review => {
                if let Some(expected) = &self.performance {
                    let result = performance::schedule(expected);
                    self.performance_review = false;
                    match result {
                        Ok(status) => {
                            self.performance = Some(status);
                            self.status("performance_restart");
                        }
                        Err(error) => {
                            self.refresh_preset();
                            self.status(error.message_key());
                        }
                    }
                }
            }
            Action::Cancel => {
                self.performance_review = false;
                self.status("ready");
            }
            Action::Undo => self.request(ctx, PendingKind::Undo, Request::Undo),
            _ => {}
        }
    }

    fn save_columns(&mut self, ctx: &mut StableClient<'_>) {
        if let Some(mut workspace) = self.workspace.clone().filter(|_| ctx.save_can_write()) {
            workspace.hidden_columns.clone_from(&self.hidden_columns);
            self.write_workspace(ctx, workspace);
        }
        self.dirty = true;
    }

    fn record_scope(&self) -> Option<EditScope> {
        let detail = &self.browse.detail.as_ref()?.summary;
        match self.batch_scope {
            ScopeChoice::Current => Some(EditScope::Ids(vec![detail.id])),
            ScopeChoice::Selected if !self.browse.selection.is_empty() => Some(EditScope::Ids(
                self.browse.selection.iter().copied().collect(),
            )),
            ScopeChoice::Roster if self.kind != RecordKind::Team => {
                detail.team_id.map(EditScope::Roster)
            }
            _ => None,
        }
    }
    fn cycle_scope(&mut self) {
        for _ in 0..3 {
            self.batch_scope = match self.batch_scope {
                ScopeChoice::Current => ScopeChoice::Selected,
                ScopeChoice::Selected => ScopeChoice::Roster,
                _ => ScopeChoice::Current,
            };
            if self.record_scope().is_some() {
                break;
            }
        }
        self.dirty = true
    }

    fn scoped_drafts<'a>(&'a self, scope: &'a EditScope) -> impl Iterator<Item = &'a Draft> {
        let kind = self.kind;
        let section = self.section();
        self.staged
            .iter()
            .filter(move |draft| draft.in_scope(kind, section, scope))
    }

    fn preview_section(&mut self, ctx: &mut StableClient<'_>, action: SectionBatchAction) {
        if let Some(scope) = self.record_scope() {
            let section = self.section();
            let request = if section == Section::Mastery
                && (self.browse.mastery_subset != MasterySubset::All
                    || !self.browse.checked_mastery.is_empty())
            {
                let keys: Vec<_> = if self.browse.checked_mastery.is_empty() {
                    self.section_fields()
                        .filter(|field| field.editable)
                        .map(|field| field.key.clone())
                        .collect()
                } else {
                    self.browse.checked_mastery.iter().cloned().collect()
                };
                if keys.is_empty() {
                    self.status("no_batch_fields");
                    return;
                }
                Request::MasteryPreview {
                    scope,
                    keys,
                    action,
                }
            } else {
                Request::SectionPreview {
                    kind: self.kind,
                    scope,
                    section,
                    action,
                }
            };
            self.request(ctx, PendingKind::Preview(PreviewKind::Section), request);
        } else {
            self.status("no_batch_scope");
        }
    }

    fn preview_transfer(&mut self, ctx: &mut StableClient<'_>) {
        let (Some(source), Some(destination)) = (&self.transfer_source, &self.transfer_destination)
        else {
            return;
        };
        if source.kind == RecordKind::Staff {
            let Some(employer) = source.team_id else {
                return self.status("ws_staff_signed");
            };
            let request = Request::WorkspaceStaff {
                employer,
                staff: source.id,
                team: destination.id,
            };
            self.request(ctx, PendingKind::Preview(PreviewKind::Transfer), request);
            return;
        }
        let raw = &self.studio.fee;
        let fee = if raw.trim().is_empty() {
            0.0
        } else if let Ok(value) = raw.trim().parse::<f64>() {
            value
        } else {
            self.status("invalid_value");
            return;
        };
        if !fee.is_finite() || fee < 0.0 {
            self.status("invalid_value");
            return;
        }
        let Some(request) = self.workspace_transfer(fee) else {
            return self.status("stale_preview");
        };
        self.request(ctx, PendingKind::Preview(PreviewKind::Transfer), request);
    }

    fn stage(&mut self, ctx: &mut StableClient<'_>, forced_value: Option<&str>) {
        let Some(field) = self.active() else {
            self.status("choose_field");
            return;
        };
        if !field.editable {
            self.status("uneditable");
            return;
        }
        let raw = forced_value.map_or_else(|| self.studio.value.clone(), str::to_owned);
        let Some(after) = parse_value(field, &raw) else {
            self.status("invalid_value");
            return;
        };
        self.stage_value(ctx, after);
    }

    fn stage_value(&mut self, ctx: &mut StableClient<'_>, after: Value) {
        let (Some(record), Some(field)) = (self.browse.detail.as_ref(), self.active()) else {
            self.status("choose_field");
            return;
        };
        if !field.editable {
            self.status("uneditable");
            return;
        }
        let edit = Edit {
            kind: record.summary.kind,
            id: record.summary.id,
            key: field.key.clone(),
            before: field.value.clone(),
            after,
        };
        let section = field.section;
        let team = record.summary.team_id;
        let name_at_stage = record.summary.name.clone();
        let opposite = opposite_playstyle(&edit.key);
        self.staged.retain(|Draft { edit: item, .. }| {
            item.kind != edit.kind
                || item.id != edit.id
                || (item.key != edit.key && opposite != Some(item.key.as_str()))
        });
        if edit.before == edit.after {
            self.status("no_change");
        } else {
            self.staged.push(Draft {
                name_at_stage,
                edit,
                section,
                team,
            });
            self.status("staged");
        }
        self.fill_active(ctx);
    }
}

fn review_notice(label: &str) -> Option<&'static str> {
    match label {
        "accept_offer" => Some("accept_offer_notice"),
        "clear_cooldown" => Some("clear_cooldown_notice"),
        "release_contract" => Some("release_notice"),
        "transfer_scout" => Some("transfer_scout_notice"),
        "transfer_analyst" => Some("transfer_analyst_notice"),
        "transfer_training_coach" => Some("transfer_training_coach_notice"),
        _ => None,
    }
}

fn sort_key(sort: BrowseSort) -> &'static str {
    match sort {
        BrowseSort::Name => "sort_name",
        BrowseSort::Rating => "sort_rating",
        BrowseSort::Potential => "sort_potential",
        BrowseSort::Salary => "sort_salary",
        BrowseSort::ContractEnd => "sort_contract_end",
    }
}

fn section_tab_key(section: Section) -> &'static str {
    match section {
        Section::Hidden => "tab_hidden",
        Section::Mastery => "tab_mastery",
        Section::Traits => "tab_traits",
        Section::Team => "team_finances",
        _ => section.key(),
    }
}

fn scope_label(locale: Locale, choice: ScopeChoice, scope: Option<&EditScope>) -> String {
    let name = locale.text(choice.label());
    match scope {
        Some(EditScope::Ids(ids)) if choice == ScopeChoice::Selected => {
            format!("{name} · {}", ids.len())
        }
        Some(EditScope::Roster(team)) => format!("{name} · #{team}"),
        _ => name.to_owned(),
    }
}

fn region_label(locale: Locale, region: RecordId) -> String {
    locale
        .field_label(&format!("field.language.{region}"))
        .into_owned()
}

fn parse_filters(draft: &BrowseFilters, fields: [String; 6]) -> Result<BrowseFilters, ()> {
    fn optional<T: std::str::FromStr>(text: &str) -> Result<Option<T>, ()> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        text.trim().parse().map(Some).map_err(|_| ())
    }
    let filters = BrowseFilters {
        team: optional(&fields[0])?,
        region: optional(&fields[1])?,
        age_min: optional(&fields[2])?,
        age_max: optional(&fields[3])?,
        potential_min: optional(&fields[4])?,
        potential_max: optional(&fields[5])?,
        ..draft.clone()
    };
    let invalid = |min: Option<i64>, max: Option<i64>| {
        min.zip(max).is_some_and(|(min, max)| min > max)
            || min.is_some_and(|value| value < 0)
            || max.is_some_and(|value| value < 0)
    };
    if invalid(filters.age_min, filters.age_max)
        || invalid(filters.potential_min, filters.potential_max)
    {
        return Err(());
    }
    Ok(filters)
}

fn date_only(value: &str) -> &str {
    crate::economy::contract_date_only(value).unwrap_or(value)
}

fn is_contract_date(key: &str) -> bool {
    matches!(
        key.strip_prefix("field.").unwrap_or(key),
        "contract.start_date" | "contract.end_date"
    )
}

fn field_input_value(field: &Field, value: &Value) -> String {
    if is_contract_date(&field.key) {
        if let Some(raw) = value.as_str() {
            return date_only(raw).to_owned();
        }
    }
    if value.is_null() {
        String::new()
    } else {
        input_value(value)
    }
}

// If currency rounding would hide a real change, preserve the two exact
// decimal representations in both review and confirmation.
fn change_values(locale: Locale, change: &Change) -> (String, String) {
    if change.label == "release_contract" {
        return (display_field(locale, &change.label, &change.before), locale.text("no_contract").to_owned());
    }
    field_pair(locale, &change.label, &change.before, &change.after)
}

fn field_pair(locale: Locale, key: &str, before: &Value, after: &Value) -> (String, String) {
    let old = display_field(locale, key, before);
    let new = display_field(locale, key, after);
    if old == new && before != after && before.is_number() && after.is_number() {
        (before.to_string(), after.to_string())
    } else {
        (old, new)
    }
}

fn display_field(locale: Locale, key: &str, value: &Value) -> String {
    if is_contract_date(key) {
        if let Some(raw) = value.as_str() {
            return locale.format_date(date_only(raw)).into_owned();
        }
    }
    display_value(locale, value)
}

fn workspace_label(input: &str) -> Option<&str> {
    let label = input.trim();
    (!label.is_empty() && label.chars().count() <= 64 && !label.chars().any(char::is_control))
        .then_some(label)
}

fn optional_bonus(key: &str) -> bool {
    crate::economy::BonusClause::for_key(key.strip_prefix("field.").unwrap_or(key))
        .is_some_and(|clause| !clause.is_rank())
}

pub(crate) fn game_locale(ctx: &StableClient<'_>) -> Locale {
    ctx.i18n(LOCALE_ASSET)
        .map_or_else(Locale::default, |tag| Locale::from_tag(&tag))
}

fn adjacent(page: usize, pages: usize, next: bool) -> usize {
    if next {
        page.saturating_add(1).min(pages.saturating_sub(1))
    } else {
        page.saturating_sub(1)
    }
}

fn opposite_playstyle(key: &str) -> Option<&'static str> {
    match key {
        "trait.aggressive_play" => Some("trait.defensive_play"),
        "trait.defensive_play" => Some("trait.aggressive_play"),
        _ => None,
    }
}

fn trait_active(value: i64) -> bool {
    value >= TRAIT_ACTIVATION_VALUE
}

fn parse_value(field: &Field, raw: &str) -> Option<Value> {
    let raw = raw.trim();
    if optional_bonus(&field.key) && raw.is_empty() {
        return Some(Value::Null);
    }
    match &field.value {
        Value::Number(number) if number.is_f64() => {
            let value = raw.parse::<f64>().ok()?;
            if !value.is_finite()
                || field.min.is_some_and(|min| value < min as f64)
                || field.max.is_some_and(|max| value > max as f64)
            {
                return None;
            }
            serde_json::Number::from_f64(value).map(Value::Number)
        }
        Value::Number(_) => {
            let value = raw.parse::<i64>().ok()?;
            if field.min.is_some_and(|min| value < min) || field.max.is_some_and(|max| value > max)
            {
                return None;
            }
            Some(Value::from(value))
        }
        Value::String(_) => {
            (!raw.is_empty() && raw.chars().count() <= 128 && !raw.chars().any(char::is_control))
                .then(|| Value::String(raw.to_owned()))
        }
        Value::Bool(_) => raw.parse::<bool>().ok().map(Value::Bool),
        Value::Null
            if field.section == Section::Languages
                || crate::economy::BonusClause::for_key(&field.key).is_some() =>
        {
            let value = raw.parse::<i64>().ok()?;
            let (min, max) = (field.min?, field.max?);
            (min..=max).contains(&value).then(|| Value::from(value))
        }
        _ => None,
    }
}

fn input_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn display_value(locale: Locale, value: &Value) -> String {
    if let Some(integer) = value.as_i64() {
        return locale.format_integer(integer);
    }
    if let Some(number) = value.as_f64() {
        if number.abs() <= 9_007_199_254_740_991.0 {
            return locale.format_decimal(number);
        }
    }
    match value {
        Value::Bool(enabled) => locale
            .text(if *enabled { "enabled" } else { "disabled" })
            .to_owned(),
        Value::Null => "—".into(),
        _ => input_value(value),
    }
}

fn display_preset(locale: Locale, field: PresetField, value: &Value) -> String {
    if field == PresetField::ScreenMode {
        let key = match value.as_str() {
            Some("Windowed") => "perf_windowed",
            Some("Borderless") => "perf_borderless",
            Some("Fullscreen") => "perf_fullscreen",
            _ => return display_value(locale, value),
        };
        return locale.text(key).to_owned();
    }
    if field == PresetField::FrameLimit && value.as_u64() == Some(0) {
        return locale.text("perf_unlimited").to_owned();
    }
    display_value(locale, value)
}

fn detail_heading(locale: Locale, name: &str, retirement: Option<u16>, width: usize) -> String {
    let Some(year) = retirement else {
        return short(name, width);
    };
    let note = locale
        .text("retiring_year")
        .replace("{year}", &year.to_string());
    let room = width.saturating_sub(note.chars().count() + 4);
    format!("{} · {note}", short(name, room))
}

fn short(value: &str, n: usize) -> String {
    let mut characters = value.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut clipped: String = characters.by_ref().take(n).collect();
    if characters.next().is_some() {
        clipped.push('…');
    }
    clipped
}

pub(crate) fn label(
    source: &mut String,
    name: &str,
    rect: (usize, usize, usize, usize),
    size: usize,
    color: &str,
    center: bool,
) {
    type_label(source, name, rect, size, color, center, false)
}

// The game supplies the bold font set. Native text inputs keep the editor's
// regular multilingual fallback chain and their original input metrics.
fn type_label(
    source: &mut String, name: &str, rect: (usize, usize, usize, usize),
    size: usize, color: &str, center: bool, emphasis: bool,
) {
    let font = if emphasis { "asset/game_editor/font/all_bold" } else { EDITOR_FONT };
    let (x, y, w, h) = rect;
    let align = if center { "Center" } else { "Left" };
    let _ = write!(
        source,
        "#{}:label {{ x: {x}px; y: {y}px; width: {w}px; height: {h}px; text: \"\"; font: \"{font}\"; size: {size}; color: {color}; align_x: {align}; align_y: Center; line_height: {}; ignore_event: true; }}",
        name,
        size + 2
    );
}

pub(crate) fn button(
    source: &mut String,
    name: &str,
    rect: (usize, usize, usize, usize),
    primary: bool,
) {
    let (x, y, w, h) = rect;
    let _ = write!(
        source,
        "#{}:color_icon_button {{ @\"asset/base/style/main#tertiary_button\"; x: {x}px; y: {y}px; width: {w}px; height: {h}px;",
        name
    );
    if primary {
        source.push_str(
            "btn: { color: #52c6b5ff; back_color: #236055ff; } \
            hover: { btn: { color: #a7d3cfff; back_color: #306573ff; } } \
            active: { btn: { color: #a7d3cfff; back_color: #21454fff; } }",
        );
    }
    label(
        source,
        "caption",
        (8, 0, w.saturating_sub(12), h),
        if w < 115 { 15 } else { 16 },
        "#edf1f6ff",
        true,
    );
    source.push('}');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn batch_button_clears_the_context_tools_at_all_panel_sizes() {
        roster_view::studio::check_layout();
    }

    #[test]
    fn retirement_heading_preserves_year_in_each_language_and_shortens_long_names() {
        for locale in Locale::ALL {
            let normal = detail_heading(locale, "Capi", None, 31);
            assert_eq!(normal, "Capi");
            let title = detail_heading(locale, &"Á".repeat(60), Some(2027), 31);
            assert!(title.contains("2027") && title.contains('…'));
            assert!(title.chars().count() <= 31);
            assert!(!title.contains("retiring_year") && !title.contains('{'));
        }
    }

    #[test]
    fn staff_review_explains_assignments_in_every_language() {
        for label in [
            "transfer_scout",
            "transfer_analyst",
            "transfer_training_coach",
        ] {
            let notice = review_notice(label).expect("staff role guidance");
            for locale in Locale::ALL {
                for key in [label, notice, "staff_move_note"] {
                    assert_ne!(locale.text(key), key);
                    if locale != Locale::English {
                        assert_ne!(locale.text(key), Locale::English.text(key));
                    }
                }
            }
        }
        assert_eq!(review_notice("transfer"), None);
    }

    fn trait_field(key: &str, value: i64) -> Field {
        Field {
            key: key.into(),
            label: key.into(),
            section: Section::Traits,
            value: json!(value),
            min: Some(-100),
            max: Some(100),
            editable: true,
        }
    }

    #[test]
    fn editing_values_checks_numeric_bounds_and_types() {
        let trait_field = trait_field("trait.aggressive_play", 50);
        assert_eq!(parse_value(&trait_field, " -100 "), Some(json!(-100)));
        assert_eq!(parse_value(&trait_field, "49.5"), None);
        assert_eq!(parse_value(&trait_field, "101"), None);

        let wage = Field {
            value: json!(1000.0),
            min: Some(0),
            max: None,
            ..trait_field
        };
        assert_eq!(parse_value(&wage, "1300.25"), Some(json!(1300.25)));
        assert_eq!(parse_value(&wage, "NaN"), None);
        assert_eq!(parse_value(&wage, "-1"), None);
    }

    fn focused_browser() -> Browser {
        let summary = RecordSummary {
            kind: RecordKind::Athlete,
            id: 15,
            name: "Player".into(),
            subtitle: String::new(),
            team_id: None,
            region_id: None,
            age: None,
            rating: None,
            potential: None,
            salary: None,
            contract_end: None,
            positions: Vec::new(),
            free_agent: false,
        };
        Browser {
            records: vec![summary.clone()],
            detail: Some(RecordDetail {
                summary,
                fields: vec![],
                communication: None,
                retirement_year: None,
            }),
            active_field: Some("mastery.test".into()),
            checked_mastery: BTreeSet::from(["mastery.test".into()]),
            mastery_subset: MasterySubset::Checked,
            field_page: 2,
            selection: BTreeSet::from([15, 22]),
            ..Browser::default()
        }
    }

    #[test]
    fn clearing_an_empty_search_keeps_the_list_filters_sort_and_checks() {
        let mut browser = Browser {
            query: "tag:prospect".into(),
            filters: BrowseFilters {
                team: Some(4),
                ids: Some([15].into()),
                ..Default::default()
            },
            sort: BrowseSort::Potential,
            active_saved_list: Some("Watch".into()),
            selection: [15, 22].into(),
            ..Browser::default()
        };
        assert!(!browser.clear_empty_query());
        browser.loaded = true;
        browser.total = 1;
        assert!(!browser.clear_empty_query());
        browser.total = 0;
        assert!(browser.clear_empty_query());
        assert!(!browser.clear_empty_query());
        assert!(browser.query.is_empty());
        assert_eq!(browser.filters.team, Some(4));
        assert_eq!(browser.filters.ids, Some([15].into()));
        assert_eq!(browser.active_saved_list.as_deref(), Some("Watch"));
        assert_eq!(browser.selection, [15, 22].into());
        assert_eq!(browser.sort, BrowseSort::Potential);
    }

    #[test]
    fn empty_results_clear_the_edit_target_but_keep_cross_page_checks() {
        let mut browser = focused_browser();
        browser.records.clear();
        browser.hidden_selected = 2;
        assert!(browser.reconcile_detail());
        assert!(browser.detail.is_none() && browser.active_field.is_none());
        assert_eq!(browser.field_page, 0);
        assert!(browser.checked_mastery.is_empty());
        assert!(browser.mastery_subset == MasterySubset::All);
        assert_eq!(browser.selection, BTreeSet::from([15, 22]));
        assert_eq!(browser.hidden_selected, 2);
        assert!(!browser.reconcile_detail());
    }

    #[test]
    fn refresh_retains_visible_detail_only_for_the_same_kind_and_id() {
        let mut browser = focused_browser();
        browser.records[0].name = "New name".into();
        assert!(!browser.reconcile_detail());
        assert!(browser.active_field.is_some());
        assert_eq!(browser.field_page, 2);
        browser.records[0].id = 22;
        assert!(browser.reconcile_detail());
        let mut browser = focused_browser();
        browser.records[0].kind = RecordKind::Staff;
        assert!(browser.reconcile_detail());
    }

    #[test]
    fn undo_confirmation_survives_detail_refresh() {
        let mut state = State::default();
        state.edit_status(EditOutcome::Applied(12));
        assert_eq!(state.status_key, "success");
        let pending = PendingKind::Detail(RecordKind::Athlete, 7, Some(EditOutcome::Undone(12)));
        let PendingKind::Detail(_, _, Some(result)) = pending else {
            panic!()
        };
        state.edit_status(result);
        assert_eq!(state.status_key, "undo_success");
        assert_eq!(state.status_message, "12");
    }

    #[test]
    fn only_matching_reply_can_close_an_active_review() {
        let mut state = State::default();
        state.pending = Some(Pending {
            kind: PendingKind::Apply,
            elapsed_us: 0,
            serial: 8,
        });
        state.review = Some(Review {
            acknowledged: false,
            kind: PreviewKind::Staged,
            token: 4,
            changes: vec![],
            page: 0,
            pages: 1,
            total: 1,
            affected: 1,
        });
        let edit = Edit {
            kind: RecordKind::Athlete,
            id: 7,
            key: "stat.last_hit".into(),
            before: json!(13),
            after: json!(51),
        };
        state.staged.push(Draft {
            name_at_stage: "Twin".into(),
            edit,
            section: Section::Stats,
            team: Some(0),
        });
        state
            .reviewed_drafts
            .insert((RecordKind::Athlete, 7, "stat.last_hit".into()));
        assert!(!state.accepts(7));
        assert!(state.accepts(8));
        state.request_failed("request_timeout");
        assert!(!state.accepts(8));
        assert!(state.review.is_none() && state.reviewed_drafts.is_empty());
        assert_eq!(state.staged.len(), 1);
        assert!(!state.status_message.is_empty());
    }

    #[test]
    fn staged_playstyle_values_are_displayed_as_mirrors() {
        let aggressive = trait_field("trait.aggressive_play", 20);
        let defensive = trait_field("trait.defensive_play", -20);
        let summary = RecordSummary {
            kind: RecordKind::Athlete,
            id: 15,
            name: String::new(),
            subtitle: String::new(),
            team_id: None,
            region_id: None,
            age: None,
            rating: None,
            potential: None,
            salary: None,
            contract_end: None,
            positions: Vec::new(),
            free_agent: false,
        };
        let state = State {
            browse: Browser {
                detail: Some(RecordDetail {
                    summary,
                    fields: vec![aggressive.clone(), defensive.clone()],
                    retirement_year: None,
                    communication: None,
                }),
                ..Browser::default()
            },
            staged: vec![Draft {
                name_at_stage: "Test".into(),
                edit: Edit {
                    kind: RecordKind::Athlete,
                    id: 15,
                    key: defensive.key.clone(),
                    before: json!(-20),
                    after: json!(50),
                },
                section: Section::Traits,
                team: None,
            }],
            ..State::default()
        };
        assert_eq!(state.staged_value(&aggressive), Some(json!(-50)));
        assert_eq!(state.staged_value(&defensive), Some(json!(50)));
        assert!(trait_active(50));
        assert!(!trait_active(49));
    }
}

#[cfg(test)]
mod workspace_review_tests {
    use super::*;
    #[test]
    fn rounded_financial_pair_does_not_hide_an_edit() {
        let row = Change {
            name: "Club".into(),
            label: "field.balance".into(),
            before: serde_json::json!(123.001),
            after: serde_json::json!(123.002),
        };
        for lang in Locale::ALL {
            let (before, after) = change_values(lang, &row);
            assert_eq!(before, "123.001");
            assert_eq!(after, "123.002");
        }
    }

    fn page(page: usize, total: usize) -> Review {
        let rows = (total - page * PREVIEW_PAGE_SIZE).min(PREVIEW_PAGE_SIZE);
        Review {
            kind: PreviewKind::Section,
            token: 8,
            affected: 2,
            total,
            page,
            pages: total.div_ceil(PREVIEW_PAGE_SIZE),
            acknowledged: false,
            changes: vec![
                Change {
                    name: "P".into(),
                    label: "field.stat.ego".into(),
                    before: 1.into(),
                    after: 2.into()
                };
                rows
            ],
        }
    }

    #[test]
    fn page_replies_must_be_complete_and_belong_to_the_live_preview() {
        let first = page(0, 35);
        let next = page(1, 35);
        assert!(first.valid(None));
        assert!(next.valid(Some(&first)));
        assert!(!page(2, 35).valid(Some(&first)));
        assert!(!next.valid(None));
        assert!(!page(1, 36).valid(Some(&first)));
        let mut last = page(2, 35);
        assert!(last.valid(Some(&next)));
        last.token = 77;
        assert!(!last.valid(Some(&next)));
        last.token = 8;
        last.affected = 4;
        assert!(!last.valid(Some(&next)));
        last.affected = 2;
        last.changes.pop();
        assert!(!last.valid(Some(&next)));
    }

    #[test]
    fn acknowledgement_is_specific_to_the_last_page_and_one_way_actions() {
        for kind in [
            PreviewKind::Staged,
            PreviewKind::Wages,
            PreviewKind::Bulk,
            PreviewKind::Section,
        ] {
            let mut r = page(0, 24);
            r.kind = kind;
            r.acknowledged = true;
            assert!(r.apply_request().is_none());
            let mut last = page(1, 24);
            last.kind = kind;
            assert!(last.apply_request().is_none());
            last.acknowledged = true;
            assert!(matches!(
                last.apply_request(),
                Some(Request::ConfirmReview { token: 8 })
            ));
            assert!(page(1, 24).apply_request().is_none());
        }
        for kind in [
            PreviewKind::Release,
            PreviewKind::Offer,
            PreviewKind::Transfer,
        ] {
            let mut r = page(0, 1);
            r.kind = kind;
            assert!(r.apply_request().is_none());
            r.acknowledged = true;
            assert!(matches!(
                r.apply_request(),
                Some(Request::ConfirmReview { token: 8 })
            ));
        }
        assert!(matches!(
            page(0, 16).apply_request(),
            Some(Request::Apply { token: 8 })
        ));
    }

    #[test]
    fn rejected_apply_preserves_economy_undo_but_uncertain_writes_clear_it() {
        for (reason, keep) in [
            ("stale_preview", true),
            ("connection_error", true),
            ("request_timeout", false),
            ("rollback_failed_restore_backup", false),
            ("readback_mismatch_restore_failed", false),
        ] {
            let mut s = State { wage_undo: Some((92, 3)), ..Default::default() };
            s.reject(Some(PendingKind::Apply), reason);
            assert_eq!(s.wage_undo, keep.then_some((92, 3)), "{reason}");
        }
    }

    #[test]
    fn timeouts_never_report_success_or_instruct_a_second_write() {
        for kind in [
            PendingKind::Support(1,true),
            PendingKind::Apply,
            PendingKind::Undo,
            PendingKind::RosterMove(2),
            PendingKind::RosterApply(2, 9),
            PendingKind::ClubWrite(0, None, 1),
            PendingKind::StaffWrite(1, None, 1, "ct_moved"),
            PendingKind::GroupWrite(None, 24),
        ] {
            let mut state = State::default();
            state.pending = Some(Pending {
                serial: 4,
                kind,
                elapsed_us: 0,
            });
            state.request_failed("request_timeout");
            assert!(matches!(
                state.receipt,
                Some(Receipt::Warning("write_unknown"))
            ));
            assert!(!state.accepts(4));
            assert!(state.pending.is_none());
        }
        let mut state = State::default();
        state.request_failed("request_timeout");
        assert!(state.receipt.is_none());
        state.request_failed("transfer_wage_failed");
        assert!(matches!(
            state.receipt,
            Some(Receipt::Warning("transfer_wage_failed"))
        ));
        state.request_failed("readback_mismatch_restore_failed");
        assert!(matches!(
            state.receipt,
            Some(Receipt::Warning("rollback_failed_restore_backup"))
        ));
    }
}
