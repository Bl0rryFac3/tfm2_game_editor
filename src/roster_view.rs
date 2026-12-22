//! Career roster and single-player attribute editing. Renders using native UI nodes only, never the match camera.
use super::{Action, Locale, StableClient};
use crate::{
    records::{PLAYER_STATS, POSITIONS},
    roster::{stats, Mastery, Member, Snapshot},
};
use std::cmp::Reverse;
use std::{
    f64::consts::TAU,
    fmt::Write,
    sync::{Arc, Mutex},
};
const ROOT: &str = "main.tfm2_roster";
#[path = "covered_hints.rs"]
mod covered_hints;
#[path = "mastery_view.rs"]
mod mastery;
const NUMBER: &str = "main.tfm2_roster.hits.amount";
const BASE: &str = "main.tfm2_roster.visual.card";
#[path = "roster_access.rs"]
mod access;
#[path = "roster_badge.rs"]
mod badge;
#[path = "roster_club.rs"]
mod club;
#[path = "roster_staff.rs"]
mod coaching;
#[path = "roster_compare.rs"]
mod comparison;
#[path = "roster_contracts.rs"]
mod contracts;
#[path = "roster_edit.rs"]
mod editing;
#[path = "roster_bulk.rs"]
mod group;
#[path = "market.rs"]
pub(super) mod market;
#[path = "roster_moves.rs"]
mod moves;
#[path = "navigation.rs"]
pub(super) mod navigation;
#[path = "office.rs"]
pub(super) mod office;
#[path = "receipt_view.rs"]
mod receipt;
#[path = "scouting.rs"]
pub(super) mod scout;
#[path = "studio.rs"]
pub(super) mod studio;
use crate::protocol::Section;
use editing::Draft;
#[path = "roster_sidebar.rs"]
mod sidebar;
#[path = "player_facts.rs"]
mod facts;
#[path = "support_view.rs"]
pub(super) mod journal;
#[path = "career_view.rs"]
mod career;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Track {
    #[default]
    Mastery,
    Training,
    Career,
}
#[path = "training_view.rs"]
mod training;
use sidebar::{Port, Tool};
const SLOTS: usize = 80;
const TEXT: &str = "#eff5fcff";
const SOFT: &str = "#b1bfd3ff";
const MINT: &str = "#62e8cbff";
const VIOLET: &str = "#bdaeffff";
const PANEL: &str = "#151d2aff";
const LINE: &str = "#293649ff";
const GOLD: &str = "#ffbe76ff";
const INK: &str = "#0c111aff";
const SLOT: usize = 12;
type Date = (i32, u32, u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Input {
    Slot(usize),
    Sidebar(bool),
    Tool(Tool),
    ClubPort(Port),
    Studio(studio::Command),
    Tips(bool),
    EndTips,
    Scouting,
    Scout(scout::Command),
    Support(journal::Cmd),
    DismissReceipt,
    GroupOpen,
    SetMode(bool),
    Presets,
    SaveAs,
    SaveRecipe,
    PickPreset(usize),
    LoadPreset,
    DeletePreset,
    Leave,
    HomeTeam,
    Retry,
    Resume,
    ConfirmDiscard,
    Club,
    Staff,
    Back,
    Language,
    Player(usize),
    Page(bool),
    Compare(bool),
    Pick(usize),
    ClearPeers,
    PeerPage(bool),
    Overlay(Option<usize>),
    Profile,
    Original,
    RailPage(bool),
    TrackerPage(bool),
    ClearMastery,
    FilterMastery,
    Progress(Track),
    CareerValues(bool),
    PinTraining,
    ClearTraining,
    Tab(usize),
    Toggle,
    Pin,
    Refresh,
    Edit,
    Select(usize),
    Step(usize, bool),
    Digit(u8),
    StepMax,
    Terms,
    Clauses,
    NextRole,
    CycleFixture(bool),
    Office(office::Cmd),
    Market(market::Cmd),
    Clubs,
    Release,
    Destination(usize),
    Arm,
    Confirm,
    Group(Section),
    SheetPage(bool),
    Sign,
    Erase,
    Restore,
    Discard,
    Preview,
    CancelReview,
    Apply,
    Undo,
}
impl View {
    pub(super) fn shortcut(&self, ctx: &StableClient<'_>) -> Option<Input> {
        ctx.input_events()
            .into_iter()
            .filter(|e| e.kind == Some(mod_api_stable::InputEventKindV1::KeyPressed))
            .find_map(|e| self.dashboard_key(&e.key))
    }
}
#[derive(Default)]
pub(super) struct View {
    journal:Option<journal::Page>,
    cover: covered_hints::Cover,
    pub(super) compact: bool,
    group: Option<group::Page>,
    group_undo: Option<(Vec<usize>, u64, usize)>,
    staff: Option<coaching::Page>,
    staff_undo: Option<(usize, u64, usize)>,
    desk: Option<club::Desk>,
    club_undo: Option<(usize, u64, usize)>,
    slots: Vec<Input>,
    focus: Option<Input>,
    tip_rects: Vec<[i32; 4]>,
    terms: Option<contracts::Terms>,
    protected_clauses: bool,
    movement: Option<moves::Movement>,
    draft: Option<Draft>,
    undo: Option<(usize, u64)>,
    notice: Option<&'static str>,
    data: Option<Box<Snapshot>>,
    date: Option<Date>,
    tab: usize,
    scale: f32,
    compare: Option<usize>,
    peers: comparison::Peers,
    rail_page: usize,
    quick_roster: bool,
    pub(super) queued: usize,
    bars: bool,
    show_original: bool,
    mark: Option<mastery::Mark>,
    changed_only: bool,
    track: Track,
    career_values: bool,
    training_mark: Option<training::Baseline>,
    page: usize,
}
fn date(d: Option<Date>) -> String {
    d.map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
        .unwrap_or_else(|| "—".into())
}
fn optional(v: Option<u8>) -> String {
    v.map(|x| x.to_string()).unwrap_or_else(|| "—".into())
}
fn metric(k: &str) -> String {
    k.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|x| x.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn skill(l: Locale, i: usize) -> String {
    l.text(&format!("field.stat.{}", PLAYER_STATS[i]))
        .to_owned()
}
fn lane(l: Locale, i: usize) -> String {
    l.text(&format!("field.position.{}", POSITIONS[i]))
        .to_owned()
}
fn shade(v: u8) -> &'static str {
    match v {
        0..=20 => "#adb5c8ff",
        21..=40 => MINT,
        41..=60 => "#68ccffff",
        61..=80 => "#cf9efbff",
        _ => "#ff995aff",
    }
}
fn step(i: usize, len: usize, forward: bool) -> usize {
    if forward {
        (i + 1) % len
    } else {
        (i + len - 1) % len
    }
}
impl View {
    pub(super) fn resolve(&self, input: Input) -> Option<Input> {
        match input {
            Input::Slot(n) => self.slots.get(n).copied(),
            other => Some(other),
        }
    }
    pub(super) fn active(&self) -> bool {
        self.group.is_some() || self.data.is_some() || self.desk.is_some() || self.staff.is_some()
    }
    pub(super) fn load(&mut self, data: Box<Snapshot>, date: Option<Date>) {
        self.journal=None;
        self.focus = None;
        self.tip_rects.clear();
        self.show_original = false;
        self.group = None;
        self.staff = None;
        self.desk = None;
        self.movement = None;
        self.terms = None;
        self.protected_clauses = false;
        self.draft = None;
        if self
            .data
            .as_ref()
            .is_none_or(|old| old.id != data.id || old.team_id != data.team_id)
        {
            self.peers = comparison::Peers::default();
            self.notice = None;
            self.compare = None;
            self.page = 0
        }
        self.peers.reconcile(&data);
        self.rail_page = data
            .members
            .iter()
            .position(|m| m.id == data.id)
            .unwrap_or(0)
            / SLOT;
        // Refresh may race a transfer or a change in champion availability.
        self.compare = self
            .compare
            .filter(|id| *id != data.id && data.members.iter().any(|p| p.id == *id));
        if self.mark.as_ref().is_none_or(|p| !p.matches(&data, date)) {
            self.changed_only = false;
        }
        self.page = self.page.min(self.mastery_pages_at(&data, date) - 1);
        if data.members.len() == 1 && self.tab == 3 {
            self.tab = 0;
        }
        self.date = date;
        self.data = Some(data);
    }
    pub(super) fn hide(&mut self, ctx: &mut StableClient<'_>) {
        self.reset_workspace();
        self.conceal(ctx);
    }
    fn reset_workspace(&mut self) {
        self.focus = None;
        self.tip_rects.clear();
        self.group = None;
        self.staff = None;
        self.desk = None;
        self.movement = None;
        self.terms = None;
        self.protected_clauses = false;
        self.draft = None;
        self.notice = None;
        self.journal=None;
        self.data = None;
        self.peers = comparison::Peers::default();
        self.rail_page = 0;
        self.compare = None;
        self.page = 0;
        self.tab = 0;
        self.track = Track::Mastery;
        self.career_values = false;
        self.changed_only = false;
        self.slots.clear();
    }
    pub(super) fn handle(&mut self, input: Input) -> Option<usize> {
        if !matches!(input,Input::Support(_)|Input::Sidebar(_)){self.journal=None;}
        if self.movement.is_some() || (input == Input::Release && self.tab == 5 && !self.editing())
        {
            self.move_input(input);
            return None;
        }
        if self.terms.is_some()
            || (matches!(input, Input::Terms | Input::Clauses) && self.tab == 5 && !self.editing())
        {
            self.term_input(input);
            return None;
        }
        if input == Input::Original {
            if self.draft.is_some() && self.tab <= 2 {
                self.show_original = !self.show_original;
            }
            return None;
        }
        if self.draft.is_some() {
            if !self.edit_input(input) {
                return None;
            }
        } else if let Input::Group(section) = input {
            self.begin_sheet(section);
            return None;
        } else if input == Input::Edit {
            self.begin_edit();
            return None;
        }
        let data = self.data.as_ref()?;
        let mine = data.members.iter().position(|p| p.id == data.id)?;
        match input {
            Input::Page(_) | Input::Compare(_) | Input::Tab(3) if data.members.len() < 2 => {}
            Input::Player(id) if id == data.id => {}
            Input::Player(id) => return data.members.iter().find(|p| p.id == id).map(|p| p.id),
            Input::Page(next) => {
                return Some(data.members[step(mine, data.members.len(), next)].id)
            }
            Input::Refresh => return Some(data.id),
            Input::Sidebar(quick) if !self.editing() => {
                if self.tab == 3 {
                    self.compare_input(Input::Profile);
                }
                self.quick_roster = quick;
            }
            Input::RailPage(next) => {
                self.quick_roster = true;
                self.rail_page = step(self.rail_page, data.members.len().div_ceil(SLOT), next)
            }
            Input::Pick(_)
            | Input::ClearPeers
            | Input::PeerPage(_)
            | Input::Overlay(_)
            | Input::Profile => {
                self.compare_input(input);
            }
            Input::Tab(tab) => {
                self.protected_clauses = false;
                if tab == 3 && self.tab != 3 {
                    self.peers.enter(data, self.tab, self.compare);
                }
                if self.tab != 4 || tab != 4 { self.track = Track::Mastery; self.career_values = false; self.changed_only = false; }
                self.tab = tab.min(6);
                self.page = 0
            }
            Input::Progress(mode) if self.tab == 4 && !self.editing() => self.track = mode,
            Input::CareerValues(raw) if self.tab == 4 && self.track == Track::Career && !self.editing() => self.career_values = raw,
            Input::PinTraining if self.tab == 4 && self.track == Track::Training && !self.editing() => {
                if let Some(baseline) = training::Baseline::capture(data, self.date) {
                    self.training_mark = Some(baseline);
                }
            }
            Input::ClearTraining if self.tab == 4 && self.track == Track::Training && !self.editing() => {
                if self.training_mark.as_ref().is_some_and(|b| b.matches(data, self.date)) {
                    self.training_mark = None;
                }
            }
            Input::TrackerPage(next) if self.tab == 4 && self.track == Track::Mastery && !self.editing() => {
                self.page = step(self.page, self.mastery_pages_at(data, self.date), next)
            }
            Input::Toggle if self.tab == 4 && self.track == Track::Mastery && !self.editing() => {
                self.page = step(self.page, self.mastery_pages_at(data, self.date), true)
            }
            Input::Toggle if self.tab != 4 => self.bars = !self.bars,
            Input::Pin if self.tab == 4 && self.track == Track::Mastery && !self.editing() => {
                if let Some(mark) = mastery::Mark::capture(data, self.date) {
                    self.mark = Some(mark);
                    if self.changed_only { self.page = 0; }
                    self.changed_only = false;
                }
            }
            Input::ClearMastery | Input::FilterMastery
                if self.tab == 4 && self.track == Track::Mastery && !self.editing()
                    && self.mark.as_ref().is_some_and(|m| m.matches(data, self.date)) =>
            {
                if input == Input::ClearMastery {
                    self.mark = None;
                    self.changed_only = false;
                } else {
                    self.changed_only = !self.changed_only;
                }
                self.page = 0;
            }
            Input::Compare(next) => {
                self.show_original = false;
                let mut opts = vec![None];
                opts.extend(
                    data.members
                        .iter()
                        .filter(|p| p.id != data.id)
                        .map(|p| Some(p.id)),
                );
                let i = opts.iter().position(|id| *id == self.compare).unwrap_or(0);
                self.compare = opts[step(i, opts.len(), next)]
            }
            _ => {}
        }
        None
    }
    fn scaling(w: f32, h: f32) -> f32 {
        ((w - 12.) / 1880.).min((h - 12.) / 1040.).clamp(0.53, 1.0)
    }
    fn fitted(&self, w: f32, h: f32) -> f32 {
        let fit = Self::scaling(w, h);
        if self.compact {
            fit.min(0.725)
        } else {
            fit
        }
    }
    pub(super) fn resized(&self, ctx: &StableClient<'_>) -> bool {
        ctx.ui_contents_rect("main").is_some_and(|(_, _, w, h)| {
            w > 0. && h > 0. && (self.fitted(w, h) - self.scale).abs() > 0.00025
        })
    }
    pub(super) fn draw(
        &mut self,
        ctx: &mut StableClient<'_>,
        l: Locale,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((1920., 1080., 1920., 1080.));
        self.scale = self.fitted(w, h);
        let mut ui = Ui::new(self.scale);
        if let Some(page) = &self.group {
            page.draw(&mut ui, l, self);
            self.slots = ui.buttons.iter().map(|(_, e)| *e).collect();
            return ui.mount(ctx, actions, page.entry(), true);
        }
        if let Some(page) = &self.staff {
            page.draw(&mut ui, l, self);
            self.slots = ui.buttons.iter().map(|(_, e)| *e).collect();
            return ui.mount(ctx, actions, page.entry(), true);
        }
        if let Some(desk) = &self.desk {
            desk.draw(&mut ui, l, self);
            self.slots = ui.buttons.iter().map(|(_, e)| *e).collect();
            return ui.mount(ctx, actions, desk.entry(), true);
        }
        let Some(data) = &self.data else { return false };
        let Some(idx) = data.members.iter().position(|p| p.id == data.id) else {
            return false;
        };
        // All summary chips, rankings, means, comparison cells and radar axes
        // use the same proposed snapshot. Keep the server response immutable.
        let projected = self.draft.as_ref().map(|draft| draft.project(data, idx));
        let data = projected.as_ref().unwrap_or(data);
        self.frame(&mut ui, l, data, idx);
        if self.tab == 5 && self.draft.is_none() {
            if let Some(m) = &self.movement {
                m.draw(&mut ui, l, data)
            } else {
                self.contract_panel(&mut ui, l, data);
            }
        } else if let Some(draft) = self.draft.as_ref().filter(|d| d.sheet.is_some()) {
            self.draw_sheet(&mut ui, l, data, &data.members[idx], draft);
        } else if self.tab == 6 {
            self.facts_view(&mut ui, l, data, &data.members[idx]);
        } else if self.tab == 4 {
            match self.track {
                Track::Training => self.training_view(&mut ui, l, data, &data.members[idx]),
                Track::Career => self.career_view(&mut ui, l, data, &data.members[idx]),
                Track::Mastery => self.mastery(&mut ui, l, data),
            }
        } else if self.tab == 3 {
            self.compare_table(&mut ui, l, data, idx)
        } else {
            self.profile(&mut ui, l, data, &data.members[idx])
        }
        self.tip_rects.clear();
        if self.focus.is_some() && !self.editing() {
            self.add_tip_controls(&mut ui);
            self.tip_rects = std::mem::take(&mut ui.rects);
        }
        self.slots = ui.buttons.iter().map(|(_, e)| *e).collect();
        if !ui.mount(ctx, actions, self.entry_text(), self.tab == 5) {
            return false;
        }
        if self.focus.is_some() && !self.paint_tip(ctx, l) {
            // A failed help layer must never leave a hidden keyboard target.
            self.focus = None;
            return self.draw(ctx, l, actions);
        }
        true
    }
}
// A single line must also fit full-width characters. Keep suffix space
// for an ellipsis and never split UTF-8 or leave a dangling combining mark.
fn fit_text(value: &str, width: usize, wanted: usize, floor: usize) -> (String, usize) {
    let advance = |c: char| match c {
        'i' | 'l' | 'I' | ' ' | '.' | ',' | '!' | '|' => 0.34,
        'M' | 'W' | 'm' | 'w' | '@' => 0.86,
        'A'..='Z' => 0.69,
        '0'..='9' => 0.61,
        '\u{0300}'..='\u{036f}' => 0.0,
        _ if c as u32 >= 0x2e00 => 1.02,
        _ => 0.58,
    };
    let units = value.chars().map(advance).sum::<f32>();
    let size = wanted
        .min((width as f32 / units.max(1.)) as usize)
        .max(floor.min(wanted))
        .max(1);
    if units * size as f32 <= width as f32 + 0.5 {
        return (value.into(), size);
    }
    let mut left = width as f32 / size as f32 - 1.;
    let mut out: String = value
        .chars()
        .take_while(|&ch| {
            left -= advance(ch);
            left >= 0.
        })
        .collect();
    out.push('…');
    (out, size)
}

struct Ui {
    src: String,
    rects: Vec<[i32; 4]>,
    scale: f32,
    id: usize,
    labels: Vec<(String, String)>,
    buttons: Vec<(String, Input)>,
    images: Vec<(String, String, bool)>,
    fields: Vec<(usize, [i32; 4], String)>,
}
impl Ui {
    fn new(scale: f32) -> Self {
        let w = (1880. * scale).round() as i32;
        let h = (1040. * scale).round() as i32;
        Self {
            rects: Vec::new(),
            src: format!(
                r#"card:color {{ ignore_event: true; width: {w}px; height: {h}px; anchor_x: 0.5; anchor_y: 0.5; pivot_x: 0.5; pivot_y: 0.5; color: #0c111aff; rounding: Uniform {{ rounding: 14; }}"#
            ),
            scale,
            id: 0,
            labels: vec![],
            buttons: vec![],
            images: vec![],
            fields: vec![],
        }
    }
    fn px(&self, x: i32) -> i32 {
        (x as f32 * self.scale).round() as i32
    }
    fn block(&mut self, x: i32, y: i32, w: i32, h: i32, c: &str, r: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let [x, y, right, bottom, r] = [x, y, x + w, y + h, r].map(|v| self.px(v));
        let (w, h) = ((right - x).max(1), (bottom - y).max(1));
        self.pixel_block(x, y, w, h, c, r);
    }
    fn pixel_block(&mut self, x: i32, y: i32, w: i32, h: i32, c: &str, r: i32) {
        self.id += 1;
        let _ = write!(
            self.src,
            "#b{}:color {{x:{x}px;y:{y}px;width:{w}px;height:{h}px;color:{c};ignore_event:true;",
            self.id
        );
        if r > 0 {
            let _ = write!(self.src, "rounding:Uniform {{rounding:{r};}}");
        }
        self.src.push('}');
    }
    // Round the outside once. Independently scaling x and x+1 can erase
    // one or more edges of a panel at fractional UI scales.
    fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, line: &str, fill: &str, r: i32) {
        let [x, y, right, bottom, radius] = [x, y, x + w, y + h, r].map(|v| self.px(v));
        let (w, h) = (right - x, bottom - y);
        if w < 1 || h < 1 {
            return;
        }
        self.pixel_block(x, y, w, h, line, radius);
        if w > 2 && h > 2 {
            self.pixel_block(x + 1, y + 1, w - 2, h - 2, fill, (radius - 1).max(0));
        }
    }
    fn panel(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.frame(x, y, w, h, LINE, PANEL, 13);
    }
    // Section accent and text share one bounding box. Neither is a hit target.
    fn heading(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        size: i32,
        t: impl AsRef<str>,
    ) {
        self.left(x, y, w, h, size, TEXT, t);
    }
    fn action_size(w: i32, h: i32) -> i32 {
        if w >= 180 && h >= 56 {
            23
        } else if w <= 46 || (w >= 140 && h >= 43) {
            22
        } else {
            20
        }
    }
    fn label(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        sz: i32,
        c: &str,
        center: bool,
        text: impl AsRef<str>,
    ) {
        let value = text.as_ref();
        if value.is_empty() {
            return;
        }
        let name = format!("t{}", self.labels.len());
        let [x, y, r, b] = [x, y, x + w, y + h].map(|p| self.px(p).max(0) as usize);
        let (w, h) = (r.saturating_sub(x), b.saturating_sub(y));
        let (value, size) = fit_text(
            value,
            w,
            if sz == 13 {
                self.px(sz) as usize
            } else {
                self.type_size(sz, h)
            },
            self.px(sz.min(15)) as usize,
        );
        let emphasized = sz >= 23
            || c == INK
            || (sz >= 18 && c == MINT)
            || (sz >= 19 && matches!(c, GOLD | VIOLET));
        super::type_label(
            &mut self.src,
            &name,
            (x, y, w, h),
            size,
            c,
            center,
            emphasized,
        );
        self.labels.push((name, value))
    }
    fn left(&mut self, x: i32, y: i32, w: i32, h: i32, sz: i32, c: &str, t: impl AsRef<str>) {
        self.label(x, y, w, h, sz, c, false, t)
    }
    fn mid(&mut self, x: i32, y: i32, w: i32, h: i32, sz: i32, c: &str, t: impl AsRef<str>) {
        self.label(x, y, w, h, sz, c, true, t)
    }
    fn button(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        title: impl AsRef<str>,
        active: bool,
        event: Input,
    ) {
        let (bg, border, color) = if active {
            ("#1b4247ff", "#58b9a8ff", MINT)
        } else {
            ("#1c293bff", "#324259ff", TEXT)
        };
        self.frame(x, y, w, h, border, bg, 8);
        self.hit(x, y, w, h, event);
        self.mid(
            x + 5,
            y,
            w - 10,
            h,
            if w > 90 && h <= 45 {
                17
            } else {
                Self::action_size(w, h)
            },
            color,
            title,
        );
    }
    // A secondary navigation link with the same native target as a button.
    fn link(&mut self, x: i32, y: i32, w: i32, h: i32, t: impl AsRef<str>, action: Input) {
        self.mid(x + 2, y, w - 4, h, 18, MINT, t);
        self.hit(x, y, w, h, action);
    }
    fn image(&mut self, x: i32, y: i32, w: i32, h: i32, source: &str) -> String {
        self.id += 1;
        let name = format!("icon{}", self.id);
        let [x, y, w, h] = [x, y, w, h].map(|v| self.px(v));
        let _ = write!(
            self.src,
            "#{name}:image {{x:{x}px;y:{y}px;width:{w}px;height:{h}px;ignore_event:true;"
        );
        if !source.is_empty() {
            let _ = write!(self.src, "source: \"asset/base/ui/icons/{source}\";");
        }
        self.src.push('}');
        name
    }
    fn art(&mut self, x: i32, y: i32, sz: i32, key: &str, crest: bool) {
        let name = self.image(x, y, sz, sz, "");
        self.images.push((name, key.to_owned(), crest))
    }
    fn mount(
        mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
        entry: Option<String>,
        wide: bool,
    ) -> bool {
        // Registered click closures live for the lifetime of the process. Keep one physical
        // hit layer for the scene, and replace just the visual tree on each redraw.
        if self.buttons.len() > SLOTS {
            return false;
        }
        let size = format!("width:{}px;height:{}px;", self.px(1880), self.px(1040));
        if !ctx.ui_exists(ROOT) {
            let mut root = format!(
                r#"tfm2_roster:empty {{
                width:100%;height:100%;visible:false;
                #shade:color_icon_button {{width:100%;height:100%;btn: {{color:#070c15f2;}}}}
                #visual:empty {{width:100%;height:100%;ignore_event:true;}}
                #hits:empty {{ {size} anchor_x:0.5;anchor_y:0.5;pivot_x:0.5;pivot_y:0.5;"#
            );
            for i in 0..SLOTS {
                let _ = write!(
                    root,
                    r#"#a{i}:color_icon_button {{visible:false;width:1px;height:1px;
                    btn: {{color:#00000000;back_color:#00000000;}}
                    hover: {{btn: {{color:#8bf4dfff;back_color:#8bf4df21;}}}}
                    active: {{btn: {{color:#ffffffff;back_color:#8bf4df36;}}}} }}"#
                );
            }
            // Keep the native field mounted across radar redraws so typing
            // and text selection use the game's normal keyboard handling.
            let _ = write!(
                root,
                r#"#amount:text_edit {{ @"asset/base/style/main#text_edit"; visible:false;
                width:140px;height:52px;font:"{}";size:28;align_x:Center;align_y:Center; }}"#,
                super::EDITOR_FONT
            );
            scout::native_fields(&mut root);
            root.push_str("}}");
            if !ctx.ui_spawn_source("main", &root) {
                return false;
            }
            for i in 0..SLOTS {
                let q = Arc::clone(actions);
                if !ctx.ui_register_click(&format!("{ROOT}.hits.a{i}"), "", move |_| {
                    if let Ok(mut q) = q.lock() {
                        if q.is_empty() {
                            q.push(Action::Roster(Input::Slot(i)));
                        }
                    }
                }) {
                    ctx.ui_remove_node(ROOT);
                    return false;
                }
            }
        }
        if ctx.ui_exists(BASE) && !ctx.ui_remove_node(BASE) {
            return false;
        }
        self.src.push('}');
        if !ctx.ui_spawn_source(&format!("{ROOT}.visual"), &self.src) {
            eprintln!("[Game Editor] Could not mount roster visuals");
            return false;
        }
        ctx.ui_set_properties(&format!("{ROOT}.hits"), &size);
        for i in 0..SLOTS {
            let path = format!("{ROOT}.hits.a{i}");
            if let Some((rect, _)) = self.buttons.get(i) {
                if !ctx.ui_set_properties(&path, rect) {
                    return false;
                }
            }
            ctx.ui_set_visible(&path, i < self.buttons.len());
        }
        if !self.mount_fields(ctx) {
            return false;
        }
        if let Some(value) = entry {
            let [x, y, w, h, size, pad] = (if wide {
                [1280, 488, 538, 66, 26, 12]
            } else {
                [1660, 432, 170, 57, 26, 10]
            })
            .map(|n| self.px(n));
            if !ctx.ui_set_properties(
                NUMBER,
                &format!("x:{x}px;y:{y}px;width:{w}px;height:{h}px;size:{size};padding:{{left:{pad}px;right:6px;}}"),
            ) {
                return false;
            }
            ctx.ui_set_visible(NUMBER, true);
            if ctx.ui_text_edit_text(NUMBER).as_ref() != Some(&value)
                && !ctx.ui_set_text_edit_text(NUMBER, &value)
            {
                return false;
            }
        } else {
            ctx.ui_set_visible(NUMBER, false);
        }
        for (name, value) in self.labels {
            ctx.ui_set_text(&format!("{BASE}.{name}"), &value);
        }
        for (name, id, crest) in self.images {
            let path = format!("{BASE}.{name}");
            let sz = (52. * self.scale).round();
            let ok = if crest {
                ctx.ui_set_team_logo(&path, &id)
            } else {
                ctx.ui_set_champion_icon(&path, &id, sz, sz, 2. * self.scale)
            };
            if !ok {
                ctx.ui_set_visible(&path, false);
            }
        }
        ctx.ui_set_visible(ROOT, true)
    }
}
impl Ui {
    // Scan-convert filled shapes into adjacent horizontal UI rectangles.
    fn polygon(&mut self, points: &[(i32, i32)], c: &str, stride: i32) {
        let low = points.iter().map(|p| p.1).min().unwrap_or(0);
        let high = points.iter().map(|p| p.1).max().unwrap_or(0);
        let mut cut = Vec::with_capacity(points.len());
        for y in (low..high).step_by(stride as usize) {
            cut.clear();
            for (&(ax, ay), &(bx, by)) in points.iter().zip(points.iter().cycle().skip(1)) {
                if (ay <= y) != (by <= y) {
                    cut.push(ax + (bx - ax) * (y - ay) / (by - ay));
                }
            }
            cut.sort_unstable();
            for pair in cut.chunks_exact(2) {
                self.block(pair[0], y, pair[1] - pair[0], stride, c, 0)
            }
        }
    }
    fn stroke(&mut self, a: (i32, i32), b: (i32, i32), c: &str, weight: i32, dash: bool) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if !dash && (dx == 0 || dy == 0) {
            self.block(
                a.0.min(b.0) - weight / 2,
                a.1.min(b.1) - weight / 2,
                dx.abs() + weight,
                dy.abs() + weight,
                c,
                1,
            );
            return;
        }
        let n = (dx.abs().max(dy.abs()) / if weight == 1 { 3 } else { 2 }).max(1);
        for i in 0..n {
            if dash && i % 6 >= 3 {
                continue;
            }
            let (x, y) = (a.0 + i * dx / n, a.1 + i * dy / n);
            let (u, v) = (a.0 + (i + 1) * dx / n, a.1 + (i + 1) * dy / n);
            self.block(
                x.min(u) - weight / 2,
                y.min(v) - weight / 2,
                (x - u).abs() + weight,
                (y - v).abs() + weight,
                c,
                1,
            );
        }
    }
    fn role_star(&mut self, x: i32, y: i32, points: i32) {
        // Native scan lines avoid missing star glyphs in fallback fonts.
        let fill = (points * 24 + 10) / 20;
        for (y0, y1, left, right) in [
            (0, 3, 11, 13),
            (3, 6, 10, 14),
            (6, 8, 9, 15),
            (8, 10, 0, 24),
            (10, 12, 2, 22),
            (12, 14, 4, 20),
            (14, 17, 6, 18),
            (17, 19, 5, 19),
            (19, 21, 5, 10),
            (19, 21, 14, 19),
            (21, 23, 4, 7),
            (21, 23, 17, 20),
        ] {
            let split = fill.clamp(left, right);
            self.block(x + left, y + y0, split - left, y1 - y0, "#ffce71ff", 0);
            self.block(x + split, y + y0, right - split, y1 - y0, "#394b64ff", 0);
        }
    }
    fn logo(&mut self) {
        let shape = [
            (3, 9),
            (12, 3),
            (34, 3),
            (29, 10),
            (14, 10),
            (9, 17),
            (13, 25),
            (23, 25),
            (26, 21),
            (16, 21),
            (20, 15),
            (36, 15),
            (31, 28),
            (24, 33),
            (8, 33),
            (0, 18),
        ];
        self.polygon(&shape.map(|(x, y)| (20 + x, 22 + y)), MINT, 1);
        self.left(65, 15, 170, 46, 26, TEXT, "Game Editor");
    }
}
impl View {
    fn frame(&self, u: &mut Ui, l: Locale, d: &Snapshot, index: usize) {
        let p = &d.members[index];
        u.block(0, 0, 238, 1040, "#111925ff", 12);
        u.block(237, 0, 1, 1040, LINE, 0);
        u.block(238, 0, 1642, 71, "#111925ff", 10);
        u.block(238, 70, 1642, 1, LINE, 0);
        u.logo();
        self.rail(u, l, d, index);
        if let Some(key) = self.notice.filter(|_| !self.editing()) {
            u.mid(
                13,
                795,
                212,
                29,
                18,
                if key == "rv_pending" { GOLD } else { MINT },
                l.text(key),
            );
            u.mid(
                13,
                824,
                212,
                28,
                16,
                SOFT,
                l.text(if key == "rv_pending" {
                    "rv_finish"
                } else {
                    "rv_save"
                }),
            );
        }
        u.block(18, 942, 202, 1, LINE, 0);
        if d.team_id.is_some() && !self.editing() && (self.quick_roster || self.tab == 3) {
            u.link(14, 894, 210, 43, l.text("cb_open"), Input::Club);
        }
        if let Some(k) = &d.crest {
            u.art(23, 960, 48, k, true)
        }
        u.left(
            79,
            954,
            149,
            36,
            19,
            TEXT,
            facts::club_name(d, l),
        );
        u.left(79, 989, 143, 21, 15, SOFT, date(self.date));
        self.header(u, l, d, p);
        u.frame(260, 86, 1596, 151, "#304355ff", PANEL, 13);
        // Restrained team-color wash behind the native player badge.
        for (i, c) in [
            "#18373fff",
            "#18343dff",
            "#17313bff",
            "#172f39ff",
            "#172b36ff",
            "#162834ff",
            "#162531ff",
            "#15212dff",
        ]
        .iter()
        .enumerate()
        {
            let x = 261 + 58 * i as i32;
            u.block(
                x,
                87,
                if i == 0 { 74 } else { 63 },
                149,
                c,
                if i == 0 { 12 } else { 0 },
            );
        }
        u.portrait(d, p);
        if let Some(k) = &d.crest {
            u.art(432, 98, 30, k, true)
        }
        let region = d
            .region
            .map(|id| super::region_label(l, id))
            .unwrap_or_default();
        let mut club = facts::club_name(d, l);
        if d.team_id.is_some() && !region.is_empty() {
            club.push_str("   /   ");
            club.push_str(&region);
        }
        u.left(471, 94, 293, 34, 18, SOFT, club);
        u.left(432, 125, 333, 56, 40, TEXT, comparison::display_name(d, p));
        let role = p
            .primary()
            .map(|j| {
                u.image(431, 191, 22, 22, POSITIONS[j]);
                lane(l, j)
            })
            .unwrap_or_default();
        let squad = match d.squad.as_str() {
            "Core" | "Sub" | "General" | "Prospect" | "Important" => l
                .text(&format!("contract_role_{}", d.squad.to_lowercase()))
                .to_owned(),
            _ => d.squad.clone(),
        };
        u.left(
            461,
            183,
            294,
            38,
            18,
            TEXT,
            [role, squad]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join("   ·   "),
        );
        u.block(771, 109, 1, 102, LINE, 0);
        if self.focus.is_none() || self.editing() {
            self.extremes(u, l, p);
        }
        let proposed = self.draft.as_ref().is_some_and(|dr| dr.sheet.is_none());
        let avg = p.average().map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into());
        let ovr = if proposed { "pf_draft" } else { "pf_ovr" };
        let mean = if proposed { "rv_draft_avg" } else { "rv_avg" };
        for (x, w, lab, val, col) in [
            (1400, 80, "comparison_age", optional(d.age), TEXT),
            (1488, 101, ovr, optional(p.core_ovr()), if proposed { VIOLET } else { MINT }),
            (1597, 112, mean, avg, TEXT),
            (1717, 116, "sort_potential", optional(d.potential), VIOLET),
        ] {
            let (edge, bg) = if lab == ovr {
                ("#2b5555ff", "#173336ff")
            } else {
                ("#314158ff", "#1c293bff")
            };
            u.frame(x, 113, w, 94, edge, bg, 10);
            u.mid(x + 2, 118, w - 4, 30, 17, SOFT, l.text(lab));
            u.mid(x + 2, 145, w - 4, 52, 33, col, val)
        }
        if self.draft.is_some() {
            self.draft_tabs(u, l, d);
            return;
        }
        if self.terms.is_some() || self.movement.is_some() {
            u.left(268, 259, 700, 49, 22, MINT, l.text("contracts"));
            u.left(1020, 259, 820, 49, 19, SOFT, l.text("rv_review_hint"));
            return;
        }
        let has = |section| d.fields.iter().any(|f| f.section == section && f.editable);
        let items = [
            ("stats", Input::Tab(0), true, self.tab <= 1),
            (
                "tab_traits",
                Input::Group(Section::Traits),
                has(Section::Traits),
                false,
            ),
            (
                "tab_hidden",
                Input::Group(Section::Hidden),
                has(Section::Hidden),
                false,
            ),
            ("positions", Input::Tab(2), true, self.tab == 2),
            (
                "tab_mastery",
                Input::Group(Section::Mastery),
                d.champs.iter().any(|m| m.floor.unwrap_or(0) <= m.value),
                false,
            ),
            (
                "comparison",
                Input::Tab(3),
                d.members.len() > 1,
                self.tab == 3,
            ),
            ("rv_progress", Input::Tab(4), true, self.tab == 4),
            ("contracts", Input::Tab(5), true, self.tab == 5),
            ("pf_details", Input::Tab(6), true, self.tab == 6),
        ];
        u.panel(260, 252, 1596, 60);
        for (i, (key, input, available, active)) in items.into_iter().enumerate() {
            let x = 267 + i as i32 * 176;
            if available {
                u.section(x, 259, 171, 46, l.text(key), active, input);
            } else {
                u.mid(
                    x,
                    259,
                    171,
                    49,
                    17,
                    SOFT,
                    l.text(if i == 5 { "rv_solo" } else { key }),
                );
            }
        }
    }

    fn extremes(&self, u: &mut Ui, l: Locale, p: &Member) {
        let mut ranked: Vec<_> = p
            .skills
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i, (*v)?)))
            .collect();
        ranked.sort_by_key(|(_, v)| Reverse(*v));
        for (r, label) in ["rv_high", "rv_low"].iter().enumerate() {
            let y = 116 + 51 * r as i32;
            let accent = if r == 0 { MINT } else { GOLD };
            u.left(795, y, 127, 39, 18, accent, l.text(label));
            let take = if r == 0 { 2 } else { 1 };
            for (i, (j, v)) in ranked.iter().take(take).enumerate() {
                let x = 936 + i as i32 * 227;
                u.block(
                    x,
                    y,
                    215,
                    39,
                    if r == 0 { "#1b4043ff" } else { "#403436ff" },
                    7,
                );
                u.mid(
                    x + 7,
                    y,
                    201,
                    39,
                    17,
                    accent,
                    format!("{}   {v}", skill(l, *j)),
                );
            }
            ranked.reverse()
        }
    }
    fn context(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        let x = 1444;
        u.panel(x, 328, 412, 140);
        u.image(x + 20, 348, 22, 22, "condition");
        u.left(x + 50, 342, 340, 34, 23, TEXT, l.text("status"));
        for (i, key) in ["stamina", "condition", "stress"].iter().enumerate() {
            let xx = x + 18 + i as i32 * 131;
            if i != 0 {
                u.block(xx - 14, 387, 1, 56, LINE, 0);
            }
            u.left(
                xx,
                383,
                120,
                27,
                17,
                SOFT,
                l.text(&format!("field.management.{key}")),
            );
            u.left(
                xx,
                411,
                118,
                39,
                27,
                if i == 1 {
                    MINT
                } else if i == 2 && d.status[i] == Some(100) {
                    GOLD
                } else {
                    TEXT
                },
                optional(d.status[i]),
            );
        }
        u.panel(x, 483, 412, 180);
        u.image(x + 20, 503, 22, 22, "champion_info");
        u.left(x + 50, 495, 203, 38, 23, TEXT, l.text("rv_mastery"));
        if !d.champs.is_empty() {
            u.link(
                x + 265,
                491,
                129,
                42,
                format!("{}  >", d.champs.len()),
                Input::Tab(4),
            );
        }
        if d.champs.is_empty() {
            u.mid(x + 10, 548, 391, 60, 19, SOFT, l.text("no_results"))
        }
        for (i, c) in d.champs.iter().take(4).enumerate() {
            let xx = x + 19 + i as i32 * 96;
            u.frame(xx, 541, 85, 104, "#304158ff", "#1b283aff", 10);
            u.art(xx + 17, 545, 52, &c.key, false);
            u.mid(xx + 1, 596, 83, 21, 13, TEXT, metric(&c.key));
            u.mid(
                xx + 2,
                616,
                81,
                26,
                19,
                if c.value >= 610 { VIOLET } else { MINT },
                score(c.value),
            );
        }
        u.panel(x, 678, 412, 191);
        u.image(x + 20, 693, 22, 22, "top");
        u.left(x + 50, 686, 196, 36, 23, TEXT, l.text("positions"));
        u.link(x + 255, 682, 139, 39, l.text("tip_view"), Input::Tab(2));
        let mut order = [0, 1, 2, 3, 4];
        order.sort_by_key(|&i| Reverse(p.roles[i]));
        for (i, &j) in order
            .iter()
            .filter(|&&j| p.roles[j].unwrap_or(0) > 0)
            .take(3)
            .enumerate()
        {
            let y = 721 + i as i32 * 30;
            u.image(x + 21, y + 4, 21, 21, POSITIONS[j]);
            u.left(x + 52, y, 126, 30, 18, TEXT, lane(l, j));
            if let Some(v) = p.roles[j] {
                for n in 0..5 {
                    let xx = x + 184 + n * 30;
                    u.role_star(xx, y + 3, (v as i32 - 20 * n).clamp(0, 20));
                }
            }
            u.mid(x + 343, y, 51, 30, 19, TEXT, optional(p.roles[j]));
        }
        u.block(x + 20, 814, 370, 1, LINE, 0);
        u.left(
            x + 20,
            823,
            288,
            31,
            17,
            SOFT,
            l.text("communication_languages"),
        );
        u.mid(x + 343, 823, 51, 31, 19, MINT, optional(d.communication));
        u.panel(x, 884, 412, 135);
        u.image(x + 20, 897, 22, 22, "contract_renew");
        u.left(x + 50, 890, 196, 36, 23, TEXT, l.text("contracts"));
        u.link(x + 255, 888, 139, 39, l.text("tip_view"), Input::Tab(5));
        let wage = d
            .wage
            .map(|n| l.format_decimal(n))
            .unwrap_or_else(|| "—".into());
        for (i, (key, val)) in [
            (
                "field.contract.end_date",
                if d.end.is_empty() {
                    "—".into()
                } else {
                    l.format_date(&d.end).into_owned()
                },
            ),
            ("weekly_salary", wage),
        ]
        .iter()
        .enumerate()
        {
            let y = 930 + i as i32 * 36;
            u.left(x + 20, y, 183, 31, 17, SOFT, l.text(key));
            u.mid(x + 207, y, 191, 31, 18, TEXT, val);
        }
    }
}
fn score(n: u16) -> String {
    if n % 10 == 0 {
        (n / 10).to_string()
    } else {
        format!("{:.1}", n as f64 / 10.)
    }
}

// Largest absolute difference on this radar only. A tie favors the first
// clockwise axis. Never invent a value for an incomplete shape.
fn strongest_gap(a: &[Option<f64>], b: &[Option<f64>]) -> Option<(usize, f64)> {
    if a.len() != b.len() {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
        let gap = x? - y?;
        if gap.abs() >= 0.05 && best.is_none_or(|(_, v)| gap.abs() > v.abs()) {
            best = Some((i, gap));
        }
    }
    best
}
fn point(center: (i32, i32), radius: f64, index: usize, count: usize) -> (i32, i32) {
    let a = TAU * index as f64 / count as f64;
    (
        center.0 + (a.sin() * radius).round() as i32,
        center.1 - (a.cos() * radius).round() as i32,
    )
}
fn series(center: (i32, i32), radius: f64, values: &[Option<f64>]) -> Option<Vec<(i32, i32)>> {
    values
        .iter()
        .enumerate()
        .map(|(i, v)| Some(point(center, radius * (*v)? / 100., i, values.len())))
        .collect()
}
impl View {
    fn chooser(&self, u: &mut Ui, l: Locale, d: &Snapshot, x: i32, y: i32) {
        let name = d
            .members
            .iter()
            .find(|m| Some(m.id) == self.compare)
            .map(|p| comparison::display_name(d, p))
            .unwrap_or_else(|| self.reference_label(l).to_owned());
        u.button(x, y, 44, 40, "<", false, Input::Compare(false));
        if d.members.len() > 1 && self.can_pick_peers() {
            u.block(x + 51, y, 202, 40, "#242e45ff", 6);
            u.hit(x + 51, y, 202, 40, Input::Tab(3));
            u.mid(x + 55, y, 194, 40, 17, VIOLET, name);
        } else {
            u.mid(x + 52, y, 203, 40, 19, VIOLET, name);
        }
        u.button(x + 260, y, 44, 40, ">", false, Input::Compare(true));
    }
    fn profile(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        if let Some(draft) = &self.draft {
            self.edit_panel(u, l, draft, p);
        } else {
            self.context(u, l, d, p);
        }
        u.panel(260, 328, 584, 691);
        u.panel(861, 328, 566, 691);
        if let Some(draft) = &self.draft {
            self.edit_rows(u, l, draft);
        } else {
            self.value_rows(u, l, d, p);
        }
        self.chart(u, l, d, p);
    }

    fn value_rows(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        let solo = d.members.len() < 2;
        let bars = solo || self.bars;
        let pos = self.tab == 2;
        let read = |m: &Member, i: usize| if pos { m.roles[i] } else { m.skills[i] };
        let title = |i| if pos { lane(l, i) } else { skill(l, i) };
        let dist = |i| stats(d.members.iter().map(|m| read(m, i)));
        u.image(283, 358, 23, 23, "chart");
        u.left(
            317,
            346,
            255,
            46,
            25,
            TEXT,
            l.text(if pos { "positions" } else { "rv_attributes" }),
        );
        if solo {
            u.mid(576, 352, 244, 39, 18, SOFT, l.text("rv_bars"));
        } else {
            u.button(
                576,
                352,
                244,
                39,
                l.text(if self.bars { "rv_bars" } else { "rv_range" }),
                false,
                Input::Toggle,
            );
        }
        u.left(
            284,
            407,
            215,
            31,
            16,
            SOFT,
            l.text(if pos { "position" } else { "rv_attribute" }),
        );
        u.mid(767, 407, 62, 31, 14, SOFT, l.text("rv_value"));
        {
            for (x, label) in [(511, "0"), (625, "50"), (734, "100")] {
                u.mid(x - 21, 407, 42, 31, 14, SOFT, label);
            }
        }
        for i in 0..if pos { 5 } else { 12 } {
            let y = 448 + i as i32 * 45;
            u.block(282, y, 538, 1, "#253143ff", 0);
            u.left(284, y, 207, 44, 18, TEXT, title(i));
            let v = read(p, i);
            let color = v.map(shade).unwrap_or(SOFT);
            u.mid(763, y, 66, 44, 23, color, optional(v));
            let cx = |n: f64| 511 + (n * 2.36).round() as i32;
            if bars {
                u.block(511, y + 18, 236, 8, "#344760ff", 4);
                if let Some(v) = v {
                    u.block(511, y + 18, cx(v as f64) - 511, 8, color, 4)
                }
            } else {
                u.block(511, y + 21, 236, 2, "#324259ff", 1);
                if let Some([a, _, b]) = dist(i) {
                    u.block(cx(a), y + 16, (cx(b) - cx(a)).max(3), 12, "#3e526bff", 6)
                }
                if let Some(v) = v {
                    let x = cx(v as f64);
                    u.block(x - 9, y + 13, 18, 18, INK, 9);
                    u.block(x - 7, y + 15, 14, 14, color, 7);
                }
            }
        }
        if pos {
            u.left(
                284,
                712,
                530,
                34,
                23,
                TEXT,
                l.text("communication_languages"),
            );
            let region = d
                .region
                .map(|j| super::region_label(l, j))
                .unwrap_or_else(|| "—".into());
            u.left(284, 771, 335, 37, 21, SOFT, region);
            u.mid(653, 771, 150, 37, 23, MINT, optional(d.communication));
        }
    }
    fn chart(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        let solo = d.members.len() < 2;
        u.image(886, 358, 24, 24, "statistics");
        u.left(920, 346, 281, 45, 25, TEXT, l.text("rv_profile"));
        let original = (self.draft.is_some() && self.show_original)
            .then(|| self.data.as_ref()?.members.iter().find(|m| m.id == p.id))
            .flatten();
        if self.draft.is_some() {
            u.button(
                1203,
                350,
                201,
                43,
                l.text(if original.is_some() {
                    "rv_hide_original"
                } else {
                    "rv_show_original"
                }),
                original.is_some(),
                Input::Original,
            );
        } else if !solo {
            u.button(
                1238,
                352,
                166,
                39,
                l.text("comparison"),
                false,
                Input::Tab(3),
            );
        }
        u.block(881, 407, 528, 48, INK, 9);
        for (i, key) in ["rv_core", "rv_style", "positions"].iter().enumerate() {
            if self.draft.as_ref().is_some_and(|d| d.sheet.is_some()) {
                u.mid(885, 411, 520, 40, 20, MINT, l.text("positions"));
                break;
            }
            if i == 2 && self.draft.is_some() {
                continue;
            }
            let (step, width) = if self.draft.is_some() {
                (262, 254)
            } else {
                (175, 166)
            };
            let x = 885 + step * i as i32;
            let selected = self.tab == i;
            if selected {
                u.block(x, 411, width, 40, "#243a52ff", 7);
            }
            u.mid(
                x + 3,
                411,
                width - 6,
                40,
                19,
                if selected { TEXT } else { SOFT },
                l.text(key),
            );
            u.hit(x, 411, width, 40, Input::Tab(i));
        }
        self.draw_radar(u, l, d, p, original, None);
    }

    // A single selected teammate has a local overlay in the table. Do not
    // change the independent profile reference until a column is selected.
    fn draw_radar(
        &self,
        u: &mut Ui,
        l: Locale,
        d: &Snapshot,
        p: &Member,
        original: Option<&Member>,
        paired: Option<&Member>,
    ) {
        let dx = if paired.is_some() { 429 } else { 0 };
        let solo = d.members.len() < 2;
        let mode = if paired.is_some() { 0 } else { self.tab };
        let pos = mode == 2;
        let read = |m: &Member, i: usize| if pos { m.roles[i] } else { m.skills[i] };
        let title = |i| if pos { lane(l, i) } else { skill(l, i) };
        let dist = |i| comparison::mean(d.members.iter().map(|m| read(m, i)));
        let ids = editing::axes(mode);
        let other = paired
            .or(original)
            .or_else(|| d.members.iter().find(|m| Some(m.id) == self.compare));
        let reference_color = if original.is_some() { GOLD } else { VIOLET };
        let a: Vec<_> = ids.iter().map(|&i| read(p, i).map(f64::from)).collect();
        let b: Vec<_> = ids
            .iter()
            .map(|&i| match other {
                Some(m) => read(m, i).map(f64::from),
                None => dist(i),
            })
            .collect();
        let center = (1144 + dx, 661);
        let rad = 139.;
        let n = ids.len();
        let poly = |scale: f64| {
            (0..n)
                .map(|i| point(center, rad * scale, i, n))
                .collect::<Vec<_>>()
        };
        let ring = |u: &mut Ui, v: &[(i32, i32)], c: &str, w: i32, dash: bool| {
            for i in 0..n {
                u.stroke(v[i], v[(i + 1) % n], c, w, dash)
            }
        };
        for r in (1..=5).rev() {
            u.polygon(
                &poly(r as f64 / 5.),
                if r % 2 == 0 { "#1e3045ff" } else { "#19283aff" },
                3,
            )
        }
        if let Some(v) = series(center, rad, &a) {
            u.polygon(&v, "#235568ff", 2)
        }
        // Five tonal intervals, plus a midpoint. Only the perimeter
        // and the halfway line need separate outlines on the native canvas.
        ring(u, &poly(1.), "#496079ff", 1, false);
        ring(u, &poly(0.5), "#3c536aff", 1, true);
        for v in poly(1.) {
            u.stroke(center, v, "#395469ff", 1, false)
        }
        if let Some(v) = series(center, rad, &b) {
            ring(u, &v, reference_color, 2, true)
        }
        if let Some(v) = series(center, rad, &a) {
            ring(u, &v, MINT, 3, false);
            for (x, y) in v {
                u.block(x - 7, y - 7, 14, 14, INK, 7);
                u.block(x - 5, y - 5, 10, 10, MINT, 5)
            }
        } else {
            u.mid(dx + 934, 654, 420, 36, 18, TEXT, l.text("rv_missing"))
        }
        for (i, &j) in ids.iter().enumerate() {
            let (x, y) = point(center, 174., i, n);
            let (x, y, w) = if (x - center.0).abs() < 5 {
                (x, y, 224)
            } else if pos {
                (if x < center.0 { 936 + dx } else { 1352 + dx }, y, 131)
            } else {
                (if x < center.0 { 945 + dx } else { 1343 + dx }, y, 148)
            };
            let t = if !pos && j == 1 {
                l.text("rv_dodge").into()
            } else if !pos && j == 2 {
                l.text("rv_aim").into()
            } else {
                title(j)
            };
            u.mid(x - w / 2, y - 23, w, 26, 16, TEXT, t);
            let value = optional(read(p, j));
            if let Some(draft) = self.draft.as_ref().filter(|d| !pos && d.changed(j)) {
                u.mid(
                    x - w / 2,
                    y + 4,
                    w,
                    26,
                    20,
                    MINT,
                    format!("{} → {value}", optional(draft.before[j])),
                );
            } else {
                u.mid(x - w / 2, y + 4, w, 26, 20, MINT, value);
            }
        }
        u.block(dx + 931, 872, 27, 4, MINT, 1);
        u.left(
            dx + 970,
            855,
            149,
            36,
            17,
            TEXT,
            if self.draft.is_some() {
                l.text("proposed").into()
            } else {
                super::short(&p.name, 13)
            },
        );
        if solo && original.is_none() {
            u.block(dx + 885, 943, 519, 1, LINE, 0);
            u.mid(dx + 885, 956, 519, 40, 18, SOFT, l.text("rv_solo"));
            return;
        }
        for j in 0..3 {
            u.block(dx + 1144 + j * 12, 872, 8, 3, reference_color, 1)
        }
        let reference = if original.is_some() {
            l.text("rv_original").to_owned()
        } else {
            other
                .map(|m| comparison::display_name(d, m))
                .unwrap_or_else(|| self.reference_label(l).to_owned())
        };
        u.left(dx + 1186, 855, 217, 36, 17, reference_color, reference);
        if let Some((index, gap)) = strongest_gap(&a, &b) {
            u.block(dx + 885, 894, 519, 39, "#202e41ff", 7);
            u.left(dx + 899, 894, 256, 39, 17, TEXT, title(ids[index]));
            u.mid(
                dx + 1159,
                894,
                102,
                39,
                19,
                if gap > 0. { MINT } else { GOLD },
                format!("{gap:+.1}"),
            );
            u.mid(dx + 1262, 894, 138, 39, 16, SOFT, l.text("rv_gap"));
        }
        u.block(dx + 885, 943, 519, 1, LINE, 0);
        if let Some(peer) = paired {
            u.mid(
                dx + 885,
                953,
                519,
                45,
                18,
                SOFT,
                format!("#{}  {}   −   #{}  {}", p.id, p.name, peer.id, peer.name),
            );
            return;
        }
        if original.is_some() {
            u.mid(dx + 885, 954, 519, 44, 18, GOLD, l.text("rv_original_hint"));
            return;
        }
        u.left(dx + 886, 956, 200, 40, 18, SOFT, l.text("rv_compare"));
        self.chooser(u, l, d, 1100, 956)
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(id: usize) -> Box<Snapshot> {
        let members = (0..12)
            .map(|i| Member {
                id: i,
                name: format!("Player {i}"),
                skills: [Some(75); 12],
                roles: [Some(80); 5],
            })
            .collect();
        let champs = (0..80)
            .map(|k| Mastery {
                key: format!("champ_{k}"),
                value: 790,
                sets: Some(0),
                floor: Some(390),
            })
            .collect();
        Box::new(Snapshot {
            id,
            members,
            champs,
            ..Default::default()
        })
    }
    #[test]
    fn signed_radar_gap_requires_two_complete_shapes_and_visible_difference() {
        let a = [Some(20.), Some(40.), Some(55.)];
        assert_eq!(
            strongest_gap(&a, &[Some(10.), Some(60.5), Some(55.)]),
            Some((1, -20.5))
        );
        assert_eq!(
            strongest_gap(&a, &[Some(0.), Some(60.), Some(55.)]),
            Some((0, 20.))
        );
        assert_eq!(strongest_gap(&a, &[Some(0.), Some(60.), None]), None);
        assert_eq!(strongest_gap(&a, &a[..2]), None);
        assert_eq!(strongest_gap(&a, &a), None);
        assert_eq!(strongest_gap(&[Some(2.)], &[Some(2.04)]), None);
    }
    #[test]
    fn ring_orientation_and_missing_axes() {
        assert_eq!(point((0, 0), 100., 0, 6), (0, -100));
        assert_eq!(point((0, 0), 100., 3, 6), (0, 100));
        assert_eq!(series((0, 0), 10., &[Some(50.), None]), None);
        assert_eq!(
            series((0, 0), 10., &[Some(50.), Some(0.)]),
            Some(vec![(0, -5), (0, 0)])
        );
    }
    #[test]
    fn overlay_does_not_target_current_player_or_an_old_slot() {
        let mut v = View::default();
        v.load(sample(0), None);
        assert_eq!(v.handle(Input::Page(false)), Some(11));
        assert_eq!(v.handle(Input::Player(55)), None);
        v.handle(Input::Compare(true));
        assert_eq!(v.compare, Some(1));
        v.handle(Input::Compare(false));
        assert_eq!(v.compare, None);
        v.slots = vec![Input::Toggle, Input::Page(true)];
        assert_eq!(v.resolve(Input::Slot(0)), Some(Input::Toggle));
        v.slots = vec![Input::Pin];
        assert_eq!(v.resolve(Input::Slot(0)), Some(Input::Pin));
        assert_eq!(v.resolve(Input::Slot(1)), None);
    }
    #[test]
    fn refresh_clamps_the_page_and_clears_departed_comparisons() {
        let mut view = View::default();
        view.load(sample(2), None);
        view.handle(Input::Compare(true));
        view.handle(Input::Tab(4));
        view.handle(Input::Toggle);
        let mut after = sample(2);
        after.members.retain(|p| p.id == 2);
        after.champs.truncate(3);
        view.load(after, None);
        assert_eq!(view.page, 0);
        assert_eq!(view.compare, None);
    }
    #[test]
    fn tracker_baseline_is_an_immutable_session_copy() {
        let mut v = View::default();
        v.load(sample(6), Some((2026, 1, 4)));
        v.handle(Input::Tab(4));
        v.handle(Input::Pin);
        v.handle(Input::Toggle);
        assert_eq!(v.page, 1);
        v.load(sample(8), None);
        assert_eq!(v.page, 0);
        let mut new = sample(6);
        new.champs[0].value = 740;
        v.load(new, Some((2026, 2, 4)));
        let m = v.mark.as_ref().unwrap();
        assert_eq!((m.id, m.day, m.rows["champ_0"].value), (6, Some((2026, 1, 4)), 790));
        assert!(View::default().mark.is_none());
        assert_eq!(score(790), "79");
        assert_eq!(score(735), "73.5");
    }
    #[test]
    fn solo_profile_hides_unavailable_controls_and_recovers_after_transfer() {
        let mut v = View::default();
        v.load(sample(0), None);
        v.handle(Input::Tab(3));
        let mut s = sample(0);
        s.members.truncate(1);
        v.load(s, None);
        assert_eq!(v.tab, 0);
        assert_eq!(v.handle(Input::Page(true)), None);
        v.handle(Input::Tab(3));
        assert_eq!(v.tab, 0);
        let data = v.data.as_ref().unwrap();
        for l in Locale::ALL {
            let mut ui = Ui::new(0.66);
            v.frame(&mut ui, l, data, 0);
            v.profile(&mut ui, l, data, &data.members[0]);
            assert!(!ui.buttons.iter().any(|(_, k)| matches!(
                k,
                Input::Page(_) | Input::Compare(_) | Input::Tab(3) | Input::Toggle
            )));
            assert!(!ui.labels.iter().any(|(_, s)| s == l.text("rv_mean")));
        }
        v.load(sample(0), None);
        assert_eq!(v.handle(Input::Page(true)), Some(1));
    }
    #[test]
    fn scaling_respects_both_dimensions_at_target_sizes() {
        for (w, h) in [
            (1920., 1080.),
            (1280., 720.),
            (1366., 768.),
            (1280., 1024.),
            (2560., 1080.),
        ] {
            let s = View::scaling(w, h);
            assert!(s <= 1. && s * 1880. <= w - 11. && s * 1040. <= h - 11.);
        }
    }
    #[test]
    fn all_tabs_fit_the_static_control_pool_in_all_locales() {
        let mut data = sample(0);
        data.members[0].name = "x}; #bad:label {".into();
        for l in Locale::ALL {
            for tab in 0..=4 {
                let v = View {
                    tab,
                    ..Default::default()
                };
                let mut u = Ui::new(1.);
                v.frame(&mut u, l, &data, 0);
                match tab {
                    3 => v.compare_table(&mut u, l, &data, 0),
                    4 => v.mastery(&mut u, l, &data),
                    _ => v.profile(&mut u, l, &data, &data.members[0]),
                };
                assert!(u.buttons.len() <= SLOTS);
                assert!(u.buttons.iter().any(|(_, key)| *key == Input::Back));
                assert!(!u.src.contains("#bad:label"));
                assert!(u.labels.iter().all(|(_, v)| !v.starts_with("rv_")));
                assert!(u.src.len() < 450_000);
            }
        }
    }
}
#[cfg(test)]
#[path = "roster_contract_tests.rs"]
mod contract_tests;

#[cfg(test)]
mod p57_regression {
    use super::*;
    #[test]
    fn p57_a_missing_team_name_does_not_turn_a_contracted_player_into_a_free_agent() {
        let d = Snapshot {
            id: 7, team_id: Some(42),
            members: vec![Member {id: 7, name: "Same".into(), ..Default::default()}],
            ..Default::default()
        };
        let v=View::default();
        let mut u=Ui::new(1.);
        v.frame(&mut u, Locale::English, &d, 0);
        assert!(!u.labels.iter().any(|(_, s)|s.contains(Locale::English.text("rv_free"))));
        assert!(u.labels.iter().any(|(_, s)|s.contains("#42")));
    }
}
