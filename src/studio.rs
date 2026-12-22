//! The Design A workspace shares the roster's one hit layer and native inputs.
//! A staged row is always bound to a typed ID, section and original value.
use super::super::{
    change_values, detail_heading, display_field, display_preset, field_pair, review_notice,
    scope_label, section_tab_key, Area, Review, ScopeChoice, State, FIELD_ROWS,
};
use super::*;
use crate::performance::PresetState;
use crate::protocol::{OfferAction, RecordKind};
use Command::*;
use Input::Studio as W;
use RecordKind::{Athlete, Staff, Team};
#[path = "studio_panel.rs"]
mod panel;
#[path="plan.rs"]
pub(in crate::client) mod plan;
#[cfg(test)]
#[path = "studio_tests.rs"]
mod tests;
#[cfg(test)]
pub(in crate::client) use tests::check_layout;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in crate::client) enum Page {
    #[default]
    Home,
    Fields,
    Queue,
    Lab,
    Graphics,
    Move,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Question {
    Clear,
    Scope,
    Undo,
    Remove(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Command {
    Plan(plan::Do),
    Home,
    Dashboard,
    ClubPage,
    Close,
    LocaleNext,
    Resize,
    ResumeScout,
    Browse(RecordKind),
    BackToList,
    Graphics,
    Refresh,
    ShowPreset,
    Schedule,
    Queue,
    QueuePage(bool),
    Load(usize),
    Ask(Question),
    Confirm,
    Cancel,
    Tab(usize),
    Field(usize),
    Next(bool),
    Scope,
    Stage,
    Choice,
    Trait,
    ClearTrait,
    Region,
    MaxRegion,
    Subset,
    Check(usize),
    ClearChecks,
    Set,
    Adjust,
    Max,
    Bulk,
    Preview,
    Ack,
    Apply,
    Transfer,
    Release,
    Move,
    Source,
    StaffSource,
    Destination,
    Offer(OfferAction),
    Roster,
    Economy,
}
#[derive(Default)]
pub(in crate::client) struct Studio {
    pub(in crate::client) page: Page,
    pub(in crate::client) value: String,
    pub(in crate::client) batch: String,
    pub(in crate::client) fee: String,
    pub(in crate::client) confirm: Option<Question>,
    pub(in crate::client) reopen: Option<String>,
    pub(in crate::client) offer: Option<Box<crate::protocol::OfferContext>>,
    shown: Vec<usize>,
    queue_page: usize,
    // Bound only during a queue confirmation. Never persist a snapshot.
    queue_guard: Option<(Question, Vec<super::super::Draft>)>,
}
const QUEUE_ROWS: usize = 10;
impl State {
    pub(in crate::client) fn in_studio(&self) -> bool {
        self.open
            && self.receipt.is_none()
            && self.office.is_none()
            && self.market.is_none()
            && !self.gate()
            && !self.roster.active()
            && !self.scouting()
    }
    pub(in crate::client) fn read_studio(&mut self, ctx: &StableClient<'_>) {
        if self.pending.is_some() || self.review.is_some() || self.studio.confirm.is_some() {
            return;
        }
        for &n in &self.studio.shown {
            let Some(raw) = ctx.ui_text_edit_text(&scout::field_path(n)) else {
                continue;
            };
            match n {
                0 => self.studio.value = raw,
                1 => self.studio.batch = raw,
                2 => self.studio.fee = raw,
                _ => (),
            }
        }
    }
    pub(super) fn batch_record(
        &mut self,
        ctx: &mut StableClient<'_>,
        k: RecordKind,
        id: usize,
        section: Option<Section>,
    ) {
        if self.kind != k || self.area == Area::Transfers {
            self.exchange_browser(Area::Search, k);
        }
        self.studio.reopen = None;
        self.studio.page = Page::Fields;
        self.batch_scope = ScopeChoice::Current;
        self.studio.batch.clear();
        self.browse.clear_detail();
        self.browse.section_index = section
            .and_then(|s| self.sections().iter().position(|&v| v == s))
            .unwrap_or(0);
        self.load_detail(ctx, k, id);
    }
    pub(super) fn pick_transfer(&mut self, ctx: &mut StableClient<'_>, id: usize) {
        let Some(record) = self
            .browse
            .records
            .iter()
            .find(|r| r.id == id && r.kind == self.kind)
            .cloned()
        else {
            return;
        };
        let chose_player = record.kind == Athlete;
        if record.kind == Team && self.transfer_source.is_some() {
            self.transfer_destination = Some(record);
        } else if record.kind == Athlete || (record.kind == Staff && record.team_id.is_some()) {
            self.transfer_source = Some(record);
            self.transfer_destination = None;
            self.studio.fee = "0".into()
        } else {
            return;
        }
        self.finish_scout(ctx, false);
        self.studio.page = Page::Move;
        if chose_player {
            self.refresh_transfer(ctx);
        } else {
            if self
                .transfer_source
                .as_ref()
                .is_some_and(|s| s.kind == Staff)
            {
                self.studio.offer = None;
            }
            self.status("ready")
        }
    }
    fn queue_slice(&self) -> usize {
        self.studio
            .queue_page
            .min(self.staged.len().saturating_sub(1) / QUEUE_ROWS)
    }
    fn queue_counts(&self) -> [usize; 3] {
        let mut seen = std::collections::BTreeSet::new();
        let mut counts = [0; 3];
        for d in &self.staged {
            let e = &d.edit;
            if seen.insert((e.kind, e.id)) {
                counts[match e.kind {
                    Athlete => 0,
                    Staff => 1,
                    Team => 2,
                }] += 1;
            }
        }
        counts
    }

    fn queue_row_visible(&self, index: usize) -> bool {
        self.studio.page == Page::Queue
            && index < self.staged.len()
            && index / QUEUE_ROWS == self.queue_slice()
    }

    fn ask_studio(&mut self, q: Question) {
        self.studio.queue_guard = match q {
            Question::Clear | Question::Remove(_) => {
                if self.studio.page != Page::Queue
                    || self.staged.is_empty()
                    || matches!(q, Question::Remove(i) if !self.queue_row_visible(i))
                {
                    return;
                }
                Some((q, self.staged.clone()))
            }
            _ => None,
        };
        self.studio.confirm = Some(q);
    }

    // Reject stale or replayed destructive clicks, including a new edit at the same index.
    fn commit_queue_removal(&mut self, q: Question) -> bool {
        let Some((requested, expected)) = self.studio.queue_guard.take() else {
            return false;
        };
        if self.studio.page != Page::Queue
            || self.staged.is_empty()
            || requested != q
            || expected != self.staged
        {
            return false;
        }
        match q {
            Question::Clear => self.staged.clear(),
            Question::Remove(i) if self.queue_row_visible(i) => {
                self.staged.remove(i);
            }
            _ => return false,
        }
        self.studio.queue_page = self.queue_slice();
        true
    }

    fn decision(&mut self, ctx: &mut StableClient<'_>, q: Question) {
        match q {
            Question::Scope => self.act(ctx, Action::ResetScope),
            Question::Undo => self.act(ctx, Action::Undo),
            Question::Clear | Question::Remove(_) => {
                if self.commit_queue_removal(q) {
                    self.fill_active(ctx);
                    self.status(if q == Question::Clear {
                        "q_cleared"
                    } else {
                        "q_removed"
                    });
                } else {
                    self.status("q_changed");
                }
            }
        }
    }
    // Both navigation surfaces share this small, read-only destination list.
    // Never pass a roster action through the broader Studio command handler.
    pub(super) fn open_tool(&mut self, ctx: &mut StableClient<'_>, tool: Tool) {
        match tool {
            Tool::Search(k) => self.directory(ctx, Area::Search, k),
            Tool::Transfers => {
                self.studio.page = Page::Move;
                self.refresh_transfer(ctx);
            }
            Tool::Economy if self.staged.is_empty() => self.directory_for_market(ctx),
            Tool::Economy => self.status("rv_pending"),
            Tool::Graphics => {
                self.studio.page = Page::Graphics;
                self.refresh_preset();
            }
            Tool::Queue => self.studio.page = Page::Queue,
        }
    }

    pub(in crate::client) fn studio_action(&mut self, ctx: &mut StableClient<'_>, cmd: Command) {
        if self.pending.is_some() || !self.in_studio() || !self.roster.slots.contains(&W(cmd)) {
            return;
        }
        self.read_studio(ctx);
        self.studio.shown.clear();
        self.dirty = true;
        if let Some(q) = self.studio.confirm.take() {
            if cmd == Confirm {
                self.decision(ctx, q)
            } else {
                self.studio.queue_guard = None;
            }
            return;
        }
        if self.performance_review {
            match cmd {
                Cancel => self.act(ctx, Action::Cancel),
                Schedule => self.act(ctx, Action::PerformanceApply),
                _ => (),
            }
            return;
        }
        if self.review.is_some() {
            match cmd {
                Next(b) => {
                    if let Some(r) = self.review.as_mut() {
                        r.acknowledged = false;
                    }
                    self.act(ctx, Action::ReviewPage(b))
                }
                Cancel => self.act(ctx, Action::Cancel),
                Ack => self.act(ctx, Action::ReviewAck),
                Apply => self.act(ctx, Action::Apply),
                _ => (),
            }
            return;
        }
        self.status("ready");
        let action = match cmd {
            Plan(command) => {
                self.studio.page = Page::Lab;
                self.plan.run(command,ctx);
                if let Some(league) = self.plan.archive_request() {
                    self.request(ctx, crate::client::PendingKind::Archive(league),
                        crate::protocol::Request::Archive { league });
                }
                return;
            }
            Home => {
                self.studio.page = Page::Home;
                self.transfer_source = None;
                self.transfer_destination = None;
                self.studio.offer = None;
                self.studio.fee.clear();
                return;
            }
            Dashboard => return self.dashboard(ctx, None),
            ClubPage => return self.side_destination(ctx, Port::Club),
            Close => {
                if self.locked() {
                    self.studio.page = Page::Queue;
                    self.status("rv_pending")
                } else {
                    self.close(ctx)
                }
                return;
            }
            LocaleNext => Action::Locale,
            Resize => {
                self.compact = !self.compact;
                self.roster.compact = self.compact;
                if let Some(mut w) = self.workspace.clone().filter(|_| ctx.save_can_write()) {
                    w.compact = Some(self.compact);
                    self.write_workspace(ctx, w);
                }
                return;
            }
            ResumeScout => {
                let (area, kind) = self.scout_destination();
                return self.directory(ctx, area, kind);
            }
            Browse(k) => return self.open_tool(ctx, Tool::Search(k)),
            Economy => return self.open_tool(ctx, Tool::Economy),
            BackToList => return self.directory(ctx, self.area, self.kind),
            Graphics => return self.open_tool(ctx, Tool::Graphics),
            ShowPreset => Action::PerformancePreview,
            Refresh => {
                if self.studio.page == Page::Move {
                    self.refresh_transfer(ctx)
                } else if self.studio.page == Page::Graphics {
                    self.refresh_preset()
                } else if let Some(r) = self.browse.detail.as_ref() {
                    self.load_detail(ctx, self.kind, r.summary.id)
                }
                return;
            }
            Queue => return self.open_tool(ctx, Tool::Queue),
            QueuePage(b) => {
                self.studio.queue_page = if b {
                    (self.queue_slice() + 1).min(self.staged.len().saturating_sub(1) / QUEUE_ROWS)
                } else {
                    self.queue_slice().saturating_sub(1)
                };
                return;
            }
            Load(i) => {
                if !self.queue_row_visible(i) {
                    return;
                }
                if let Some(d) = self.staged.get(i) {
                    let key = d.edit.key.clone();
                    self.batch_record(ctx, d.edit.kind, d.edit.id, Some(d.section));
                    self.browse.mastery_subset = super::super::MasterySubset::All;
                    self.studio.reopen = Some(key)
                }
                return;
            }
            Ask(q) => {
                self.ask_studio(q);
                return;
            }
            Tab(n) => Action::Section(n),
            Field(n) => Action::Field(n),
            Next(b) => Action::FieldPage(b),
            Scope => Action::Scope,
            Stage => Action::Stage,
            Choice => Action::NextFieldChoice,
            Trait => Action::TraitToggle,
            ClearTrait => Action::TraitClear,
            Region => Action::CommunicationToggle,
            MaxRegion => Action::CommunicationMax,
            Subset => Action::MasterySubset,
            Check(i) => Action::MasteryCheck(i),
            ClearChecks => Action::MasteryClearChecks,
            Set => Action::SetAll,
            Adjust => Action::AdjustAll,
            Max => Action::MaxAll,
            Bulk => Action::BulkPreview,
            Preview => Action::Preview,
            Transfer => Action::Transfer,
            Release => Action::Release,
            Move => return self.open_tool(ctx, Tool::Transfers),
            Source => return self.directory(ctx, Area::Transfers, Athlete),
            StaffSource => return self.directory(ctx, Area::Transfers, Staff),
            Destination if self.transfer_source.is_some() => {
                return self.directory(ctx, Area::Transfers, Team)
            }
            Offer(a) => Action::Offer(a),
            Roster => {
                if let Some(r) = self
                    .browse
                    .detail
                    .as_ref()
                    .filter(|d| d.summary.kind == Team)
                {
                    let id = r.summary.id;
                    self.team_directory(ctx, id);
                }
                return;
            }
            _ => return,
        };
        self.act(ctx, action)
    }
    pub(in crate::client) fn draw_studio(
        &mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.roster.scale = self.roster.fitted(w, h);
        let mut u = Ui::new(self.roster.scale);
        self.studio_panel(&mut u);
        self.studio.shown = u.fields.iter().map(|f| f.0).collect();
        self.roster.slots = u.buttons.iter().map(|(_, a)| *a).collect();
        u.mount(ctx, actions, None, false)
    }
}
