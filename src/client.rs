use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mod_api_stable::{ClientSceneKindV1, StableClient, StableExtension, UiEventKindV1};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::Locale;
use crate::performance::{self, PresetField, PresetState, PresetStatus};
use crate::protocol::{
    encode_request, BrowseFilters, BrowseSort, Change, Edit, EditScope, Field, RecordDetail,
    RecordId, RecordKind, RecordSummary, Request, Response, Section, SectionBatchAction, COMMAND,
    EVENT, PAGE_SIZE, PREVIEW_PAGE_SIZE,
};
use crate::records::TRAIT_ACTIVATION_VALUE;

const CAREER_ROOT: &str = "main";
const SHELL: &str = "main.tfm2_game_editor";
const PANEL: &str = "main.tfm2_game_editor.panel";
const LAUNCHER: &str = "main.tfm2_game_editor_open";
const LAUNCHER_CAPTION: &str = "main.tfm2_game_editor_open.caption";
const FIELD_ROWS: usize = 12;
const SECTION_TABS: usize = ATHLETE_SECTIONS.len();
const REQUEST_TIMEOUT_US: u64 = 10_000_000;
const LOCALE_ASSET: &str = "#asset/game_editor/text/locale?active";
const EDITOR_FONT: &str = "asset/game_editor/font/all_regular";
const SUMMARY_SECTIONS: [Section; 3] = [Section::Positions, Section::Languages, Section::Contracts];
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
const EDIT_INPUTS: &[&str] = &[
    "query", "filter_team", "filter_region", "filter_age_min", "filter_age_max",
    "filter_potential_min", "filter_potential_max", "tag_input", "list_name",
    "value", "batch_value", "transfer_fee", "minimum", "maximum",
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
    Close,
    Route(Area),
    Kind(RecordKind),
    Filters,
    ApplyFilters,
    ResetFilters,
    Sort,
    SortBy(BrowseSort),
    Resize,
    SelectPage,
    PositionFilter,
    FreeAgentsFilter,
    Scope,
    MaxAll,
    SetAll,
    AdjustAll,
    SaveSigningPolicy,
    ClearSigningPolicy,
    ToggleColumn(usize),
    ResetColumns,
    BrowseRosterTeams,
    SidebarTeam(usize),
    SidebarPage(bool),
    ResetScope,
    UseRosterFilter,
    ChangeTransferSource,
    Offer(crate::protocol::OfferAction),
    PerformancePreview,
    PerformanceApply,
    Search,
    Refresh,
    Page(bool),
    Record(usize),
    Select(usize),
    ClearSelection,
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
    Comparison,
    CycleSavedList,
    SaveList,
    UseList,
    ClearListFilter,
    DeleteList,
    SaveTag,
    ClearTag,
    NextFieldChoice,
    Preview,
    BulkPreview,
    Release,
    Transfer,
    ReviewPage(bool),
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
    Economy,
    Performance,
}

const AREAS: [Area; 7] = [
    Area::Search, Area::Players, Area::Staff, Area::Teams, Area::Transfers,
    Area::Economy, Area::Performance,
];

impl Area {
    fn label(self) -> &'static str {
        match self {
            Self::Search => "nav_search",
            Self::Players => "players",
            Self::Staff => "staff",
            Self::Teams => "teams",
            Self::Transfers => "transfers",
            Self::Economy => "economy",
            Self::Performance => "performance",
        }
    }

    fn records(self) -> bool {
        matches!(self, Self::Search | Self::Players | Self::Staff | Self::Teams)
    }

    fn browse(self) -> bool {
        self.records() || self == Self::Transfers
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ScopeChoice {
    #[default]
    Current,
    Selected,
    Roster,
    Career,
}

impl ScopeChoice {
    fn label(self) -> &'static str {
        match self {
            Self::Current => "scope_this",
            Self::Selected => "scope_selected",
            Self::Roster => "scope_roster",
            Self::Career => "scope_career",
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

#[derive(Clone, Default, Deserialize, Serialize)]
struct EditorWorkspace {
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
            Some(bytes) if bytes.len() <= WORKSPACE_MAX_BYTES => serde_json::from_slice(&bytes).ok(),
            Some(_) => None,
            None if !ctx.save_contains_key(WORKSPACE_SAVE_KEY) => Some(Self::default()),
            None => None,
        }
    }

    fn tagged_ids(&self, query: &str) -> BTreeSet<RecordId> {
        let query = query.trim().to_lowercase();
        self.tags.iter().filter_map(|(&id, tag)| {
            tag.to_lowercase().contains(&query).then_some(id)
        }).collect()
    }
}

struct Draft {
    edit: Edit,
    section: Section,
    team: Option<RecordId>,
}

impl Draft {
    fn in_scope(&self, kind: RecordKind, section: Section, scope: &EditScope) -> bool {
        self.edit.kind == kind && self.section == section && match scope {
            EditScope::Ids(ids) => ids.contains(&self.edit.id),
            EditScope::Roster(team) => self.team == Some(*team),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingKind {
    SigningPolicy { update: bool },
    List,
    Detail(RecordKind, RecordId, Option<usize>),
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
    Transfer,
}

struct Pending {
    kind: PendingKind,
    elapsed_us: u64,
}

struct Review {
    kind: PreviewKind,
    token: u64,
    changes: Vec<Change>,
    page: usize,
    pages: usize,
    total: usize,
    affected: usize,
}

struct State {
    compact: bool,
    page_size: usize,
    panel_width: usize,
    can_resize: bool,
    roster_picker: bool,
    hidden_columns: BTreeSet<String>,
    in_career: bool,
    open: bool,
    dirty: bool,
    mount_failed: bool,
    launcher_mounted: Option<bool>,
    launcher_visible: bool,
    locale: Locale,
    locale_override: Option<Locale>,
    kind: RecordKind,
    area: Area,
    search_kind: RecordKind,
    browse: Browser,
    browser_cache: BTreeMap<(Area, RecordKind), Browser>,
    workspace: Option<EditorWorkspace>,
    workspace_generation: Option<u64>,
    selected_list: Option<String>,
    filter_draft: Option<BrowseFilters>,
    transfer_source: Option<RecordSummary>,
    transfer_destination: Option<RecordSummary>,
    roster_filter: Option<(RecordId, String)>,
    sidebar_teams: Vec<(RecordId, String)>,
    sidebar_page: usize,
    batch_scope: ScopeChoice,
    wage_scope: ScopeChoice,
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
            compact: false,
            page_size: PAGE_SIZE,
            panel_width: 1060,
            can_resize: false,
            roster_picker: false,
            hidden_columns: BTreeSet::new(),
            in_career: false,
            open: false,
            dirty: true,
            mount_failed: false,
            launcher_mounted: None,
            launcher_visible: false,
            locale: Locale::default(),
            locale_override: None,
            kind: RecordKind::Athlete,
            area: Area::default(),
            search_kind: RecordKind::Athlete,
            browse: Browser::default(),
            browser_cache: BTreeMap::new(),
            workspace: None,
            workspace_generation: None,
            selected_list: None,
            filter_draft: None,
            transfer_source: None,
            transfer_destination: None,
            roster_filter: None,
            sidebar_teams: Vec::new(),
            sidebar_page: 0,
            batch_scope: ScopeChoice::Current,
            wage_scope: ScopeChoice::Career,
            signing_policy: None,
            performance: None,
            performance_review: false,
            active_champions: BTreeSet::new(),
            staged: Vec::new(),
            reviewed_drafts: BTreeSet::new(),
            review: None,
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
                let locale_override = state.locale_override;
                *state = State {
                    locale_override, compact: state.compact,
                    ..State::default()
                };
                self.launcher_clicked.store(false, Ordering::Relaxed);
            }
            return;
        }
        state.in_career = true;
        if let mod_api_stable::SaveNamespaceStatus::Ready { generation, .. } = ctx.save_namespace_ready() {
            if state.workspace_generation != Some(generation) {
                if state.workspace_generation.is_some() {
                    state.close(ctx);
                    *state = State { in_career: true, compact: state.compact, locale_override: state.locale_override, ..State::default() };
                    if let Ok(mut actions) = self.actions.lock() { actions.clear(); }
                }
                state.workspace = EditorWorkspace::load(ctx);
                state.hidden_columns = state.workspace.as_ref()
                    .map_or_else(BTreeSet::new, |workspace| workspace.hidden_columns.clone());
                if !state.open {
                    if let Some(compact) = state.workspace.as_ref().and_then(|workspace| workspace.compact) {
                        state.compact = compact;
                    }
                }
                state.workspace_generation = Some(generation);
                state.dirty = true;
            }
        }

        let on_career_screen = ctx.client_scene_kind() == Some(ClientSceneKindV1::Main);
        if !on_career_screen && state.open {
            state.close(ctx);
        }

        if let Some(pending) = state.pending.as_mut() {
            pending.elapsed_us = pending.elapsed_us.saturating_add(dt_micros);
            for event in ctx.take_events() {
                if event.event == EVENT {
                    if let Ok(response) = serde_json::from_slice::<Response>(&event.payload) {
                        state.receive(ctx, response);
                    }
                }
            }
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| pending.elapsed_us >= REQUEST_TIMEOUT_US)
            {
                state.pending = None;
                state.status("request_timeout");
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
        if clicked {
            if state.open {
                state.close(ctx);
            } else {
                self.open(ctx, &mut state);
            }
        }
        if !state.open {
            return;
        }
        if !ctx.ui_exists(SHELL) {
            if !self.mount(ctx, &mut state) {
                state.open = false;
                return;
            }
            ctx.ui_set_visible(SHELL, true);
            set_input(ctx, "query", &state.browse.query);
            state.fill_active(ctx);
            state.fill_tag(ctx);
        }

        let actions = self
            .actions
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue));
        if let Ok(actions) = actions {
            for action in actions {
                if !state.open {
                    break;
                }
                if action == Action::Resize && state.pending.is_none() {
                    self.resize(ctx, &mut state);
                } else {
                    state.act(ctx, action);
                }
            }
        }
        if state.open && state.dirty {
            state.draw(ctx);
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
        if !self.mount(ctx, state) {
            return;
        }
        if let Ok(mut actions) = self.actions.lock() {
            actions.clear();
        }
        state.open = true;
        state.dirty = true;
        state.locale = state.locale_override.unwrap_or_else(|| game_locale(ctx));
        ctx.ui_set_visible(SHELL, true);
        set_input(ctx, "query", &state.browse.query);
        state.fill_tag(ctx);
        if state.pending.is_none() && state.area.browse() && !state.browse.loaded {
            state.list(ctx, state.browse.page);
        }
    }

    fn resize(&self, ctx: &mut StableClient<'_>, state: &mut State) {
        let values: Vec<_> = EDIT_INPUTS.iter().map(|name| get_input(ctx, name)).collect();
        let old_size = state.page_size;
        if !ctx.ui_remove_node(SHELL) {
            return;
        }
        state.compact = !state.compact;
        if let Some(mut workspace) = state.workspace.clone().filter(|_| ctx.save_can_write()) {
            workspace.compact = Some(state.compact);
            state.write_workspace(ctx, workspace);
        }
        if self.mount(ctx, state) {
            ctx.ui_set_visible(SHELL, true);
            for (name, value) in EDIT_INPUTS.iter().zip(values) {
                set_input(ctx, name, &value);
            }
            if state.page_size != old_size {
                for browser in state.browser_cache.values_mut().chain(std::iter::once(&mut state.browse)) {
                    browser.page = browser.page * old_size / state.page_size;
                    browser.loaded = false;
                }
                if state.area.browse() {
                    state.list(ctx, state.browse.page);
                }
            }
        }
    }

    fn mount(&self, ctx: &mut StableClient<'_>, state: &mut State) -> bool {
        if ctx.ui_exists(SHELL) {
            return true;
        }
        if !ctx.ui_exists(CAREER_ROOT) {
            return false;
        }
        let (_, _, w, h) = ctx.ui_contents_rect(CAREER_ROOT).unwrap_or((0., 0., 1092., 724.));
        let mut width = (w as usize).saturating_sub(32).clamp(1060, 1888);
        let mut height = (h as usize).saturating_sub(32).clamp(692, 1048);
        state.can_resize = width > 1120 || height > 712;
        if state.compact {
            width = width.min(1120);
            height = height.min(712);
        }
        state.page_size = (height - 383) / 24;
        state.panel_width = width;
        if !ctx.ui_spawn_source(CAREER_ROOT, &layout(width, height, state.page_size)) {
            if !state.mount_failed {
                eprintln!("[Game Editor] The game rejected the editor UI template.");
                state.mount_failed = true;
            }
            return false;
        }
        state.mount_failed = false;
        state.dirty = true;

        let mut handlers = vec![
            ("close".into(), Action::Close),
            ("resize".into(), Action::Resize),
            ("comparison_name".into(), Action::SortBy(BrowseSort::Name)),
            ("search_players".into(), Action::Kind(RecordKind::Athlete)),
            ("search_teams".into(), Action::Kind(RecordKind::Team)),
            ("search_staff".into(), Action::Kind(RecordKind::Staff)),
            ("filter".into(), Action::Filters),
            ("apply_filters".into(), Action::ApplyFilters),
            ("reset_filters".into(), Action::ResetFilters),
            ("filter_position".into(), Action::PositionFilter),
            ("filter_free".into(), Action::FreeAgentsFilter),
            ("sort".into(), Action::Sort),
            ("select_page".into(), Action::SelectPage),
            ("scope".into(), Action::Scope),
            ("economy_scope".into(), Action::Scope),
            ("max_all".into(), Action::MaxAll),
            ("save_signing_policy".into(), Action::SaveSigningPolicy),
            ("clear_signing_policy".into(), Action::ClearSigningPolicy),
            ("adjust_all".into(), Action::AdjustAll),
            ("reset_columns".into(), Action::ResetColumns),
            ("team_prev".into(), Action::SidebarPage(false)),
            ("team_next".into(), Action::SidebarPage(true)),
            ("browse_roster_teams".into(), Action::BrowseRosterTeams),
            ("set_all".into(), Action::SetAll),
            ("reset_scope".into(), Action::ResetScope),
            ("use_roster".into(), Action::UseRosterFilter),
            ("limit_offer_wage".into(), Action::Offer(crate::protocol::OfferAction::LimitWage)),
            ("accept_offer".into(), Action::Offer(crate::protocol::OfferAction::Accept)),
            ("clear_cooldown".into(), Action::Offer(crate::protocol::OfferAction::ClearCooldown)),
            ("change_source".into(), Action::ChangeTransferSource),
            ("performance_preview".into(), Action::PerformancePreview),
            ("performance_apply".into(), Action::PerformanceApply),
            ("search".into(), Action::Search),
            ("refresh".into(), Action::Refresh),
            ("prev".into(), Action::Page(false)),
            ("next".into(), Action::Page(true)),
            ("clear".into(), Action::ClearSelection),
            ("fields_prev".into(), Action::FieldPage(false)),
            ("fields_next".into(), Action::FieldPage(true)),
            ("stage".into(), Action::Stage),
            ("trait_toggle".into(), Action::TraitToggle),
            ("trait_clear".into(), Action::TraitClear),
            ("communication_toggle".into(), Action::CommunicationToggle),
            ("communication_max".into(), Action::CommunicationMax),
            ("mastery_subset".into(), Action::MasterySubset),
            ("mastery_clear".into(), Action::MasteryClearChecks),
            ("show_comparison".into(), Action::Comparison),
            ("choose_list".into(), Action::CycleSavedList),
            ("save_list".into(), Action::SaveList),
            ("use_list".into(), Action::UseList),
            ("clear_list_filter".into(), Action::ClearListFilter),
            ("delete_list".into(), Action::DeleteList),
            ("save_tag".into(), Action::SaveTag),
            ("clear_tag".into(), Action::ClearTag),
            ("next_field_choice".into(), Action::NextFieldChoice),
            ("preview".into(), Action::Preview),
            ("bulk".into(), Action::BulkPreview),
            ("release_contract".into(), Action::Release),
            ("transfer".into(), Action::Transfer),
            ("review_prev".into(), Action::ReviewPage(false)),
            ("review_next".into(), Action::ReviewPage(true)),
            ("cancel".into(), Action::Cancel),
            ("apply".into(), Action::Apply),
            ("undo".into(), Action::Undo),
            ("locale".into(), Action::Locale),
        ];
        handlers.extend(AREAS.into_iter().enumerate().map(|(index, area)|
            (format!("route_{index}"), Action::Route(area))));
        handlers.extend((0..SECTION_TABS).map(|index|
            (format!("section_{index}"), Action::Section(index))));
        handlers.extend((0..COMPARISON_COLUMNS.len()).map(|index| {
            (format!("column_{index}"), Action::ToggleColumn(index))
        }));
        handlers.extend(COMPARISON_COLUMNS.iter().enumerate().filter_map(|(index, (_, _, sort))| {
            Some((format!("comparison_header_{index}"), Action::SortBy((*sort)?)))
        }));
        handlers.extend((0..state.page_size).flat_map(|i| {
            [
                (format!("sidebar_team_{i}"), Action::SidebarTeam(i)),
                (format!("record_{i}"), Action::Record(i)),
                (format!("select_{i}"), Action::Select(i)),
                (format!("comparison_record_{i}"), Action::Record(i)),
                (format!("comparison_select_{i}"), Action::Select(i)),
            ]
        }));
        handlers.extend((0..FIELD_ROWS).flat_map(|i| [
            (format!("field_{i}"), Action::Field(i)),
            (format!("mastery_field_{i}"), Action::Field(i)),
            (format!("mastery_check_{i}"), Action::MasteryCheck(i)),
        ]));
        for (name, action) in handlers {
            let actions = Arc::clone(&self.actions);
            ctx.ui_register_click(&path(&name), "", move |_| {
                if let Ok(mut queue) = actions.lock() {
                    if queue.last() != Some(&action) {
                        queue.push(action);
                    }
                }
            });
        }
        let actions = Arc::clone(&self.actions);
        ctx.ui_register_path_events(&path("query"), move |client| {
            if client.ui_current_event().is_some_and(|event|
                event.kind == Some(UiEventKindV1::TextEditComplete))
            {
                if let Ok(mut queue) = actions.lock() {
                    if queue.last() != Some(&Action::Search) {
                        queue.push(Action::Search);
                    }
                }
            }
        });
        true
    }
}

impl State {
    fn close(&mut self, ctx: &mut StableClient<'_>) {
        self.open = false;
        ctx.ui_set_visible(SHELL, false);
    }

    fn status(&mut self, key: &'static str) {
        self.status_key = key;
        self.status_message.clear();
        self.dirty = true;
    }

    fn request(&mut self, ctx: &mut StableClient<'_>, kind: PendingKind, request: Request) {
        if let Some(payload) = encode_request(&request) {
            // Ignore delayed responses from commands whose wait expired.
            ctx.take_events();
            if ctx.send_command(COMMAND, &payload) {
                self.pending = Some(Pending {
                    kind,
                    elapsed_us: 0,
                });
                self.status("loading");
                return;
            }
        }
        self.status("connection_error");
    }

    fn list(&mut self, ctx: &mut StableClient<'_>, page: usize) {
        let (query, filters) = self.search_request();
        self.request(
            ctx,
            PendingKind::List,
            Request::Browse {
                kind: self.kind,
                query,
                page,
                page_size: Some(self.page_size),
                filters,
                sort: self.browse.sort,
                selected: self.browse.selection.iter().copied().collect(),
            },
        );
    }

    fn tag_query(&self) -> Option<&str> {
        (self.area == Area::Search && self.kind == RecordKind::Athlete)
            .then(|| self.browse.query.strip_prefix("tag:"))
            .flatten()
    }

    fn search_request(&self) -> (String, BrowseFilters) {
        let mut filters = self.browse.filters.clone();
        if let Some(tag) = self.tag_query() {
            let mut tagged = self.workspace.as_ref().map_or_else(BTreeSet::new, |workspace| workspace.tagged_ids(tag));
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
        self.area == Area::Search && self.kind != RecordKind::Team
            && (self.browse.comparison || self.browse.detail.is_none())
    }

    fn current_tag(&self) -> Option<&str> {
        let summary = &self.browse.detail.as_ref()?.summary;
        if summary.kind != RecordKind::Athlete {
            return None;
        }
        self.workspace.as_ref()?.tags.get(&summary.id).map(String::as_str)
    }

    fn fill_tag(&self, ctx: &mut StableClient<'_>) {
        set_input(ctx, "tag_input", self.current_tag().unwrap_or_default());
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

    fn edit_tag(&mut self, ctx: &mut StableClient<'_>, remove: bool) {
        let Some(summary) = self.browse.detail.as_ref().map(|detail| &detail.summary) else { return; };
        if summary.kind != RecordKind::Athlete || self.section() != Section::Stats || self.comparison_visible() {
            return;
        }
        let Some(mut workspace) = self.workspace.clone() else {
            self.status("list_unavailable");
            return;
        };
        if remove {
            workspace.tags.remove(&summary.id);
        } else {
            let input = get_input(ctx, "tag_input");
            let Some(tag) = workspace_label(&input) else {
                self.status("tag_invalid");
                return;
            };
            workspace.tags.insert(summary.id, tag.to_owned());
        }
        if self.write_workspace(ctx, workspace) {
            self.fill_tag(ctx);
            self.status("tag_saved");
        }
    }

    fn save_list(&mut self, ctx: &mut StableClient<'_>) {
        let input = get_input(ctx, "list_name");
        let Some(name) = workspace_label(&input).filter(|_| !self.browse.selection.is_empty()) else {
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
        workspace.lists.insert(name.to_owned(), self.browse.selection.clone());
        if self.write_workspace(ctx, workspace) {
            self.selected_list = Some(name.to_owned());
            self.status("list_saved");
            if self.browse.active_saved_list.as_deref() == Some(name) {
                self.use_list(ctx);
            }
        }
    }

    fn clamp_mastery_page(&mut self, ctx: &mut StableClient<'_>) {
        if self.active().is_some_and(|field| !self.mastery_matches(field)) {
            self.browse.active_field = None;
            self.fill_active(ctx);
        }
        self.browse.field_page = self.browse.field_page
            .min(self.field_count().div_ceil(FIELD_ROWS).saturating_sub(1));
        self.dirty = true;
    }

    fn next_field_choice(&mut self, ctx: &mut StableClient<'_>) {
        let Some(field) = self.active().filter(|field| field.editable) else { return; };
        let Some(choices) = crate::records::field_options(&field.key) else { return; };
        if choices.is_empty() {
            return;
        }
        let current = self.staged_value(field).unwrap_or_else(|| field.value.clone());
        let index = choices.iter().position(|choice| Some(*choice) == current.as_str());
        let next = index.map_or(0, |index| (index + 1) % choices.len());
        self.stage_value(ctx, Value::from(choices[next]));
    }

    fn use_list(&mut self, ctx: &mut StableClient<'_>) {
        let Some(name) = self.selected_list.as_ref() else { return; };
        if let Some(ids) = self.workspace.as_ref().and_then(|workspace| workspace.lists.get(name)) {
            self.browse.active_saved_list = Some(name.clone());
            self.browse.filters.ids = Some(ids.clone());
            self.browse.query.clear();
            set_input(ctx, "query", "");
            self.list(ctx, 0);
        }
    }

    fn clear_list_filter(&mut self, ctx: &mut StableClient<'_>) {
        self.browse.active_saved_list = None;
        self.browse.filters.ids = None;
        self.list(ctx, 0);
    }

    fn delete_list(&mut self, ctx: &mut StableClient<'_>) {
        let (Some(name), Some(mut workspace)) = (self.selected_list.clone(), self.workspace.clone()) else { return; };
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

    fn route(&mut self, ctx: &mut StableClient<'_>, area: Area) {
        self.roster_picker = false;
        let kind = match area {
            Area::Search => self.search_kind,
            Area::Players => RecordKind::Athlete,
            Area::Staff => RecordKind::Staff,
            Area::Teams => RecordKind::Team,
            Area::Transfers if self.transfer_source.is_some() => RecordKind::Team,
            Area::Transfers => RecordKind::Athlete,
            Area::Economy | Area::Performance => self.kind,
        };
        self.switch_browser(ctx, area, kind);
        if area == Area::Economy && self.pending.is_none() {
            self.request(ctx, PendingKind::SigningPolicy { update: false }, Request::GetSigningPolicy);
        }
        if area == Area::Performance {
            self.performance_review = false;
            self.refresh_preset();
        }
    }

    fn switch_browser(&mut self, ctx: &mut StableClient<'_>, area: Area, kind: RecordKind) {
        if (self.area, self.kind) != (area, kind) {
            if self.area.browse() {
                self.browser_cache.insert(
                    (self.area, self.kind),
                    std::mem::take(&mut self.browse),
                );
            }
            self.browse = self.browser_cache.remove(&(area, kind)).unwrap_or_default();
            self.area = area;
            self.kind = kind;
            self.filter_draft = None;
            set_input(ctx, "query", &self.browse.query);
            self.fill_active(ctx);
            self.fill_tag(ctx);
        }
        self.status("ready");
        if self.area.browse() && !self.browse.loaded {
            self.list(ctx, self.browse.page);
        }
    }

    fn open_filters(&mut self, ctx: &mut StableClient<'_>) {
        let filters = &self.browse.filters;
        for (label, value) in [
            ("filter_team", filters.team.map(|id| id.to_string())),
            ("filter_region", filters.region.map(|id| id.to_string())),
            ("filter_age_min", filters.age_min.map(|value| value.to_string())),
            ("filter_age_max", filters.age_max.map(|value| value.to_string())),
            ("filter_potential_min", filters.potential_min.map(|value| value.to_string())),
            ("filter_potential_max", filters.potential_max.map(|value| value.to_string())),
        ] {
            set_input(ctx, label, value.as_deref().unwrap_or(""));
        }
        self.filter_draft = Some(filters.clone());
        self.dirty = true;
    }

    fn apply_filters(&mut self, ctx: &mut StableClient<'_>) {
        if let Some(draft) = self.filter_draft.as_ref() {
            let filters = read_filters(ctx, draft);
            match filters {
                Ok(filters) => {
                    self.browse.filters = filters;
                    self.filter_draft = None;
                    self.list(ctx, 0);
                }
                Err(()) => self.status("invalid_filter"),
            }
        }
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

    fn receive(&mut self, ctx: &mut StableClient<'_>, response: Response) {
        let Some(inflight) = self.pending.as_ref().map(|pending| pending.kind) else {
            return;
        };
        match response {
            Response::Browse {
                kind,
                query,
                page,
                pages,
                total,
                records,
                hidden_selected,
            } if inflight == PendingKind::List && kind == self.kind &&
                query == if self.tag_query().is_some() { "" } else { self.browse.query.as_str() } => {
                self.pending = None;
                self.browse.page = page;
                self.browse.pages = pages;
                self.browse.total = total;
                self.browse.records = records;
                self.browse.hidden_selected = hidden_selected;
                let refresh_detail = !self.browse.loaded;
                self.browse.loaded = true;
                self.status(if total == 0 { "no_results" } else { "ready" });
                if refresh_detail {
                    if let Some(detail) = &self.browse.detail {
                        self.load_detail(ctx, kind, detail.summary.id);
                    }
                }
            }
            Response::Detail(detail) => {
                let change_count = match inflight {
                    PendingKind::Detail(kind, id, count)
                        if kind == detail.summary.kind && id == detail.summary.id =>
                    {
                        count
                    }
                    _ => return,
                };
                let same_record = self.browse
                    .detail
                    .as_ref()
                    .is_some_and(|current| current.summary.id == detail.summary.id);
                self.pending = None;
                if !same_record {
                    self.browse.field_page = 0;
                    self.browse.active_field = None;
                    self.browse.checked_mastery.clear();
                    if self.browse.mastery_subset == MasterySubset::Checked {
                        self.browse.mastery_subset = MasterySubset::All;
                    }
                } else {
                    self.browse.checked_mastery.retain(|key| {
                        detail.fields.iter().any(|field| &field.key == key && field.editable)
                    });
                }
                if let Some(record) = self.browse.records.iter_mut().find(|record| {
                    record.kind == detail.summary.kind && record.id == detail.summary.id
                }) {
                    *record = detail.summary.clone();
                }
                self.staged.retain(|draft| {
                    draft.edit.kind != detail.summary.kind || draft.edit.id != detail.summary.id
                        || detail.fields.iter().any(|field| {
                            field.key == draft.edit.key && field.value == draft.edit.before
                        })
                });
                self.browse.detail = Some(detail);
                self.browse.field_page = self.browse
                    .field_page
                    .min(self.field_count().div_ceil(FIELD_ROWS).saturating_sub(1));
                self.fill_active(ctx);
                self.fill_tag(ctx);
                if let Some(count) = change_count {
                    self.applied_status(count);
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
                self.pending = None;
                if total == 0 {
                    self.review = None;
                    let status = if kind == PreviewKind::Wages {
                        "no_signed_wages"
                    } else {
                        "no_change"
                    };
                    self.status(status);
                } else {
                    self.review = Some(Review {
                        kind,
                        token,
                        changes,
                        page,
                        pages,
                        total,
                        affected,
                    });
                    self.status("review_changes");
                }
            }
            Response::Applied { count }
                if matches!(inflight, PendingKind::Apply | PendingKind::Undo) =>
            {
                self.pending = None;
                let applied_review = self.review.take();
                if let Some(review) = applied_review {
                    if review.kind == PreviewKind::Staged {
                        self.staged.retain(|draft| {
                            let edit = &draft.edit;
                            !self.reviewed_drafts.contains(&(edit.kind, edit.id, edit.key.clone()))
                        });
                        self.reviewed_drafts.clear();
                    }
                    if review.kind == PreviewKind::Transfer {
                        self.transfer_source = None;
                        self.transfer_destination = None;
                        self.switch_browser(ctx, Area::Transfers, RecordKind::Athlete);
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
                            PendingKind::Detail(kind, id, Some(count)),
                            Request::Detail { kind, id },
                        );
                    }
                }
                self.applied_status(count);
            }
            Response::SigningPolicy(policy) if matches!(inflight, PendingKind::SigningPolicy { .. }) => {
                self.pending = None;
                self.signing_policy = policy;
                self.status(if inflight == (PendingKind::SigningPolicy { update: true }) {
                    "signing_policy_saved"
                } else { "ready" });
            }
            Response::Error(message) => {
                self.pending = None;
                self.status("error");
                self.status_message = self.locale.text(&message).to_owned();
            }
            _ => {}
        }
    }

    fn applied_status(&mut self, count: usize) {
        self.status("success");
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
        self.browse.detail.iter().flat_map(|detail| detail.fields.iter()).filter(|field| {
            field.section == self.section() && (field.section != Section::Mastery
                || self.mastery_matches(field))
        })
    }

    fn mastery_matches(&self, field: &Field) -> bool {
        let Some(champion) = field.key.strip_prefix("mastery.") else { return false };
        match self.browse.mastery_subset {
            MasterySubset::All => true,
            MasterySubset::Active => self.active_champions.contains(champion),
            MasterySubset::Inactive => !self.active_champions.contains(champion),
            MasterySubset::Checked => self.browse.checked_mastery.contains(&field.key),
        }
    }

    fn field_at(&self, row: usize) -> Option<&Field> {
        self.section_fields().nth(
                self.browse.field_page
                    .saturating_mul(FIELD_ROWS)
                    .saturating_add(row),
            )
    }

    fn active(&self) -> Option<&Field> {
        let name = self.browse.active_field.as_ref()?;
        self.browse.detail
            .as_ref()?
            .fields
            .iter()
            .find(|field| &field.key == name)
    }

    fn fill_active(&self, ctx: &mut StableClient<'_>) {
        let text = self.active().map_or_else(String::new, |field| {
            field_input_value(field, &self.staged_value(field).unwrap_or_else(|| field.value.clone()))
        });
        set_input(ctx, "value", &text);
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
        if action == Action::Close {
            self.close(ctx);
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
                Action::Apply => {
                    self.request(
                        ctx,
                        PendingKind::Apply,
                        Request::Apply {
                            token: review.token,
                        },
                    );
                }
                _ => {}
            }
            return;
        }

        match action {
            Action::Route(area) => self.route(ctx, area),
            Action::Kind(kind) if self.area == Area::Search => {
                self.search_kind = kind;
                self.switch_browser(ctx, Area::Search, kind);
            }
            Action::Search if self.area.browse() && self.filter_draft.is_none() => {
                self.browse.query = get_input(ctx, "query").trim().chars().take(100).collect();
                self.list(ctx, 0);
            }
            Action::Filters if self.area.browse() => {
                if self.filter_draft.take().is_some() {
                    self.dirty = true;
                } else {
                    self.open_filters(ctx);
                }
            }
            Action::ApplyFilters => self.apply_filters(ctx),
            Action::ResetFilters => {
                self.browse.filters = BrowseFilters::default();
                self.browse.active_saved_list = None;
                self.filter_draft = None;
                self.roster_filter = None;
                self.list(ctx, 0);
            }
            Action::PositionFilter => {
                const POSITIONS: [Option<&str>; 6] = [
                    None, Some("top"), Some("jungle"), Some("mid"), Some("bottom"), Some("support"),
                ];
                if let Some(draft) = self.filter_draft.as_mut() {
                    let position = POSITIONS.iter()
                        .position(|item| *item == draft.position.as_deref()).unwrap_or(0);
                    draft.position = POSITIONS[(position + 1) % POSITIONS.len()].map(str::to_owned);
                    self.dirty = true;
                }
            }
            Action::FreeAgentsFilter => {
                if let Some(draft) = self.filter_draft.as_mut() {
                    draft.free_agents = !draft.free_agents;
                    self.dirty = true;
                }
            }
            Action::SortBy(sort) if self.comparison_visible() => {
                self.browse.sort = sort;
                self.list(ctx, 0);
            }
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
            Action::Refresh => {
                if self.area == Area::Performance {
                    self.performance_review = false;
                    self.refresh_preset();
                } else if self.area.browse() {
                    self.browse.loaded = false;
                    self.list(ctx, self.browse.page);
                }
            }
            Action::Page(next) => {
                let page = adjacent(self.browse.page, self.browse.pages, next);
                if page != self.browse.page {
                    self.list(ctx, page);
                }
            }
            Action::Record(row) => {
                if let Some(record) = self.browse.records.get(row).cloned() {
                    if self.area == Area::Transfers {
                        if self.transfer_source.is_some() {
                            self.transfer_destination = Some(record);
                            self.status("ready");
                        } else {
                            self.transfer_source = Some(record);
                            self.transfer_destination = None;
                            set_input(ctx, "transfer_fee", "0");
                            self.switch_browser(ctx, Area::Transfers, RecordKind::Team);
                        }
                    } else if self.roster_picker && record.kind == RecordKind::Team {
                        self.open_roster(ctx, record);
                    } else {
                        self.browse.comparison = false;
                        self.load_detail(ctx, record.kind, record.id);
                    }
                }
            }
            Action::Select(row) => {
                if let Some(record) = self.browse.records.get(row) {
                    if !self.browse.selection.remove(&record.id) {
                        self.browse.selection.insert(record.id);
                    }
                    self.dirty = true;
                }
            }
            Action::SelectPage => {
                self.browse.selection.extend(self.browse.records.iter().map(|record| record.id));
                self.dirty = true;
            }
            Action::ClearSelection => {
                self.browse.selection.clear();
                self.browse.hidden_selected = 0;
                self.dirty = true;
            }
            Action::Section(index) if index < self.sections().len() => {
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
                if let Some(field) = self.active().filter(|field| field.section == Section::Traits) {
                    if let Some(current) = field.value.as_i64() {
                        let proposed = self.staged_value(field)
                            .and_then(|value| value.as_i64()).unwrap_or(current);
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
                if self.active().is_some_and(|field| field.section == Section::Traits && field.editable) {
                    self.stage_value(ctx, Value::from(0));
                }
            }
            Action::CommunicationToggle => {
                if let Some(field) = self.active().filter(|field|
                    field.section == Section::Languages && field.editable)
                {
                    let proposed = self.staged_value(field).unwrap_or_else(|| field.value.clone());
                    if proposed.is_null() {
                        let value = if field.value.is_null() { Value::from(1) }
                            else { field.value.clone() };
                        self.stage_value(ctx, value);
                    } else {
                        self.stage_value(ctx, Value::Null);
                    }
                }
            }
            Action::CommunicationMax => {
                if let Some(maximum) = self.active().filter(|field| {
                    field.section == Section::Languages && field.editable
                }).and_then(|field| field.max) {
                    self.stage_value(ctx, Value::from(maximum));
                }
            }
            Action::MasterySubset if self.section() == Section::Mastery => {
                self.browse.mastery_subset = match self.browse.mastery_subset {
                    MasterySubset::All if self.active_champions.is_empty() => MasterySubset::Checked,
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
                if let Some(key) = self.field_at(row).filter(|field| field.editable).map(|field| field.key.clone()) {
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
            Action::Comparison if self.area == Area::Search => {
                self.browse.comparison = true;
                self.dirty = true;
            }
            Action::CycleSavedList if self.comparison_visible() && self.kind == RecordKind::Athlete => {
                if let Some(workspace) = &self.workspace {
                    self.selected_list = workspace.lists.keys().find(|name| self.selected_list.as_ref()
                        .is_none_or(|current| *name > current))
                        .or_else(|| workspace.lists.keys().next()).cloned();
                    self.dirty = true;
                }
            }
            Action::SaveList if self.comparison_visible() && self.kind == RecordKind::Athlete => self.save_list(ctx),
            Action::UseList if self.comparison_visible() && self.kind == RecordKind::Athlete => self.use_list(ctx),
            Action::ClearListFilter if self.comparison_visible() && self.kind == RecordKind::Athlete => self.clear_list_filter(ctx),
            Action::DeleteList if self.comparison_visible() && self.kind == RecordKind::Athlete => self.delete_list(ctx),
            Action::SaveTag => self.edit_tag(ctx, false),
            Action::ClearTag => self.edit_tag(ctx, true),
            Action::NextFieldChoice => self.next_field_choice(ctx),
            Action::Scope => self.cycle_scope(),
            Action::MaxAll => self.preview_section(ctx, SectionBatchAction::Max),
            Action::SetAll | Action::AdjustAll => {
                if let Ok(value) = get_input(ctx, "batch_value").trim().parse::<i64>() {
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
                    self.staged.retain(|draft| !draft.in_scope(kind, section, &scope));
                    self.fill_active(ctx);
                    self.status("reset_drafts");
                } else {
                    self.status("no_batch_scope");
                }
            }
            Action::Preview => {
                if self.area == Area::Economy {
                    self.preview_wages(ctx);
                } else if self.area == Area::Transfers {
                    self.preview_transfer(ctx);
                } else if let Some(scope) = self.record_scope() {
                    let edits = self.scoped_drafts(&scope).map(|draft| draft.edit.clone())
                        .collect::<Vec<_>>();
                    if edits.is_empty() {
                        return;
                    }
                    self.reviewed_drafts = edits.iter().map(|edit|
                        (edit.kind, edit.id, edit.key.clone())).collect();
                    self.request(ctx, PendingKind::Preview(PreviewKind::Staged), Request::Preview { edits });
                }
            }
            Action::BulkPreview => {
                if let Some(field) = self.active()
                    .filter(|field| field.editable && field.value.is_number())
                {
                    if !self.browse.selection.is_empty() {
                        if let Some(after) = parse_value(field, &get_input(ctx, "value")) {
                            self.request(ctx, PendingKind::Preview(PreviewKind::Bulk),
                                Request::BulkPreview {
                                    kind: self.kind,
                                    ids: self.browse.selection.iter().copied().collect(),
                                    key: field.key.clone(),
                                    after,
                                });
                        } else {
                            self.status("invalid_value");
                        }
                    }
                }
            }
            Action::Release => {
                if let Some(detail) = self.browse.detail.as_ref().filter(|d| d.summary.team_id.is_some()) {
                    let request = Request::ReleasePreview { kind: detail.summary.kind, id: detail.summary.id };
                    self.request(ctx, PendingKind::Preview(PreviewKind::Release), request);
                }
            }
            Action::Transfer => {
                if let Some(detail) = self.browse.detail.as_ref()
                    .filter(|detail| detail.summary.kind == RecordKind::Athlete || (detail.summary.kind == RecordKind::Staff && detail.summary.team_id.is_some()))
                {
                    self.transfer_source = Some(detail.summary.clone());
                    self.transfer_destination = None;
                    set_input(ctx, "transfer_fee", "0");
                    self.route(ctx, Area::Transfers);
                }
            }
            Action::Offer(action) => {
                if let Some(source) = self.transfer_source.as_ref().filter(|r| r.kind == RecordKind::Athlete) {
                    let request = Request::OfferPreview { athlete: source.id, action };
                    self.request(ctx, PendingKind::Preview(PreviewKind::Section), request);
                }
            }
            Action::ChangeTransferSource => {
                self.transfer_source = None;
                self.transfer_destination = None;
                self.switch_browser(ctx, Area::Transfers, RecordKind::Athlete);
            }
            Action::SidebarPage(next) if self.area == Area::Players => {
                let pages = self.sidebar_teams.len().div_ceil(self.page_size - 1);
                self.sidebar_page = adjacent(self.sidebar_page, pages.max(1), next);
                self.dirty = true;
            }
            Action::SidebarTeam(row) if self.area == Area::Players => {
                let index = self.sidebar_page * (self.page_size - 1) + row;
                if let Some((id, name)) = self.sidebar_teams.get(index).cloned() {
                    self.show_roster(ctx, id, name);
                }
            }
            Action::BrowseRosterTeams if self.area == Area::Players => {
                self.route(ctx, Area::Teams);
                self.roster_picker = true;
            }
            Action::UseRosterFilter => {
                if let Some(team) = self.browse.detail.as_ref()
                    .filter(|detail| detail.summary.kind == RecordKind::Team)
                    .map(|detail| detail.summary.clone())
                {
                    self.open_roster(ctx, team);
                }
            }
            Action::PerformancePreview => {
                self.refresh_preset();
                self.performance_review = self.performance.as_ref().is_some_and(|status|
                    status.state == PresetState::On ||
                    (status.state == PresetState::Off && !status.changes.is_empty()));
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
                if self.area == Area::Performance {
                    self.performance_review = false;
                    self.status("ready");
                } else if self.filter_draft.take().is_some() {
                    self.status("ready");
                }
            }
            Action::SaveSigningPolicy if self.area == Area::Economy => {
                if let Some((min, max)) = self.read_wage_bounds(ctx) {
                    let policy = crate::signing_policy::SigningPolicy { min, max };
                    self.request(ctx, PendingKind::SigningPolicy { update: true },
                        Request::SetSigningPolicy(Some(policy)));
                }
            }
            Action::ClearSigningPolicy if self.area == Area::Economy => {
                self.request(ctx, PendingKind::SigningPolicy { update: true }, Request::SetSigningPolicy(None));
            }
            Action::Undo => self.request(ctx, PendingKind::Undo, Request::Undo),
            _ => {}
        }
    }

    fn open_roster(&mut self, ctx: &mut StableClient<'_>, team: RecordSummary) {
        self.sidebar_teams = ctx.team_ids().into_iter()
            .filter_map(|id| Some((id, ctx.team_name(id)?))).collect();
        self.sidebar_teams.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
        self.sidebar_page = self.sidebar_teams.iter().position(|(id, _)| *id == team.id)
            .unwrap_or(0) / (self.page_size - 1);
        self.show_roster(ctx, team.id, team.name);
    }

    fn show_roster(&mut self, ctx: &mut StableClient<'_>, id: RecordId, name: String) {
        self.roster_picker = false;
        self.roster_filter = Some((id, name));
        self.browser_cache.insert((self.area, self.kind), std::mem::take(&mut self.browse));
        let key = (Area::Players, RecordKind::Athlete);
        self.browse = self.browser_cache.remove(&key).unwrap_or_default();
        self.area = key.0;
        self.kind = key.1;
        self.browse.filters = BrowseFilters { team: Some(id), ..BrowseFilters::default() };
        self.browse.query.clear();
        self.browse.detail = None;
        self.browse.active_field = None;
        self.browse.selection.clear();
        self.browse.hidden_selected = 0;
        self.browse.active_saved_list = None;
        self.batch_scope = ScopeChoice::Current;
        self.filter_draft = None;
        set_input(ctx, "query", "");
        self.fill_active(ctx);
        self.list(ctx, 0);
    }

    fn save_columns(&mut self, ctx: &mut StableClient<'_>) {
        if let Some(mut workspace) = self.workspace.clone().filter(|_| ctx.save_can_write()) {
            workspace.hidden_columns.clone_from(&self.hidden_columns);
            self.write_workspace(ctx, workspace);
        }
        self.dirty = true;
    }

    fn selected_players(&self) -> Option<&Browser> {
        [Area::Players, Area::Search].into_iter()
            .filter_map(|area| self.browser_cache.get(&(area, RecordKind::Athlete)))
            .find(|browser| !browser.selection.is_empty())
    }

    fn roster_id(&self) -> Option<RecordId> {
        let team = self.roster_filter.as_ref().map(|(id, _)| *id);
        if self.area == Area::Economy {
            return team.or_else(|| self.browser_cache.get(&(Area::Teams, RecordKind::Team))?
                .detail.as_ref().map(|detail| detail.summary.id));
        }
        self.browse.filters.team.or_else(|| self.browse.detail.as_ref()?.summary.team_id)
            .or(team)
    }

    fn scope(&self, choice: ScopeChoice, wages: bool) -> Option<EditScope> {
        match choice {
            ScopeChoice::Current if !wages => {
                let id = self.browse.detail.as_ref()?.summary.id;
                Some(EditScope::Ids(vec![id]))
            }
            ScopeChoice::Selected => {
                let selected = if wages { &self.selected_players()?.selection }
                    else { &self.browse.selection };
                (!selected.is_empty()).then(|| EditScope::Ids(selected.iter().copied().collect()))
            }
            ScopeChoice::Roster if wages || self.kind != RecordKind::Team => {
                self.roster_id().map(EditScope::Roster)
            }
            _ => None,
        }
    }

    fn record_scope(&self) -> Option<EditScope> {
        self.scope(self.batch_scope, false)
    }

    fn cycle_scope(&mut self) {
        let wages = self.area == Area::Economy;
        let choices = if wages {
            [ScopeChoice::Career, ScopeChoice::Selected, ScopeChoice::Roster]
        } else {
            [ScopeChoice::Current, ScopeChoice::Selected, ScopeChoice::Roster]
        };
        let current = if wages { self.wage_scope } else { self.batch_scope };
        let index = choices.iter().position(|choice| *choice == current).unwrap_or(0);
        let choice = (1..=choices.len()).map(|step| choices[(index + step) % choices.len()])
            .find(|choice| *choice == ScopeChoice::Career || self.scope(*choice, wages).is_some());
        if let Some(choice) = choice {
            if wages { self.wage_scope = choice; } else { self.batch_scope = choice; }
            self.dirty = true;
        }
    }

    fn scoped_drafts<'a>(&'a self, scope: &'a EditScope) -> impl Iterator<Item = &'a Draft> {
        let kind = self.kind;
        let section = self.section();
        self.staged.iter().filter(move |draft| draft.in_scope(kind, section, scope))
    }

    fn preview_section(&mut self, ctx: &mut StableClient<'_>, action: SectionBatchAction) {
        if let Some(scope) = self.record_scope() {
            let section = self.section();
            let request = if section == Section::Mastery && (self.browse.mastery_subset != MasterySubset::All
                || !self.browse.checked_mastery.is_empty())
            {
                let keys: Vec<_> = if self.browse.checked_mastery.is_empty() {
                    self.section_fields().filter(|field| field.editable).map(|field| field.key.clone()).collect()
                } else {
                    self.browse.checked_mastery.iter().cloned().collect()
                };
                if keys.is_empty() {
                    self.status("no_batch_fields");
                    return;
                }
                Request::MasteryPreview { scope, keys, action }
            } else {
                Request::SectionPreview { kind: self.kind, scope, section, action }
            };
            self.request(ctx, PendingKind::Preview(PreviewKind::Section), request);
        } else {
            self.status("no_batch_scope");
        }
    }

    fn preview_transfer(&mut self, ctx: &mut StableClient<'_>) {
        let (Some(source), Some(destination)) =
            (&self.transfer_source, &self.transfer_destination)
        else { return };
        if source.kind == RecordKind::Staff {
            let request = Request::StaffMovePreview { staff: source.id, team: destination.id };
            self.request(ctx, PendingKind::Preview(PreviewKind::Transfer), request);
            return;
        }
        let raw = get_input(ctx, "transfer_fee");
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
        let athlete = source.id;
        let team = destination.id;
        let request = if fee == 0.0 {
            Request::TransferPreview { athlete, team }
        } else {
            Request::PaidTransferPreview { athlete, team, fee }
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
        let raw = forced_value.map_or_else(|| get_input(ctx, "value"), str::to_owned);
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
        let opposite = opposite_playstyle(&edit.key);
        self.staged.retain(|Draft { edit: item, .. }| {
            item.kind != edit.kind
                || item.id != edit.id
                || (item.key != edit.key && opposite != Some(item.key.as_str()))
        });
        if edit.before == edit.after {
            self.status("no_change");
        } else {
            self.staged.push(Draft { edit, section, team });
            self.status("staged");
        }
        self.fill_active(ctx);
    }

    fn read_wage_bounds(&mut self, ctx: &StableClient<'_>) -> Option<(Option<i64>, Option<i64>)> {
        let bounds = [get_input(ctx, "minimum"), get_input(ctx, "maximum")];
        let parse = |text: &str| -> Result<Option<i64>, ()> {
            if text.trim().is_empty() {
                return Ok(None);
            }
            text.trim()
                .parse::<i64>()
                .ok()
                .filter(|value| *value >= 0)
                .map(Some)
                .ok_or(())
        };
        let (Ok(min), Ok(max)) = (parse(&bounds[0]), parse(&bounds[1])) else {
            self.status("invalid_value");
            return None;
        };
        if (min.is_none() && max.is_none()) || min.zip(max).is_some_and(|(min, max)| min > max) {
            self.status("invalid_value");
            return None;
        }
        Some((min, max))
    }

    fn preview_wages(&mut self, ctx: &mut StableClient<'_>) {
        let Some((min, max)) = self.read_wage_bounds(ctx) else { return; };
        let scope = self.scope(self.wage_scope, true);
        if self.wage_scope != ScopeChoice::Career && scope.is_none() {
            self.status("no_batch_scope");
            return;
        }
        self.request(
            ctx,
            PendingKind::Preview(PreviewKind::Wages),
            Request::ScopedSalaryPreview { min, max, scope },
        );
    }

    fn draw(&mut self, ctx: &mut StableClient<'_>) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        let review = self.review.is_some();
        let filters = self.filter_draft.is_some();
        let wages = self.area == Area::Economy;
        let transfer = self.area == Area::Transfers;
        let perf = self.area == Area::Performance;
        let records = self.area.records();
        let browse = self.area.browse();
        let comparison = self.comparison_visible();
        let scope = self.record_scope();
        let scoped_drafts = scope.as_ref().is_some_and(|scope| self.scoped_drafts(scope).next().is_some());

        text(ctx, "title", t("title"));
        btn_text(ctx, "close", t("close"));
        visible(ctx, "resize", self.can_resize && !review && !filters && self.pending.is_none());
        btn_text(ctx, "resize", t(if self.compact { "expand_panel" } else { "restore_panel" }));
        let lang_kind = if self.locale_override.is_some() { "language" } else { "automatic" };
        btn_text(ctx, "locale", &format!("{} · {}", t(lang_kind), locale.native_name()));
        for (index, area) in AREAS.into_iter().enumerate() {
            let node = format!("route_{index}");
            btn_text(ctx, &node, t(area.label()));
            highlight(ctx, &node, area == self.area);
        }

        for (node, label) in [
            ("search", "search"), ("filter", "filters"), ("refresh", "refresh"),
            ("clear", "clear_selection"), ("select_page", "select_page"),
            ("preview", "preview"), ("cancel", "cancel"), ("apply", "apply"), ("undo", "undo"),
            ("stage", "stage"), ("bulk", "bulk_preview"), ("transfer", "transfer"),
            ("use_roster", "use_roster_filter"), ("change_source", "change_source"),
            ("max_all", "max_all"), ("set_all", "set_all"), ("reset_scope", "reset_scope"),
            ("apply_filters", "apply_filters"), ("reset_filters", "reset_filters"),
            ("performance_preview", "performance_preview"),
        ] {
            btn_text(ctx, node, t(label));
        }
        for node in ["prev", "fields_prev", "review_prev"] { btn_text(ctx, node, "‹"); }
        for node in ["next", "fields_next", "review_next"] { btn_text(ctx, node, "›"); }
        let status = match (self.status_key, self.status_message.as_str()) {
            (key, "") => t(key).to_owned(),
            ("success", count) => format!("{count} · {}", t("success")),
            (_, message) => message.to_owned(),
        };
        let pending_count = self.staged.len();
        let status = if pending_count > 0 && !review {
            format!("{} · {}    {status}", t("pending_changes"), pending_count)
        } else { status };
        text(ctx, "status", &status);
        visible(ctx, "browser_background", browse);
        visible(ctx, "browser_prompt", !browse);
        let prompt_key = if wages { "salary_intro" } else { "performance_intro" };
        text(ctx, "browser_prompt", t(prompt_key));
        visible(ctx, "refresh", !review && !filters && (browse || perf));
        visible(ctx, "undo", !review && !filters && (records || wages));
        visible(ctx, "cancel", review || filters || (perf && self.performance_review));
        visible(ctx, "apply", review);
        visible(ctx, "preview",
            !review && !filters && (wages || (records && !comparison && scoped_drafts) ||
                (transfer && self.transfer_source.is_some() && self.transfer_destination.is_some())));

        let show_list = browse && !filters && !review;
        visible(ctx, "browse_roster_teams", show_list && self.area == Area::Players);
        btn_text(ctx, "browse_roster_teams", t("choose_roster"));
        visible(ctx, "roster_picker_hint", show_list && self.roster_picker);
        text(ctx, "roster_picker_hint", t("choose_roster_hint"));
        self.draw_browser(ctx, show_list, records);
        self.draw_filters(ctx, browse && filters && !review);
        self.draw_record(ctx, records && !review && !comparison, scope.as_ref(), scoped_drafts, !filters);
        self.draw_comparison(ctx, comparison && !review && !filters);
        let return_to_search = records && self.area == Area::Search && self.kind != RecordKind::Team
            && !review && !filters && !comparison;
        visible(ctx, "show_comparison", return_to_search);
        btn_text(ctx, "show_comparison", t("comparison"));
        self.draw_transfers(ctx, transfer && !review);
        self.draw_economy(ctx, wages && !review);
        self.draw_performance(ctx, perf && !review);
        self.draw_review(ctx);

        if !review {
            let (header, hint) = if wages {
                (t("economy").to_owned(), t("weekly_salary").to_owned())
            } else if transfer {
                (t("transfers").to_owned(), t(if self.transfer_source.is_some() {
                    "transfer_pick_team"
                } else { "choose_transfer_source" }).to_owned())
            } else if perf {
                (t("performance").to_owned(), t("performance_intro").to_owned())
            } else if comparison {
                let hint = if self.kind == RecordKind::Athlete {
                    t("tag_search_hint")
                } else {
                    t("comparison_hint")
                };
                let filters = &self.browse.filters;
                let has_visible_filters = filters.team.is_some() || filters.region.is_some()
                    || filters.position.is_some() || filters.free_agents || filters.age_min.is_some()
                    || filters.age_max.is_some() || filters.potential_min.is_some() || filters.potential_max.is_some();
                (t("comparison").to_owned(), if has_visible_filters { String::new() } else { hint.to_owned() })
            } else if let Some(detail) = self.browse.detail.as_ref() {
                let hint = match self.section() {
                    Section::Traits if self.field_count() > 0 => t("trait_threshold").to_owned(),
                    Section::Languages => detail.communication.as_ref()
                        .and_then(|communication| communication.native_region)
                        .map_or_else(
                            || t("communication_native_unresolved").to_owned(),
                            |region| format!("{} · {}", t("communication_native"), region_label(locale, region)),
                        ),
                    _ => short(&detail.summary.subtitle, 34),
                };
                (short(&detail.summary.name, if return_to_search { 31 } else { 45 }), hint)
            } else {
                (t("no_selection").to_owned(), t("browse_intro").to_owned())
            };
            text(ctx, "detail_title", &header);
            text(ctx, "detail_hint", &hint);
        }
        self.dirty = false;
    }

    fn draw_browser(&self, ctx: &mut StableClient<'_>, shown: bool, allow_selection: bool) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        for name in ["query", "search", "filter", "list_page", "prev", "next", "filter_summary"] {
            visible(ctx, name, shown);
        }
        visible(ctx, "sort", shown && self.kind != RecordKind::Team);
        btn_text(ctx, "sort", &format!("{} · {}", t("sort"), t(sort_key(self.browse.sort))));
        visible(ctx, "selected_count", shown && allow_selection);
        visible(ctx, "select_page", shown && allow_selection && !self.browse.records.is_empty());
        visible(ctx, "clear", shown && allow_selection && !self.browse.selection.is_empty());
        for (kind, node, name) in [
            (RecordKind::Athlete, "search_players", "players"),
            (RecordKind::Staff, "search_staff", "staff"),
            (RecordKind::Team, "search_teams", "teams"),
        ] {
            visible(ctx, node, shown && self.area == Area::Search);
            btn_text(ctx, node, t(name));
            highlight(ctx, node, self.kind == kind);
        }
        let filters = &self.browse.filters;
        let mut tags = Vec::new();
        if let Some(team) = filters.team {
            let display = self.roster_filter.as_ref().filter(|(id, _)| *id == team)
                .map_or_else(|| format!("#{team}"), |(_, name)| name.clone());
            tags.push(display);
        }
        if let Some(region) = filters.region {
            tags.push(region_label(locale, region));
        }
        if let Some(position) = &filters.position {
            tags.push(locale.field_label(&format!("field.position.{position}")).into_owned());
        }
        if filters.free_agents {
            tags.push(t("free_agents").into());
        }
        if filters.age_min.is_some() || filters.age_max.is_some()
            || filters.potential_min.is_some() || filters.potential_max.is_some() {
            for (label, amount) in [
                ("age_min", filters.age_min), ("age_max", filters.age_max),
                ("potential_min", filters.potential_min), ("potential_max", filters.potential_max),
            ] {
                if let Some(amount) = amount {
                    tags.push(format!("{} {amount}", t(label)));
                }
            }
        }
        visible(ctx, "filter_summary", shown && self.area != Area::Search && !tags.is_empty());
        text(ctx, "filter_summary", &short(&tags.join(" · "), 38));
        visible(ctx, "scout_filters", shown && self.comparison_visible() && !tags.is_empty());
        text(ctx, "scout_filters", &tags.join(" · "));
        text(ctx, "list_page", &format!("{} {} / {} · {}",
            t("page"), self.browse.page + 1, self.browse.pages.max(1),
            locale.format_integer(self.browse.total as i64)));
        let selected = format!("{} · {}", t("selected"),
            locale.format_integer(self.browse.selection.len() as i64));
        let selection = if self.browse.hidden_selected == 0 {
            selected
        } else {
            format!("{selected} · {} {}", self.browse.hidden_selected, t("hidden_selected"))
        };
        text(ctx, "selected_count", &selection);

        let current = if self.area == Area::Transfers {
            self.transfer_destination.as_ref()
        } else {
            self.browse.detail.as_ref().map(|detail| &detail.summary)
        };
        let combined = shown && self.area == Area::Players && filters.team.is_some() && !self.sidebar_teams.is_empty();
        let team_rows = self.page_size - 1;
        for (key, caption) in [("team_prev", "‹"), ("team_next", "›")] {
            visible(ctx, key, combined && self.sidebar_teams.len() > team_rows);
            btn_text(ctx, key, caption);
        }
        for row in 0..self.page_size {
            let team_node = format!("sidebar_team_{row}");
            let team = self.sidebar_teams.get(self.sidebar_page * team_rows + row)
                .filter(|_| combined && row < team_rows);
            visible(ctx, &team_node, team.is_some());
            if let Some((id, name)) = team {
                btn_text(ctx, &team_node, &short(name, 17));
                highlight(ctx, &team_node, filters.team == Some(*id));
            }
            let record_path = format!("record_{row}");
            let select_path = format!("select_{row}");
            let record = self.browse.records.get(row).filter(|_| shown && !self.comparison_visible());
            visible(ctx, &record_path, record.is_some());
            visible(ctx, &select_path, record.is_some() && allow_selection);
            if let Some(record) = record {
                let mark = if current.is_some_and(|selected| selected.id == record.id) { "› " } else { "" };
                let metric = match self.browse.sort {
                    BrowseSort::Name if record.free_agent => Some(t("free_agents").to_owned()),
                    BrowseSort::Name => (!record.subtitle.is_empty()).then(|| record.subtitle.clone()),
                    BrowseSort::Rating => record.rating.map(|value| locale.format_decimal(value)),
                    BrowseSort::Potential => record.potential.map(|value| locale.format_integer(value)),
                    BrowseSort::Salary => record.salary.map(|value| locale.format_decimal(value)),
                    BrowseSort::ContractEnd => record.contract_end.as_deref().map(|raw|
                        locale.format_date(date_only(raw)).into_owned()),
                };
                let caption = metric.map_or_else(
                    || format!("{mark}{}", short(&record.name, 28)),
                    |metric| format!("{mark}{} · {}", short(&record.name, 20), short(&metric, 16)),
                );
                let (bounds, label_width) = if combined {
                    ("x: 182px; width: 122px;", "width: 110px;")
                } else {
                    ("x: 39px; width: 265px;", "width: 253px;")
                };
                ctx.ui_set_properties(&path(&record_path), bounds);
                ctx.ui_set_properties(&path(&format!("{record_path}.caption")), label_width);
                btn_text(ctx, &record_path, if combined { &record.name } else { &caption });
                highlight(ctx, &record_path, !mark.is_empty());
                btn_text(ctx, &select_path, if self.browse.selection.contains(&record.id) { "✓" } else { "+" });
            }
        }
    }

    fn draw_comparison(&self, ctx: &mut StableClient<'_>, shown: bool) {
        let locale = self.locale;
        visible(ctx, "comparison_name", shown);
        let heading = |key, sort| {
            let suffix = if sort == Some(self.browse.sort) {
                if matches!(self.browse.sort, BrowseSort::Name) { " ↑" } else { " ↓" }
            } else { "" };
            format!("{}{suffix}", locale.text(key))
        };
        btn_text(ctx, "comparison_name", &heading("sort_name", Some(BrowseSort::Name)));
        visible(ctx, "columns_caption", shown);
        text(ctx, "columns_caption", locale.text("scout_columns"));
        visible(ctx, "reset_columns", shown && !self.hidden_columns.is_empty());
        btn_text(ctx, "reset_columns", locale.text("reset_columns"));
        let step = self.panel_width.saturating_sub(1060) / (COMPARISON_COLUMNS.len() + 1);
        let mut x = 515 + step;
        for (column, (key, width, sort)) in COMPARISON_COLUMNS.iter().enumerate() {
            let toggle = format!("column_{column}");
            let enabled = !self.hidden_columns.contains(*key);
            visible(ctx, &toggle, shown);
            if shown {
                btn_text(ctx, &toggle, &format!("{}  {}", if enabled { "✓" } else { "○" }, locale.text(key)));
                highlight(ctx, &toggle, enabled);
            }
            let name = format!("comparison_header_{column}");
            visible(ctx, &name, shown && enabled);
            if shown && enabled {
                let position = format!("x: {x}px;");
                ctx.ui_set_properties(&path(&name), &position);
                for row in 0..self.browse.records.len().min(self.page_size) {
                    let node = format!("comparison_cell_{row}_{column}");
                    ctx.ui_set_properties(&path(&node), &position);
                }
                x += width + step;
            }
            if sort.is_some() {
                btn_text(ctx, &name, &heading(key, *sort));
                highlight(ctx, &name, *sort == Some(self.browse.sort));
            } else {
                text(ctx, &name, locale.text(key));
            }
        }
        for row in 0..self.page_size {
            let record = self.browse.records.get(row).filter(|_| shown);
            let name = format!("comparison_record_{row}");
            let select = format!("comparison_select_{row}");
            visible(ctx, &name, record.is_some());
            visible(ctx, &select, record.is_some());
            for column in 0..COMPARISON_COLUMNS.len() {
                visible(ctx, &format!("comparison_cell_{row}_{column}"), record.is_some()
                    && !self.hidden_columns.contains(COMPARISON_COLUMNS[column].0));
            }
            if let Some(record) = record {
                let tag = self.workspace.as_ref().and_then(|workspace| workspace.tags.get(&record.id))
                    .filter(|_| self.kind == RecordKind::Athlete);
                let caption = tag.map_or_else(
                    || short(&record.name, 15),
                    |tag| format!("{} · {}", short(&record.name, 8), short(tag, 6)),
                );
                btn_text(ctx, &name, &caption);
                btn_text(ctx, &select, if self.browse.selection.contains(&record.id) { "✓" } else { "+" });
                let team = if record.free_agent { locale.text("free_agents") } else { &record.subtitle };
                let cells = [
                    (!team.is_empty()).then(|| short(team, 13)),
                    (!record.positions.is_empty()).then(|| {
                        let names: Vec<_> = record.positions.iter().take(2).map(|position| {
                            locale.field_label(&format!("field.position.{position}")).into_owned()
                        }).collect();
                        names.join(" / ")
                    }),
                    record.age.map(|value| locale.format_integer(value)),
                    record.rating.map(|value| locale.format_decimal(value)),
                    record.potential.map(|value| locale.format_integer(value)),
                    record.salary.map(|value| locale.format_decimal(value)),
                    record.contract_end.as_deref().map(|raw| locale.format_date(date_only(raw)).into_owned()),
                ];
                for (column, value) in cells.iter().enumerate() {
                    text(ctx, &format!("comparison_cell_{row}_{column}"), value.as_deref().unwrap_or("—"));
                }
            }
        }
        let lists = shown && self.kind == RecordKind::Athlete;
        let workspace = self.workspace.as_ref().filter(|_| lists);
        let selected = self.selected_list.as_ref().filter(|name| workspace.is_some_and(|w| w.lists.contains_key(*name)));
        let writable = workspace.is_some() && ctx.save_can_write();
        visible(ctx, "saved_lists", lists);
        let lists_label = self.browse.active_saved_list.as_ref().map_or_else(
            || locale.text("saved_lists").to_owned(),
            |name| format!("{} · {}", locale.text("saved_lists"), short(name, 26)),
        );
        text(ctx, "saved_lists", &lists_label);
        for (name, key, visible_now) in [
            ("choose_list", "choose_list", workspace.is_some_and(|w| !w.lists.is_empty())),
            ("use_list", "load_list", selected.is_some()),
            ("clear_list_filter", "clear_list_filter", lists && self.browse.active_saved_list.is_some()),
            ("delete_list", "delete_list", writable && selected.is_some()),
            ("save_list", "save_list", writable),
        ] {
            visible(ctx, name, visible_now);
            let caption = if name == "choose_list" {
                selected.map_or_else(|| locale.text(key).to_owned(), |name| format!("{} ▾", short(name, 22)))
            } else { locale.text(key).to_owned() };
            btn_text(ctx, name, &caption);
        }
        visible(ctx, "list_name", writable);
        visible(ctx, "list_name_label", writable);
        text(ctx, "list_name_label", locale.text("list_name"));
    }

    fn draw_filters(&self, ctx: &mut StableClient<'_>, shown: bool) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        let athlete = self.kind == RecordKind::Athlete;
        let team = self.kind == RecordKind::Team;
        for (node, label, supported) in [
            ("filter_team", "team_id", !team), ("filter_region", "region_id", true),
            ("filter_age_min", "age_min", !team), ("filter_age_max", "age_max", !team),
            ("filter_potential_min", "potential_min", athlete),
            ("filter_potential_max", "potential_max", athlete),
        ] {
            let label_node = format!("{node}_label");
            visible(ctx, node, shown && supported);
            visible(ctx, &label_node, shown && supported);
            text(ctx, &label_node, t(label));
        }
        for name in ["filter_heading", "apply_filters", "reset_filters"] { visible(ctx, name, shown); }
        for name in ["filter_position", "filter_free"] { visible(ctx, name, shown && athlete); }
        text(ctx, "filter_heading", t("advanced_filters"));
        if let Some(draft) = self.filter_draft.as_ref() {
            let position = draft.position.as_ref().map_or_else(
                || t("all_positions").to_owned(),
                |position| locale.field_label(&format!("field.position.{position}")).into_owned(),
            );
            btn_text(ctx, "filter_position", &format!("{} · {position}", t("position")));
            btn_text(ctx, "filter_free", &format!("{} · {}", t("free_agents"),
                t(if draft.free_agents { "enabled" } else { "disabled" })));
        }
    }

    fn draw_record(
        &self,
        ctx: &mut StableClient<'_>,
        shown: bool,
        scope: Option<&EditScope>,
        scoped_drafts: bool,
        allow_actions: bool,
    ) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        let has_detail = shown && self.browse.detail.is_some();
        let section = self.section();
        let active = self.active().filter(|_| has_detail);
        let editable = active.is_some_and(|field| field.editable) && allow_actions;
        let choice = editable && active.is_some_and(|field| crate::records::field_options(&field.key).is_some());
        let mastery = has_detail && section == Section::Mastery;
        let checked = mastery && !self.browse.checked_mastery.is_empty();
        let batch = has_detail && allow_actions && scope.is_some() && matches!(
            section, Section::Stats | Section::Mastery | Section::Staff | Section::Team);
        let bulk = editable && !self.browse.selection.is_empty()
            && active.is_some_and(|field| field.value.is_number());
        let fields = if has_detail { self.field_count() } else { 0 };
        for index in 0..SECTION_TABS {
            let node = format!("section_{index}");
            let candidate = self.sections().get(index).filter(|_| has_detail);
            visible(ctx, &node, candidate.is_some());
            if let Some(candidate) = candidate {
                btn_text(ctx, &node, t(section_tab_key(*candidate)));
                highlight(ctx, &node, section == *candidate);
            }
        }
        for node in ["fields_prev", "fields_next", "field_page"] {
            visible(ctx, node, has_detail && fields > FIELD_ROWS);
        }
        visible(ctx, "value", editable && !choice);
        visible(ctx, "current", active.is_some());
        visible(ctx, "proposed", editable);
        for node in ["batch_value", "batch_value_label", "set_all"] { visible(ctx, node, batch && fields > 0); }
        btn_text(ctx, "set_all", t(if section == Section::Team { "set_budgets" }
            else if checked { "mastery_set_checked" } else { "set_all" }));
        visible(ctx, "adjust_all", batch && fields > 0 && section != Section::Team);
        btn_text(ctx, "adjust_all", t("adjust_by"));
        visible(ctx, "max_all", batch && fields > 0 && section != Section::Team);
        btn_text(ctx, "max_all", t(if checked { "mastery_max_checked" } else if section == Section::Stats { "max_attributes" } else { "max_all" }));
        visible(ctx, "mastery_subset", mastery);
        btn_text(ctx, "mastery_subset", t(self.browse.mastery_subset.label()));
        visible(ctx, "mastery_clear", checked && allow_actions);
        btn_text(ctx, "mastery_clear", &format!("{} · {}", t("mastery_clear_checks"), self.browse.checked_mastery.len()));
        visible(ctx, "scope", has_detail && allow_actions && section != Section::Averages);
        if has_detail {
            btn_text(ctx, "scope", &scope_label(locale, self.batch_scope, scope));
        }
        visible(ctx, "reset_scope", has_detail && allow_actions && scoped_drafts);
        visible(ctx, "stage", editable && !choice);
        visible(ctx, "next_field_choice", choice);
        btn_text(ctx, "next_field_choice", t("field_choice_next"));
        visible(ctx, "bulk", bulk && !matches!(section, Section::Traits | Section::Languages));
        visible(ctx, "release_contract", has_detail && allow_actions && section == Section::Contracts
            && self.browse.detail.as_ref().is_some_and(|detail| detail.summary.team_id.is_some()));
        btn_text(ctx, "release_contract", t("release_contract"));
        visible(ctx, "transfer", has_detail && allow_actions && !mastery && (self.kind == RecordKind::Athlete || (self.kind == RecordKind::Staff && self.browse.detail.as_ref().is_some_and(|detail| detail.summary.team_id.is_some()))));
        visible(ctx, "use_roster", has_detail && allow_actions && self.kind == RecordKind::Team);
        visible(ctx, "trait_axis", has_detail && section == Section::Traits && fields > 0);
        visible(ctx, "empty_fields", has_detail && fields == 0);
        text(ctx, "trait_axis", t("playstyle_axis"));
        let free_agent = self.browse.detail.as_ref().is_some_and(|detail| detail.summary.free_agent);
        text(ctx, "empty_fields", t(if section == Section::Contracts && free_agent {
            "no_contract"
        } else { "no_section_fields" }));
        text(ctx, "batch_value_label", t("batch_value"));
        text(ctx, "field_page", &format!("{} {} / {}", t("page"),
            self.browse.field_page + 1, fields.div_ceil(FIELD_ROWS).max(1)));

        let trait_value = active.filter(|field| editable && field.section == Section::Traits)
            .and_then(|field| self.staged_value(field).unwrap_or_else(|| field.value.clone()).as_i64());
        visible(ctx, "trait_toggle", trait_value.is_some());
        visible(ctx, "trait_clear", trait_value.is_some_and(|value| value > 0));
        btn_text(ctx, "trait_clear", t("remove_trait"));
        if let Some(value) = trait_value {
            btn_text(ctx, "trait_toggle", t(if trait_active(value) { "deactivate_trait" } else { "activate_trait" }));
        }
        let communication_value = active.filter(|field| editable && field.section == Section::Languages)
            .map(|field| self.staged_value(field).unwrap_or_else(|| field.value.clone()));
        visible(ctx, "communication_toggle", communication_value.is_some());
        visible(ctx, "communication_max", communication_value.is_some());
        btn_text(ctx, "communication_max", t("communication_max_selected"));
        if let Some(value) = communication_value {
            btn_text(ctx, "communication_toggle", t(if value.is_null() { "communication_add_region" }
                else { "communication_remove_region" }));
        }

        let show_summary = has_detail && self.kind == RecordKind::Athlete && section == Section::Stats;
        for (i, group) in SUMMARY_SECTIONS.iter().enumerate() {
            let heading = format!("summary_heading_{i}");
            let node = format!("summary_value_{i}");
            visible(ctx, &heading, show_summary);
            visible(ctx, &node, show_summary);
            if let Some(detail) = self.browse.detail.as_ref().filter(|_| show_summary) {
                text(ctx, &heading, t(group.key()));
                let values: Vec<String> = detail.fields.iter()
                    .filter(|field| field.section == *group && !field.value.is_null())
                    .filter(|field| *group != Section::Contracts || matches!(field.key.as_str(), crate::records::WAGE_KEY | "contract.end_date"))
                    .filter(|field| *group != Section::Languages || field.value.as_i64().unwrap_or_default() > 0)
                    .take(3)
                    .map(|field| format!("{} {}", locale.field_label(&field.label), display_field(locale, &field.key, &field.value)))
                    .collect();
                let summary = if values.is_empty() && *group == Section::Contracts {
                    t("no_contract").to_owned()
                } else { values.join(" · ") };
                text(ctx, &node, &summary);
            }
        }

        let tags = has_detail && section == Section::Stats && self.kind == RecordKind::Athlete;
        let tag_writable = tags && allow_actions && self.workspace.is_some() && ctx.save_can_write();
        visible(ctx, "tag_label", tag_writable);
        visible(ctx, "tag_input", tag_writable);
        visible(ctx, "save_tag", tag_writable);
        visible(ctx, "clear_tag", tag_writable && self.current_tag().is_some());
        text(ctx, "tag_label", t("player_tag"));
        btn_text(ctx, "save_tag", t("save_tag"));
        btn_text(ctx, "clear_tag", t("clear_tag"));

        for row in 0..FIELD_ROWS {
            let standard_node = format!("field_{row}");
            let mastery_node = format!("mastery_field_{row}");
            let mastery_check = format!("mastery_check_{row}");
            for (column, key) in ["field_heading", "current", "proposed"].into_iter().enumerate() {
                if row == 0 || row == 6 {
                    let header = format!("field_header_{}_{}", row / 6, column);
                    visible(ctx, &header, has_detail && !mastery && fields > row);
                    text(ctx, &header, t(key));
                }
            }
            let field = has_detail.then(|| self.field_at(row)).flatten();
            visible(ctx, &standard_node, field.is_some() && !mastery);
            visible(ctx, &mastery_node, field.is_some() && mastery);
            visible(ctx, &mastery_check, mastery && allow_actions && field.is_some_and(|field| field.editable));
            if let Some(field) = field {
                let marker = if self.browse.active_field.as_deref() == Some(field.key.as_str()) { "› " } else { "" };
                let label = locale.field_label(&field.label);
                let mut value = display_field(locale, &field.key, &field.value);
                if field.section == Section::Traits {
                    if let Some(points) = field.value.as_i64() {
                        value = format!("{value} · {}", t(if trait_active(points) { "active" } else { "inactive" }));
                    }
                }
                let proposal = self.staged_value(field)
                    .map(|value| display_field(locale, &field.key, &value));
                if mastery {
                    let shown = proposal.as_ref().map_or(value.clone(), |next| format!("{value} → {next}"));
                    btn_text(ctx, &mastery_node, &format!("{marker}{label} · {shown}"));
                } else {
                    btn_text(ctx, &standard_node, &short(&label, 29));
                    text(ctx, &format!("{standard_node}.current"), &value);
                    text(ctx, &format!("{standard_node}.pending"), proposal.as_deref().unwrap_or("—"));
                    highlight(ctx, &standard_node, !marker.is_empty());
                }
                if mastery {
                    btn_text(ctx, &mastery_check, if self.browse.checked_mastery.contains(&field.key) { "✓" } else { "+" });
                }
            }
        }
        let selected_region = active.and_then(|field| {
            let id = crate::communication::region_for_key(&field.key)?;
            let communication = self.browse.detail.as_ref()?.communication.as_ref()?;
            let region = communication.regions.iter().find(|region| region.id == id);
            let state = if communication.native_region == Some(id) {
                "communication_native"
            } else if region.is_some_and(|region| region.learned) {
                "communication_language_learned"
            } else {
                "communication_language_available"
            };
            Some((state, region.and_then(|region| region.pending_xp)))
        });
        visible(ctx, "communication_region_state", selected_region.is_some());
        if let Some((state, _)) = selected_region {
            text(ctx, "communication_region_state", t(state));
        }
        if let Some(field) = active {
            let current_label = if field.section == Section::Languages { "communication_proficiency" }
                else { "current" };
            text(ctx, "current", &format!("{} · {}", t(current_label),
                short(&display_field(locale, &field.key, &field.value), 28)));
            let pending_xp = selected_region.and_then(|(_, xp)| xp);
            let proposal = match (field.section, field.min, field.max) {
                (Section::Languages, _, _) => format!("{} · {}", t("communication_pending_xp"),
                    pending_xp.map_or_else(|| "—".into(), |xp| locale.format_integer(xp))),
                _ if choice => self.staged_value(field).map_or_else(String::new, |value| {
                    format!("{} · {}", t("proposed"), display_field(locale, &field.key, &value))
                }),
                _ if optional_bonus(&field.key) => t("contract_bonus_amount").to_owned(),
                (_, Some(min), Some(max)) => format!("{} · {min}–{max}", t("proposed")),
                _ if is_contract_date(&field.key) && editable => t("date_input_hint").to_owned(),
                _ => t("proposed").to_owned(),
            };
            text(ctx, "proposed", &proposal);
        }
    }

    fn draw_transfers(&self, ctx: &mut StableClient<'_>, shown: bool) {
        let t = |key| self.locale.text(key);
        for name in ["transfer_source", "transfer_destination"] {
            visible(ctx, name, shown);
        }
        visible(ctx, "change_source", shown && self.transfer_source.is_some());
        let staff_move = self.transfer_source.as_ref().is_some_and(|record| record.kind == RecordKind::Staff);
        for key in ["accept_offer", "clear_cooldown", "limit_offer_wage"] {
            visible(ctx, key, shown && !staff_move && self.transfer_source.is_some());
            btn_text(ctx, key, t(key));
        }
        let fee_shown = shown && !staff_move && self.transfer_source.as_ref().is_some_and(|record| !record.free_agent);
        visible(ctx, "fee_label", fee_shown);
        visible(ctx, "transfer_fee", fee_shown);
        visible(ctx, "transfer_note", shown && self.transfer_source.is_some());
        let source = self.transfer_source.as_ref().map_or("—", |record| record.name.as_str());
        let target = self.transfer_destination.as_ref().map_or("—", |record| record.name.as_str());
        text(ctx, "transfer_source", &format!("{} · {}", t(if staff_move { "staff" } else { "source_player" }), source));
        text(ctx, "transfer_destination", &format!("{} · {}", t("destination_team"), target));
        text(ctx, "fee_label", t("field.contract.transfer_fee"));
        text(ctx, "transfer_note", t(if staff_move { "staff_move_note" } else if fee_shown { "transfer_fee_note" } else { "transfer_fair_salary" }));
    }

    fn draw_economy(&self, ctx: &mut StableClient<'_>, shown: bool) {
        let t = |key| self.locale.text(key);
        for name in ["min_label", "minimum", "max_label", "maximum", "wage_intro", "wage_limit", "wage_scope"] {
            visible(ctx, name, shown);
        }
        visible(ctx, "economy_scope", shown);
        btn_text(ctx, "economy_scope", &scope_label(self.locale, self.wage_scope,
            self.scope(self.wage_scope, true).as_ref()));
        text(ctx, "wage_scope", t("salary_scope"));
        text(ctx, "min_label", t("minimum"));
        text(ctx, "max_label", t("maximum"));
        text(ctx, "wage_intro", t("salary_intro"));
        text(ctx, "wage_limit", t("negotiation_limits_unavailable"));
        visible(ctx, "signing_policy_status", shown);
        visible(ctx, "signing_policy_help", shown);
        visible(ctx, "save_signing_policy", shown && self.pending.is_none());
        visible(ctx, "clear_signing_policy", shown && self.signing_policy.is_some() && self.pending.is_none());
        btn_text(ctx, "save_signing_policy", t("save_signing_policy"));
        btn_text(ctx, "clear_signing_policy", t("clear_signing_policy"));
        text(ctx, "signing_policy_help", t("signing_policy_help"));
        let limit = |value: Option<i64>| value.map_or_else(|| "—".into(), |value| self.locale.format_integer(value));
        let caption = match self.signing_policy {
            Some(policy) => format!("{}  ·  {} {}  /  {} {}", t("signing_policy"),
                t("minimum"), limit(policy.min), t("maximum"), limit(policy.max)),
            None => format!("{}  ·  {}", t("signing_policy"), t("disabled")),
        };
        text(ctx, "signing_policy_status", &caption);
    }

    fn draw_performance(&self, ctx: &mut StableClient<'_>, shown: bool) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        let status = self.performance.as_ref().filter(|_| shown);
        let allowed = status.is_some_and(|status| status.state == PresetState::On ||
            (status.state == PresetState::Off && !status.changes.is_empty()));
        visible(ctx, "perf_state", shown);
        visible(ctx, "perf_note", shown);
        visible(ctx, "performance_preview", allowed && !self.performance_review);
        visible(ctx, "performance_apply", allowed && self.performance_review);
        let state = status.map_or("perf_unavailable", |status| match status.state {
            PresetState::Off => "performance_off",
            PresetState::On => "performance_on",
            PresetState::PendingEnable => "performance_pending_enable",
            PresetState::PendingRestore => "performance_pending_restore",
        });
        text(ctx, "perf_state", t(state));
        if let Some(status) = status {
            let key = if status.state == PresetState::On { "performance_restore" }
                else { "performance_enable" };
            btn_text(ctx, "performance_apply", t(key));
            let note = if let Some(error) = status.last_error {
                t(error.message_key()).to_owned()
            } else if status.preserved > 0 {
                format!("{} · {}", t("performance_preserved"), status.preserved)
            } else {
                t("performance_restart").to_owned()
            };
            text(ctx, "perf_note", &note);
        } else {
            text(ctx, "perf_note", "");
        }
        for index in 0..5 {
            let node = format!("perf_change_{index}");
            let change = status.filter(|_| self.performance_review)
                .and_then(|status| status.changes.get(index));
            visible(ctx, &node, change.is_some());
            if let Some(change) = change {
                text(ctx, &node, &format!("{} · {} → {}", t(change.field.label_key()),
                    display_preset(locale, change.field, &change.before), display_preset(locale, change.field, &change.after)));
            }
        }
    }

    fn draw_review(&self, ctx: &mut StableClient<'_>) {
        let locale = self.locale;
        let t = |key| locale.text(key);
        let review = self.review.as_ref();
        for name in ["review_page", "review_prev", "review_next"] { visible(ctx, name, review.is_some()); }
        if let Some(review) = review {
            text(ctx, "detail_title", t("review_changes"));
            text(ctx, "detail_hint", &format!("{} · {}    {} · {}",
                t("reviewed_records"), locale.format_integer(review.affected as i64),
                t("reviewed_changes"), locale.format_integer(review.total as i64)));
            text(ctx, "review_page", &format!("{} {} / {}", t("page"), review.page + 1, review.pages.max(1)));
        }
        for row in 0..PREVIEW_PAGE_SIZE {
            let change = review.and_then(|review| review.changes.get(row));
            let node = format!("change_{row}");
            visible(ctx, &node, change.is_some());
            if let Some(change) = change {
                let label = locale.field_label(&change.label);
                let summary = if change.before.is_null() && change.after.is_null() {
                    label.into_owned()
                } else {
                    let old = display_field(locale, &change.label, &change.before);
                    let proposed = if change.label == "release_contract" {
                        locale.text("no_contract").to_owned()
                    } else {
                        display_field(locale, &change.label, &change.after)
                    };
                    format!("{} · {label}   {old} → {proposed}", change.name)
                };
                text(ctx, &node, &short(&summary, 81));
            }
        }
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
        Some(EditScope::Ids(ids)) if choice == ScopeChoice::Selected => format!("{name} · {}", ids.len()),
        Some(EditScope::Roster(team)) => format!("{name} · #{team}"),
        _ => name.to_owned(),
    }
}

fn region_label(locale: Locale, region: RecordId) -> String {
    locale.field_label(&format!("field.language.{region}")).into_owned()
}

fn read_filters(ctx: &StableClient<'_>, draft: &BrowseFilters) -> Result<BrowseFilters, ()> {
    fn optional<T: std::str::FromStr>(ctx: &StableClient<'_>, node: &str) -> Result<Option<T>, ()> {
        let text = get_input(ctx, node);
        if text.trim().is_empty() {
            return Ok(None);
        }
        text.trim().parse().map(Some).map_err(|_| ())
    }
    let filters = BrowseFilters {
        team: optional(ctx, "filter_team")?,
        region: optional(ctx, "filter_region")?,
        age_min: optional(ctx, "filter_age_min")?,
        age_max: optional(ctx, "filter_age_max")?,
        potential_min: optional(ctx, "filter_potential_min")?,
        potential_max: optional(ctx, "filter_potential_max")?,
        ..draft.clone()
    };
    let invalid = |min: Option<i64>, max: Option<i64>| {
        min.zip(max).is_some_and(|(min, max)| min > max)
            || min.is_some_and(|value| value < 0)
            || max.is_some_and(|value| value < 0)
    };
    if invalid(filters.age_min, filters.age_max) || invalid(filters.potential_min, filters.potential_max) {
        return Err(());
    }
    Ok(filters)
}

fn date_only(value: &str) -> &str {
    crate::economy::contract_date_only(value).unwrap_or(value)
}

fn is_contract_date(key: &str) -> bool {
    matches!(key.strip_prefix("field.").unwrap_or(key), "contract.start_date" | "contract.end_date")
}

fn field_input_value(field: &Field, value: &Value) -> String {
    if is_contract_date(&field.key) {
        if let Some(raw) = value.as_str() { return date_only(raw).to_owned(); }
    }
    if value.is_null() { String::new() } else { input_value(value) }
}

fn display_field(locale: Locale, key: &str, value: &Value) -> String {
    if is_contract_date(key) {
        if let Some(raw) = value.as_str() { return locale.format_date(date_only(raw)).into_owned(); }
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
        Value::Null if field.section == Section::Languages || crate::economy::BonusClause::for_key(&field.key).is_some() => {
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

fn short(value: &str, n: usize) -> String {
    let mut characters = value.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut clipped: String = characters.by_ref().take(n).collect();
    if characters.next().is_some() {
        clipped.push('…');
    }
    clipped
}

fn path(name: &str) -> String {
    format!("{PANEL}.{name}")
}

fn text(ctx: &mut StableClient<'_>, name: &str, value: &str) {
    ctx.ui_set_text(&path(name), value);
}

fn btn_text(ctx: &mut StableClient<'_>, name: &str, value: &str) {
    text(ctx, &format!("{name}.caption"), value);
}

fn visible(ctx: &mut StableClient<'_>, name: &str, visible: bool) {
    ctx.ui_set_visible(&path(name), visible);
}

fn highlight(ctx: &mut StableClient<'_>, name: &str, selected: bool) {
    let source = if selected {
        "btn: { color: #52c6b5ff; back_color: #23403fff; }"
    } else {
        "btn: { color: #303a4aff; back_color: #171e2aff; }"
    };
    ctx.ui_set_properties(&path(name), source);
}

fn get_input(ctx: &StableClient<'_>, name: &str) -> String {
    ctx.ui_text_edit_text(&path(name)).unwrap_or_default()
}

fn set_input(ctx: &mut StableClient<'_>, name: &str, value: &str) {
    ctx.ui_set_text_edit_text(&path(name), value);
}

pub(crate) fn label(
    source: &mut String,
    name: &str,
    rect: (usize, usize, usize, usize),
    size: usize,
    color: &str,
    center: bool,
) {
    let (x, y, w, h) = rect;
    let align = if center { "Center" } else { "Left" };
    let _ = write!(
        source,
        "#{}:label {{ x: {x}px; y: {y}px; width: {w}px; height: {h}px; text: \"\"; font: \"{EDITOR_FONT}\"; size: {size}; color: {color}; align_x: {align}; align_y: Center; line_height: {}; ignore_event: true; }}",
        name,
        size + 2
    );
}

pub(crate) fn button(source: &mut String, name: &str, rect: (usize, usize, usize, usize), primary: bool) {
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
    let field_row = name.strip_prefix("field_").is_some_and(|suffix| suffix.parse::<usize>().is_ok());
    let row_label = field_row || name.starts_with("record_") || name.starts_with("comparison_record_")
        || name.starts_with("mastery_field_");
    let caption_width = if field_row { w - 2 * (w / 5) } else { w };
    label(source, "caption", (8, 0, caption_width.saturating_sub(12), h),
        if row_label || w < 115 { 15 } else { 16 }, "#edf1f6ff", !row_label);
    source.push('}');
}

fn input(source: &mut String, name: &str, rect: (usize, usize, usize, usize)) {
    let (x, y, w, h) = rect;
    let _ = write!(
        source,
        "#{}:text_edit {{ @\"asset/base/style/main#text_edit\"; x: {x}px; y: {y}px; width: {w}px; height: {h}px; font: \"{EDITOR_FONT}\"; size: 17; align_y: Center; padding: {{ left: 10px; right: 10px; }} }}",
        name
    );
}

fn slab(
    source: &mut String,
    name: &str,
    rect: (usize, usize, usize, usize),
    color: &str,
    radius: usize,
) {
    let (x, y, w, h) = rect;
    let _ = write!(
        source,
        "#{}:color {{ x: {x}px; y: {y}px; width: {w}px; height: {h}px; color: {color}; rounding: Uniform {{ rounding: {radius}; }} ignore_event: true; }}",
        name
    );
}

fn layout(width: usize, height: usize, page_size: usize) -> String {
    let mut source = String::from(
        r#"
tfm2_game_editor:empty {
    width: 100%;
    height: 100%;
    visible: false;
    #shade:color_icon_button {
        width: 100%;
        height: 100%;
        btn: { color: #090c16ba; }
    }
    #panel:color {
        width: 1060px;
        height: 692px;
        anchor_x: 0.5;
        anchor_y: 0.5;
        pivot_x: 0.5;
        pivot_y: 0.5;
        color: #121722ff;
        rounding: Uniform { rounding: 18; }
"#,
    );
    source = source.replace("width: 1060px;", &format!("width: {width}px;"));
    source = source.replace("height: 692px;", &format!("height: {height}px;"));
    let extra = width - 1060;
    let vertical = height - 692;
    let text_color = "#ecf2f8ff";
    let muted = "#b0c1d1ff";
    slab(&mut source, "rule", (24, 99, 1012 + extra, 2), "#354252ff", 1);
    slab(&mut source, "browser_background", (24, 112, 334, 522 + vertical), "#171e2aff", 12);
    slab(&mut source, "detail_background", (374, 112, 662 + extra, 522 + vertical), "#1a2230ff", 12);
    label(&mut source, "title", (24, 12, 410, 38), 27, text_color, false);
    button(&mut source, "resize", (694 + extra, 15, 132, 32), false);
    button(&mut source, "locale", (832 + extra, 15, 144, 32), false);
    button(&mut source, "close", (982 + extra, 15, 55, 32), false);
    for index in 0..AREAS.len() {
        button(&mut source, &format!("route_{index}"), (24 + index * 132, 56, 125, 34), false);
    }

    for (index, name) in ["search_players", "search_staff", "search_teams"].into_iter().enumerate() {
        button(&mut source, name, (39 + index * 103, 122, 98, 28), false);
    }
    label(&mut source, "filter_summary", (39, 122, 303, 28), 15, muted, false);
    input(&mut source, "query", (39, 157, 212, 31));
    button(&mut source, "search", (257, 157, 85, 31), true);
    button(&mut source, "filter", (39, 194, 119, 29), false);
    button(&mut source, "sort", (165, 194, 177, 29), false);
    for row in 0..page_size {
        let y = 233 + row * 24;
        button(&mut source, &format!("sidebar_team_{row}"), (39, y, 138, 23), false);
        button(&mut source, &format!("record_{row}"), (39, y, 265, 23), false);
        button(&mut source, &format!("select_{row}"), (310, y, 32, 23), false);
    }
    let team_nav_y = 233 + (page_size - 1) * 24;
    button(&mut source, "team_prev", (39, team_nav_y, 63, 23), false);
    button(&mut source, "team_next", (112, team_nav_y, 63, 23), false);
    button(&mut source, "prev", (39, 541 + vertical, 36, 30), false);
    label(&mut source, "list_page", (80, 541 + vertical, 221, 30), 15, muted, true);
    button(&mut source, "next", (306, 541 + vertical, 36, 30), false);
    label(&mut source, "selected_count", (39, 574 + vertical, 303, 23), 15, muted, false);
    button(&mut source, "select_page", (39, 600 + vertical, 150, 27), false);
    button(&mut source, "clear", (195, 600 + vertical, 147, 27), false);
    label(&mut source, "browser_prompt", (39, 142, 306, 118), 17, muted, false);

    label(&mut source, "filter_heading", (39, 124, 303, 32), 20, text_color, false);
    for (index, name) in ["filter_team", "filter_region", "filter_age_min", "filter_age_max",
        "filter_potential_min", "filter_potential_max"].into_iter().enumerate()
    {
        let x = 39 + (index % 2) * 153;
        let y = 170 + (index / 2) * 74;
        label(&mut source, &format!("{name}_label"), (x, y, 144, 24), 15, muted, false);
        input(&mut source, name, (x, y + 25, 144, 34));
    }
    button(&mut source, "filter_position", (39, 400, 303, 35), false);
    button(&mut source, "filter_free", (39, 444, 303, 35), false);
    button(&mut source, "reset_filters", (39, 506, 147, 33), false);
    button(&mut source, "apply_filters", (195, 506, 147, 33), true);

    button(&mut source, "browse_roster_teams", (440, 15, 195, 32), false);
    label(&mut source, "roster_picker_hint", (391, 205, 625, 38), 16, muted, false);
    label(&mut source, "columns_caption", (39, 235, 295, 24), 15, muted, false);
    for index in 0..COMPARISON_COLUMNS.len() {
        button(&mut source, &format!("column_{index}"), (39, 264 + index * 32, 303, 28), false);
    }
    button(&mut source, "reset_columns", (39, 490, 303, 29), false);
    label(&mut source, "detail_title", (391, 119, 626, 32), 23, text_color, false);
    label(&mut source, "detail_hint", (391, 152, 626, 27), 15, muted, false);
    for index in 0..SECTION_TABS {
        button(&mut source, &format!("section_{index}"),
            (391 + (index % 4) * 156, 184 + (index / 4) * 30, 151, 27), false);
    }
    button(&mut source, "scope", (391, 248, 222, 29), false);
    button(&mut source, "mastery_subset", (623, 248, 180, 29), false);
    button(&mut source, "release_contract", (623, 248, 180, 29), false);
    button(&mut source, "transfer", (823, 248, 195, 29), false);
    button(&mut source, "use_roster", (823, 248, 195, 29), false);
    label(&mut source, "empty_fields", (396, 290, 605, 34), 17, muted, false);
    let summary_width = if extra >= 320 { extra.min(490) } else { 0 };
    let field_width = (621 + extra - summary_width) / 2;
    for (i, _) in SUMMARY_SECTIONS.iter().enumerate() {
        if summary_width > 0 {
            let x = width - summary_width - 27;
            let y = 283 + 69 * i;
            label(&mut source, &format!("summary_heading_{i}"), (x, y, summary_width - 20, 22), 15, muted, false);
            label(&mut source, &format!("summary_value_{i}"), (x, y + 22, summary_width - 20, 43), 16, text_color, false);
        }
    }
    for group in 0..2 {
        let x = 391 + group * (field_width + 5);
        let value_width = field_width / 5;
        let name_width = field_width - 2 * value_width;
        for (column, (left, size)) in [(0, name_width), (name_width, value_width),
            (name_width + value_width, value_width)].into_iter().enumerate() {
            label(&mut source, &format!("field_header_{group}_{column}"), (x + left + 4, 278, size - 8, 23),
                14, muted, column != 0);
        }
        for row in 0..6 {
            let id = group * 6 + row;
            let y = 302 + row * 26;
            let rect = (x, y, field_width, 24);
            button(&mut source, &format!("field_{id}"), rect, false);
            source.truncate(source.len() - 1);
            label(&mut source, "current", (name_width, 0, value_width, 24), 15, text_color, true);
            label(&mut source, "pending", (name_width + value_width, 0, value_width, 24), 15, "#7ae0ceff", true);
            source.push('}');
            button(&mut source, &format!("mastery_field_{id}"), (x, y, field_width - 38, 24), false);
            button(&mut source, &format!("mastery_check_{id}"), (x + field_width - 34, y, 34, 24), false);
        }
    }

    button(&mut source, "mastery_clear", (823, 248, 195, 29), false);
    button(&mut source, "next_field_choice", (391, 546, 348, 31), false);
    button(&mut source, "show_comparison", (433, 14, 190, 32), false);
    label(&mut source, "tag_label", (391, 466, 94, 22), 14, muted, false);
    input(&mut source, "tag_input", (489, 466, 165, 22));
    button(&mut source, "save_tag", (660, 466, 160, 22), false);
    button(&mut source, "clear_tag", (825, 466, 193, 22), false);

    // Widen each comparison column as the editor gains horizontal space.
    let step = extra / (COMPARISON_COLUMNS.len() + 1);
    label(&mut source, "scout_filters", (391, 155, 625 + extra, 26), 15, "#8ad7c9ff", false);
    let name_width = 124 + step;
    button(&mut source, "comparison_name", (391, 185, name_width - 4, 24), false);
    let mut x = 391 + name_width;
    for (index, &(_, base_width, sort)) in COMPARISON_COLUMNS.iter().enumerate() {
        let w = base_width + step;
        let header = format!("comparison_header_{index}");
        if sort.is_some() {
            button(&mut source, &header, (x, 185, w - 4, 24), false);
        } else {
            label(&mut source, &header, (x, 185, w - 4, 24), 14, muted, false);
        }
        for row in 0..page_size {
            label(&mut source, &format!("comparison_cell_{row}_{index}"), (x, 213 + row * 24, w - 4, 23), 15, text_color, index >= 2);
        }
        x += w;
    }
    for row in 0..page_size {
        let y = 213 + row * 24;
        button(&mut source, &format!("comparison_record_{row}"), (391, y, name_width - 4, 23), false);
        button(&mut source, &format!("comparison_select_{row}"), (983 + extra, y, 35, 23), false);
    }
    label(&mut source, "saved_lists", (391, 507 + vertical, 540, 24), 16, muted, false);
    for (index, name) in ["choose_list", "use_list", "clear_list_filter", "delete_list"].into_iter().enumerate() {
        button(&mut source, name, (391 + index * 157, 537 + vertical, 153, 30), false);
    }
    label(&mut source, "list_name_label", (391, 582 + vertical, 115, 32), 15, muted, false);
    input(&mut source, "list_name", (510, 582 + vertical, 275, 32));
    button(&mut source, "save_list", (793, 582 + vertical, 225, 32), true);
    button(&mut source, "fields_prev", (391, 490, 36, 25), false);
    label(&mut source, "field_page", (432, 490, 120, 25), 14, muted, true);
    button(&mut source, "fields_next", (557, 490, 36, 25), false);
    label(&mut source, "trait_axis", (600, 484, 418, 32), 14, muted, false);
    label(&mut source, "communication_region_state", (391, 485, 625, 29), 15, muted, false);
    label(&mut source, "current", (391, 518, 241, 24), 15, text_color, false);
    label(&mut source, "proposed", (642, 518, 376, 24), 15, muted, false);
    input(&mut source, "value", (391, 546, 210, 31));
    button(&mut source, "stage", (610, 546, 129, 31), true);
    button(&mut source, "trait_toggle", (748, 546, 145, 31), false);
    button(&mut source, "trait_clear", (899, 546, 119, 31), false);
    button(&mut source, "communication_toggle", (748, 546, 151, 31), false);
    button(&mut source, "communication_max", (905, 546, 113, 31), false);
    button(&mut source, "bulk", (748, 546, 270, 31), false);
    label(&mut source, "batch_value_label", (391, 581, 240, 15), 13, muted, false);
    input(&mut source, "batch_value", (391, 598, 117, 29));
    button(&mut source, "set_all", (514, 598, 163, 29), false);
    button(&mut source, "max_all", (683, 598, 160, 29), true);
    button(&mut source, "adjust_all", (849, 598, 169, 29), false);
    button(&mut source, "reset_scope", (849, 578, 169, 19), false);

    label(&mut source, "transfer_source", (391, 200, 616, 30), 18, text_color, false);
    label(&mut source, "transfer_destination", (391, 244, 616, 30), 18, text_color, false);
    button(&mut source, "change_source", (391, 290, 204, 33), false);
    button(&mut source, "limit_offer_wage", (391, 523, 300, 34), false);
    button(&mut source, "accept_offer", (391, 480, 300, 34), false);
    button(&mut source, "clear_cooldown", (705, 480, 300, 34), false);
    label(&mut source, "fee_label", (391, 340, 616, 27), 17, text_color, false);
    input(&mut source, "transfer_fee", (391, 371, 265, 36));
    label(&mut source, "transfer_note", (391, 415, 616, 50), 15, muted, false);

    label(&mut source, "wage_intro", (391, 194, 616, 48), 17, text_color, false);
    label(&mut source, "wage_limit", (391, 242, 616, 46), 16, muted, false);
    label(&mut source, "wage_scope", (391, 292, 616, 27), 16, muted, false);
    button(&mut source, "economy_scope", (391, 321, 308, 34), false);
    label(&mut source, "min_label", (391, 373, 300, 28), 17, text_color, false);
    label(&mut source, "max_label", (710, 373, 300, 28), 17, text_color, false);
    input(&mut source, "minimum", (391, 405, 298, 36));
    input(&mut source, "maximum", (710, 405, 298, 36));

    label(&mut source, "signing_policy_status", (391, 454, 625 + extra, 27), 17, text_color, false);
    label(&mut source, "signing_policy_help", (391, 482, 625 + extra, 54), 15, muted, false);
    button(&mut source, "save_signing_policy", (391, 543, 285, 34), false);
    button(&mut source, "clear_signing_policy", (686, 543, 242, 34), false);

    label(&mut source, "perf_state", (391, 208, 616, 34), 21, text_color, false);
    label(&mut source, "perf_note", (391, 250, 616, 65), 16, muted, false);
    for row in 0..5 {
        label(&mut source, &format!("perf_change_{row}"), (391, 325 + 30 * row, 616, 28),
            17, text_color, false);
    }
    button(&mut source, "performance_preview", (391, 504, 253, 37), true);
    button(&mut source, "performance_apply", (391, 504, 253, 37), true);

    for row in 0..PREVIEW_PAGE_SIZE {
        label(&mut source, &format!("change_{row}"), (391, 188 + row * 25, 625, 23),
            15, text_color, false);
    }
    button(&mut source, "review_prev", (391, 595, 38, 30), false);
    label(&mut source, "review_page", (434, 595, 160, 30), 15, muted, true);
    button(&mut source, "review_next", (599, 595, 38, 30), false);

    label(&mut source, "status", (24, 642 + vertical, 629 + extra, 38), 15, muted, false);
    button(&mut source, "undo", (666 + extra, 642 + vertical, 170, 37), false);
    button(&mut source, "cancel", (666 + extra, 642 + vertical, 170, 37), false);
    button(&mut source, "refresh", (843 + extra, 642 + vertical, 91, 37), false);
    button(&mut source, "preview", (941 + extra, 642 + vertical, 95, 37), true);
    button(&mut source, "apply", (941 + extra, 642 + vertical, 95, 37), true);
    source.push_str("}}");
    source
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
                    communication: None,
                }),
                ..Browser::default()
            },
            staged: vec![Draft {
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
