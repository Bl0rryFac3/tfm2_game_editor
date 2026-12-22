//! Read-only career snapshots and a local strategy board. Only explicit display preferences use a save key.
//! State is owned by the client generation. All indices below refer to cached
//! observations. Never use a board selection as an instruction to the server.
use super::*;
#[path = "activity.rs"]
mod activity;
use mod_api_stable::RecordKindV1 as K;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Do {
    Open,
    Tab(usize),
    Shift(bool),
    Action(usize),
    Row(usize),
    Reload,
}
#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    hp: usize,
    atk: usize,
    magic: usize,
    armor: usize,
    resist: usize,
}
#[derive(Clone, Debug, Default)]
struct Card {
    id: usize,
    name: String,
    team: Option<usize>,
    club: String,
    day: Date,
    roster: Vec<Member>,
    skill: [Option<u8>; 12],
    pool: BTreeMap<String, u16>,
    origin: Option<usize>,
}
impl Card {
    fn capture(s: &Snapshot, day: Date) -> Option<Self> {
        let m = s.members.iter().find(|m| m.id == s.id)?;
        if m.name.is_empty()
            || s.members.len() > 128
            || s.members.iter().filter(|m| m.id == s.id).count() != 1
        {
            return None;
        }
        Some(Self {
            id: s.id,
            name: m.name.clone(),
            team: s.team_id,
            club: s.team.clone(),
            day,
            roster: s.members.clone(),
            skill: m.skills,
            pool: s.champs.iter().map(|m| (m.key.clone(), m.value)).collect(),
            origin: s.facts.origin,
        })
    }
    fn label(&self) -> String {
        format!(
            "{} #{}  ·  {}  ·  {}",
            self.name,
            self.id,
            self.club,
            stamp(self.day)
        )
    }
    fn same(&self, c: &Self) -> bool {
        self.id == c.id && self.name == c.name && self.team == c.team && self.origin == c.origin
    }
}
fn stamp(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)
}
type Sample = (Date, [Option<u8>; 12]);
#[derive(Default)]
struct TrackLog {
    latest: Card,
    points: VecDeque<Sample>,
}
#[derive(Default)]
struct Series {
    id: usize,
    date: String,
    win: String,
    lose: String,
    score: String,
    sets: usize,
}
#[derive(Default, Debug)]
struct Board {
    moves: Vec<(String, u8)>,
    out: BTreeSet<String>,
    mode: u8,
}
impl Board {
    fn add(&mut self, key: &str) -> bool {
        if self.out.contains(key)
            || self.moves.iter().any(|(k, _)| k == key)
            || self.moves.iter().filter(|(_, m)| *m == self.mode).count() >= 5
        {
            return false;
        }
        self.moves.push((key.into(), self.mode));
        true
    }
    // Remove the chosen move AND every intervening answer. An answer must
    // never silently become an independent pick after its premise is removed.
    fn rewind(&mut self, i: usize) {
        if let Some((_, m)) = self.moves.get(i) {
            self.mode = *m;
            self.moves.truncate(i);
        }
    }
    fn exclude(&mut self, k: String) {
        if !self.out.remove(&k) {
            if let Some(i) = self.moves.iter().position(|(x, _)| *x == k) {
                self.rewind(i)
            }
            self.out.insert(k);
        }
    }
}
/// One round of the circle method, alternating home side between cycles.
/// None is a bye, never a real club with id zero.
fn round(n: usize, number: usize) -> Vec<(usize, usize)> {
    if !(2..=64).contains(&n) {
        return vec![];
    }
    let size = n + n % 2;
    let cycle = size - 1;
    let at = |i: usize| {
        if i == cycle {
            cycle
        } else {
            (i + number % cycle) % cycle
        }
    };
    (0..size / 2)
        .filter_map(|i| {
            let (a, b) = (at(i), at(cycle - i));
            if a >= n || b >= n {
                return None;
            }
            Some(
                if (number / cycle + i + if i == 0 { number % cycle } else { 0 }) % 2 == 0 {
                    (a, b)
                } else {
                    (b, a)
                },
            )
        })
        .collect()
}
/// Highest sum of observed core OVRs with one eligible athlete per role.
/// A 5-bit assignment mask prevents a flexible player filling two lanes.
fn lineup(roster: &[Member]) -> [Option<(usize, u8)>; 5] {
    type Line = [Option<(usize, u8)>; 5];
    let mut dp: [Option<(u16, Line)>; 32] = [None; 32];
    dp[0] = Some((0, [None; 5]));
    let mut seen = BTreeSet::new();
    for m in roster {
        if !seen.insert(m.id) {
            return [None; 5];
        }
        let Some(v) = m.core_ovr() else { continue };
        for mask in (0usize..32).rev() {
            let Some((score, line)) = dp[mask] else {
                continue;
            };
            for role in 0..5 {
                let next = mask | (1 << role);
                if next == mask || m.roles[role].unwrap_or(0) == 0 {
                    continue;
                }
                let s = score + u16::from(v);
                if dp[next].as_ref().is_none_or(|(old, _)| s > *old) {
                    let mut l = line;
                    l[role] = Some((m.id, v));
                    dp[next] = Some((s, l));
                }
            }
        }
    }
    dp.iter()
        .enumerate()
        .filter_map(|(i, e)| e.map(|(s, l)| ((i.count_ones(), s), l)))
        .max_by_key(|p| p.0)
        .map(|p| p.1)
        .unwrap_or([None; 5])
}
#[derive(Default)]
pub(in crate::client) struct Plan {
    logs: VecDeque<TrackLog>,
    selected: usize,
    last: Option<Date>,
    tab: usize,
    offset: usize,
    sheet: BTreeMap<String, Option<Sheet>>,
    old: Option<BTreeMap<String, Option<Sheet>>>,
    board: Board,
    teams: Vec<String>,
    league: usize,
    clubs: usize,
    cycles: usize,
    best: usize,
    number: usize,
    cards: usize,
    pinned: Option<Card>,
    games: Vec<Series>,
    archive_pending: Option<usize>,
    archive_message: Option<&'static str>,
    profile: activity::Profile,
    audit: VecDeque<activity::Entry>,
    feedback: Option<&'static str>,
}
impl Plan {
    pub(in crate::client) fn observe(&mut self, s: &Snapshot, day: Option<Date>) {
        let Some(d) = day else {
            self.logs.clear();
            self.selected = 0;
            self.pinned = None;
            return;
        };
        if self.last.is_some_and(|p| d < p) {
            *self = Self::default()
        }
        self.last = Some(d);
        let Some(c) = Card::capture(s, d) else { return };
        let mut track = self
            .logs
            .iter()
            .position(|x| x.latest.id == c.id)
            .and_then(|i| self.logs.remove(i))
            .filter(|x| x.latest.same(&c))
            .unwrap_or_default();
        if self
            .pinned
            .as_ref()
            .is_some_and(|v| v.id == c.id && !v.same(&c))
        {
            self.pinned = None
        }
        if track.points.front().is_some_and(|v| v.0 == d) {
            track.points.pop_front();
        }
        track.points.push_front((d, c.skill));
        track.points.truncate(24);
        track.latest = c;
        self.selected = 0;
        self.logs.push_front(track);
        self.logs.truncate(16);
        self.offset = 0;
    }
    // Keep observations in arrival order. Looking at a different player must
    // not promote or evict a record from the bounded history.
    fn next_track(&mut self) {
        self.selected = (self.selected + 1) % self.logs.len().max(1);
    }
    fn track(&self) -> Option<&TrackLog> {
        self.logs.get(self.selected)
    }
    fn forget(&mut self) {
        if let Some(t) = self.logs.remove(self.selected) {
            if self.pinned.as_ref().is_some_and(|v| v.id == t.latest.id) {
                self.pinned = None;
            }
        }
        self.selected %= self.logs.len().max(1);
    }
    fn refresh(&mut self, ctx: &StableClient<'_>) {
        if let Some((y, m, d, ..)) = ctx.game_time() {
            if self.last.is_some_and(|t| t > (y, m, d)) {
                *self = Self::default()
            }
        }
        if ctx.champion_roster_ready() != Some(false) {
            let mut now = BTreeMap::new();
            for k in ctx.champion_names() {
                let v = ctx.champion_brief(&k).map(|b| Sheet {
                    hp: b.stat.hp,
                    atk: b.stat.attack,
                    magic: b.stat.magic_power,
                    armor: b.stat.defence,
                    resist: b.stat.magic_resistance,
                });
                now.insert(k, v);
            }
            if now.is_empty() {
                self.sheet.clear();
                self.feedback = Some("p_wait");
            } else {
                if self.old.is_none() {
                    self.old = Some(now.clone())
                }
                if let Some(i) = self
                    .board
                    .moves
                    .iter()
                    .position(|(k, _)| !now.contains_key(k))
                {
                    self.board.rewind(i)
                }
                self.board.out.retain(|k| now.contains_key(k));
                self.sheet = now;
            }
        } else {
            self.sheet.clear();
            self.feedback = Some("p_wait");
        }
        self.offset = 0;
    }
    fn season(&mut self, ctx: &StableClient<'_>, next: bool) {
        let ids = ctx.record_ids(K::LeagueCompetition);
        if next {
            self.league += 1
        }
        self.league %= ids.len().max(1);
        self.number = 0;
        self.teams.clear();
        self.games.clear();
        self.archive_pending = None;
        self.archive_message = None;
        self.offset = 0;
        if self.tab == 5 {
            self.archive_pending = ids.get(self.league).copied();
            self.archive_message = Some(if self.archive_pending.is_some() {
                "loading"
            } else {
                crate::archive::UNAVAILABLE
            });
            return;
        }
        let Some(&id) = ids.get(self.league) else {
            return;
        };
        let read = |k, i, path: &str| {
            ctx.record_get_json(k, i, path)
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        };
        let Some(doc) = read(K::LeagueCompetition, id, "") else {
            return;
        };
        if let Some(rows) = doc["standings"].as_object() {
            let mut keys = rows
                .keys()
                .filter_map(|i| i.parse::<usize>().ok())
                .collect::<Vec<_>>();
            keys.sort_unstable();
            if keys.len() == rows.len() && (2..=64).contains(&keys.len()) {
                self.teams = keys
                    .iter()
                    .map(|&i| ctx.team_name(i).unwrap_or_else(|| format!("#{i}")))
                    .collect();
            }
        }
    }
    pub(super) fn archive_request(&self) -> Option<usize> {
        self.archive_pending
    }
    pub(in crate::client) fn archive_failed(&mut self) {
        self.archive_pending = None;
        self.games.clear();
        self.offset = 0;
        self.archive_message = Some(crate::archive::UNAVAILABLE);
    }
    pub(in crate::client) fn accept_archive(
        &mut self, report: crate::archive::Report, name: impl Fn(usize) -> Option<String>,
    ) -> bool {
        if self.tab != 5 || self.archive_pending != Some(report.league)
            || !report.valid_for(report.league)
        {
            return false;
        }
        self.archive_pending = None;
        self.offset = 0;
        self.archive_message = report.partial.then_some(if report.rows.is_empty() {
            crate::archive::UNAVAILABLE
        } else {
            "p_archive_partial"
        });
        self.games = report.rows.into_iter().map(|row| display_series(row, &name)).collect();
        true
    }
    fn n(&self) -> usize {
        if self.teams.is_empty() {
            self.clubs + 4
        } else {
            self.teams.len()
        }
    }
    fn rounds(&self) -> usize {
        (self.n() + self.n() % 2 - 1) * (self.cycles + 1)
    }
    fn keys(&self) -> Vec<String> {
        let mut names = self.sheet.keys().cloned().collect::<Vec<_>>();
        if self.tab == 3 {
            if let Some(prev) = self.old.as_ref().filter(|_| !self.sheet.is_empty()) {
                names.extend(
                    prev.keys()
                        .filter(|k| !self.sheet.contains_key(*k))
                        .cloned(),
                )
            }
        } else {
            names.retain(|k| {
                !self.board.out.contains(k) && !self.board.moves.iter().any(|(n, _)| n == k)
            });
            let opponent = self
                .board
                .moves
                .iter()
                .rev()
                .find(|(_, s)| *s == 1)
                .and_then(|(k, _)| self.sheet.get(k)?.as_ref());
            names.sort_by_key(|k| {
                let mastery = self.track().and_then(|h| h.latest.pool.get(k)).copied();
                let affinity = self.sheet.get(k).and_then(|s| fit(s.as_ref()?, opponent?));
                Reverse((affinity, mastery))
            });
        }
        names
    }
    fn pagesize(&self) -> usize {
        match self.tab {
            0 => self.track().map_or(0, |v| v.points.len()),
            1 | 3 => self.keys().len(),
            2 => self.n() / 2,
            5 => self.games.len(),
            6 => self.audit.len(),
            _ => 0,
        }
    }
    pub(super) fn run(&mut self, c: Do, ctx: &mut StableClient<'_>) {
        self.feedback = None;
        match c {
            Do::Open | Do::Reload => {
                self.refresh(ctx);
                self.profile.load(ctx);
                if c == Do::Open {
                    self.tab = self.profile.landing();
                }
                if matches!(self.tab, 2 | 5) {
                    self.season(ctx, false)
                }
            }
            Do::Tab(i) => {
                self.tab = i;
                if matches!(i, 1 | 3) {
                    self.refresh(ctx);
                }
                self.offset = 0;
                if matches!(i, 2 | 5) {
                    self.season(ctx, false)
                }
            }
            Do::Shift(b) => {
                self.offset = if b {
                    (self.offset + 7).min(self.pagesize().saturating_sub(1) / 7 * 7)
                } else {
                    self.offset.saturating_sub(7)
                };
            }
            Do::Row(i) => {
                let Some(k) = self.keys().get(self.offset + i).cloned() else {
                    return;
                };
                if self.tab == 3 && self.sheet.contains_key(&k) {
                    self.board.exclude(k.clone())
                }
                if self.tab == 1 && !self.board.add(&k) {
                    self.feedback = Some("p_full")
                }
                self.offset = self.offset.min(self.pagesize().saturating_sub(1) / 7 * 7);
            }
            Do::Action(i) => {
                if self.tab == 7 {
                    self.feedback = Some(if self.profile.update(ctx, i) {
                        "p_persist"
                    } else {
                        "p_no_write"
                    });
                    return;
                }
                match (self.tab, i) {
                    (0, 0) => self.next_track(),
                    (0, 1) | (4, 0) => self.pinned = self.track().map(|t| t.latest.clone()),
                    (0, 2) => {
                        self.forget();
                    }
                    (1, 0..=2) => self.board.mode = i as u8,
                    (1, 3) => self.board.rewind(self.board.moves.len().saturating_sub(1)),
                    (1, 4) => self.board.moves.clear(),
                    (1, 5..) => self.board.rewind(i - 5),
                    (2, 0) | (5, 0) => self.season(ctx, true),
                    (2, 1) => {
                        self.cycles = (self.cycles + 1) % 4;
                        self.number = 0
                    }
                    (2, 2) => self.best = (self.best + 1) % 3,
                    (2, 3) => self.cards = (self.cards + 1) % 6,
                    (2, 4) => self.number = (self.number + 1) % self.rounds(),
                    (2, 5) => {
                        self.teams.clear();
                        self.clubs = (self.clubs + 1) % 17;
                        self.number = 0
                    }
                    (3, 0) => self.board.out.clear(),
                    (3, 1) if !self.sheet.is_empty() => self.old = Some(self.sheet.clone()),
                    (4, 1) => self.pinned = None,
                    _ => {}
                }
                self.offset = 0;
            }
        }
    }
}
fn display_series(row: crate::archive::ResultRow, name: impl Fn(usize) -> Option<String>) -> Series {
    let team = |id| name(id).unwrap_or_else(|| format!("#{id}"));
    Series {
        id: row.id, date: row.date, win: team(row.winner), lose: team(row.loser),
        score: format!("{}–{}", row.won, row.lost), sets: row.refs,
    }
}
#[cfg(test)]
fn series(id: usize, m: &Value, name: impl Fn(usize) -> Option<String>) -> Option<Series> {
    crate::archive::completed(id, m).map(|row| display_series(row, name))
}
fn fit(s: &Sheet, enemy: &Sheet) -> Option<bool> {
    if enemy.armor == enemy.resist || s.atk == s.magic {
        return None;
    }
    Some((enemy.armor < enemy.resist) == (s.atk > s.magic))
}
fn event(cmd: Do) -> Input {
    W(Command::Plan(cmd))
}
const TABS: &[&str] = &[
    "p_history",
    "p_draft",
    "p_format",
    "p_pool",
    "p_scrim",
    "p_records",
    "p_activity",
    "p_prefs",
];
impl Plan {
    pub(super) fn draw(&self, u: &mut Ui, l: Locale) {
        use Do::*;
        let t = |k| l.text(k);
        u.logo();
        u.button(268, 14, 300, 46, t("ws_title"), false, W(Home));
        u.left(593, 10, 641, 52, 26, TEXT, t("p_title"));
        u.button(1260, 14, 235, 46, t("refresh"), false, event(Reload));
        u.button(1512, 14, 327, 46, t("roster_source"), false, W(Dashboard));
        for (i, k) in TABS.iter().enumerate() {
            u.button(
                40 + i as i32 * 225,
                89,
                217,
                60,
                t(k),
                i == self.tab,
                event(Tab(i)),
            )
        }
        u.panel(40, 175, 1800, 142);
        u.heading(
            68,
            182,
            1180,
            61,
            32,
            if matches!(self.tab, 0 | 1 | 4) {
                self.track()
                    .map(|v| self.profile.label(&v.latest))
                    .unwrap_or_else(|| t("p_empty").into())
            } else {
                t(TABS[self.tab]).into()
            },
        );
        u.left(
            69,
            245,
            1722,
            53,
            23,
            SOFT,
            t([
                "p_meta",
                "p_pick",
                "p_schedule",
                "p_sheet",
                "p_team",
                "p_replay",
                "p_log_hint",
                "p_pref_hint",
            ][self.tab]),
        );
        if self.tab == 0 {
            if let Some(log) = self.track().filter(|l| l.points.len() > 1) {
                let mut previous = None;
                let width = 394;
                let steps = log.points.len() as i32 - 1;
                u.left(1255, 181, 89, 61, 20, SOFT, "OVR");
                u.stroke((1360, 236), (1360 + width, 236), SOFT, 1, false);
                for (i, (_, skills)) in log.points.iter().rev().enumerate() {
                    let value = Member {
                        skills: *skills,
                        ..Default::default()
                    }
                    .core_ovr();
                    let point = value.map(|n| {
                        (
                            1360 + i as i32 * width / steps,
                            235 - i32::from(n) * 46 / 100,
                        )
                    });
                    if let (Some(a), Some(b)) = (previous, point) {
                        u.stroke(a, b, VIOLET, 2, false)
                    }
                    if let Some((x, y)) = point {
                        u.block(x - 4, y - 4, 8, 8, MINT, 4)
                    }
                    previous = point;
                }
            }
        } else {
            let total = match self.tab {
                1 => format!(
                    "A   {} / 5      B   {} / 5      ×   {} / 5",
                    self.board.moves.iter().filter(|(_, m)| *m == 0).count(),
                    self.board.moves.iter().filter(|(_, m)| *m == 1).count(),
                    self.board.moves.iter().filter(|(_, m)| *m == 2).count()
                ),
                2 => format!("{}    × {}", t("teams"), self.n()),
                3 => format!(
                    "{} / {}",
                    self.sheet.len().saturating_sub(self.board.out.len()),
                    self.sheet.len()
                ),
                5 if self.archive_message.is_some() && self.games.is_empty() =>
                    format!("{}   —", t("p_series")),
                5 => format!("{}   {}", t("p_series"), self.games.len()),
                6 => format!("{} / 48", self.audit.len()),
                _ => String::new(),
            };
            u.mid(1322, 190, 464, 49, 24, MINT, total)
        }
        u.panel(40, 337, 1800, 625);
        let action = |u: &mut Ui, i: usize, label: String, active: bool, n: i32| {
            let w = 1740 / n;
            u.button(
                72 + i as i32 * w,
                361,
                w - 12,
                53,
                label,
                active,
                event(Action(i)),
            );
        };
        let row = |u: &mut Ui, i: usize, label: String, desc: String, c: &str| {
            let y = 443 + i as i32 * 61;
            if i % 2 == 0 && self.profile.striped() {
                u.block(69, y, 1740, 58, "#1b2638ff", 6)
            }
            u.left(88, y, 826, 58, 23, TEXT, label);
            u.left(951, y, 830, 58, 23, c, desc);
        };
        let club = |i: usize| {
            self.teams
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("{} {}", t("teams"), i + 1))
        };
        match self.tab {
            0 => {
                for (i, k) in ["p_next", "p_pin", "p_forget"].iter().enumerate() {
                    action(u, i, t(k).into(), false, 3)
                }
                if let Some(log) = self.track() {
                    let points = &log.points;
                    for (i, (day, skills)) in points.iter().skip(self.offset).take(7).enumerate() {
                        let current = Member {
                            skills: *skills,
                            ..Default::default()
                        };
                        let ovr = current
                            .core_ovr()
                            .map_or_else(|| "—".into(), |v| v.to_string());
                        let avg = current
                            .average()
                            .map_or_else(|| "—".into(), |v| format!("{v:.2}"));
                        let mut diffs = Vec::new();
                        if let Some((_, prev)) = points.get(self.offset + i + 1) {
                            for (j, key) in PLAYER_STATS.iter().enumerate() {
                                if let (Some(a), Some(b)) = (skills[j], prev[j]) {
                                    if a != b {
                                        diffs.push(format!(
                                            "{} {:+}",
                                            l.field_label(&format!("field.stat.{key}")),
                                            i16::from(a) - i16::from(b)
                                        ));
                                    }
                                }
                            }
                        }
                        let hint = if self.offset + i + 1 == points.len() {
                            t("p_base").into()
                        } else if diffs.is_empty() {
                            "—".into()
                        } else {
                            let n = diffs.len();
                            diffs.truncate(3);
                            format!("{}  ({n})", diffs.join("   "))
                        };
                        row(
                            u,
                            i,
                            format!("{}        OVR   {ovr}      ·      Ø   {avg}", stamp(*day)),
                            hint,
                            MINT,
                        );
                    }
                }
            }
            1 | 3 => {
                if self.tab == 1 {
                    for (i, k) in ["p_a", "p_b", "p_ban", "p_back", "reset"]
                        .iter()
                        .enumerate()
                    {
                        action(u, i, t(k).into(), self.board.mode as usize == i, 5)
                    }
                    let keys = self.keys();
                    for (i, k) in keys.iter().skip(self.offset).take(7).enumerate() {
                        let y = 443 + i as i32 * 61;
                        let score = self
                            .track()
                            .and_then(|p| p.latest.pool.get(k))
                            .map_or("—".into(), |v| format!("{:.1}", f64::from(*v) / 10.));
                        u.button(
                            135,
                            y,
                            602,
                            53,
                            format!("+   {}     ·     {score}", metric(k)),
                            false,
                            event(Row(i)),
                        );
                        u.art(76, y + 2, 48, k, false);
                        if let Some(v) = self.sheet[k].as_ref() {
                            u.left(
                                760,
                                y,
                                370,
                                53,
                                21,
                                SOFT,
                                format!("ATK {}    AP {}", v.atk, v.magic),
                            )
                        }
                    }
                    for (i, (key, mode)) in self.board.moves.iter().enumerate() {
                        let y = 440 + i as i32 % 8 * 53;
                        let s = ["A", "B", "×"][*mode as usize];
                        u.button(
                            1148 + i as i32 / 8 * 331,
                            y,
                            320,
                            46,
                            format!("{}   {s}   {}", i + 1, metric(key)),
                            *mode == 0,
                            event(Action(i + 5)),
                        );
                    }
                } else {
                    action(
                        u,
                        0,
                        format!("{}  ·  {}", t("p_all"), self.board.out.len()),
                        false,
                        2,
                    );
                    action(u, 1, t("p_mark").into(), false, 2);
                    for (i, key) in self.keys().iter().skip(self.offset).take(7).enumerate() {
                        let y = 443 + i as i32 * 61;
                        let prev = self.old.as_ref().and_then(|m| m.get(key));
                        let now = self.sheet.get(key);
                        let sign = if prev.is_none() {
                            "+"
                        } else if now.is_none() {
                            "−"
                        } else if prev != now {
                            "Δ"
                        } else {
                            "="
                        };
                        if now.is_some() {
                            u.art(76, y + 2, 48, key, false);
                            u.button(
                                135,
                                y,
                                546,
                                54,
                                format!("{sign}    {}", metric(key)),
                                !self.board.out.contains(key),
                                event(Row(i)),
                            )
                        } else {
                            u.left(
                                93,
                                y,
                                552,
                                54,
                                21,
                                GOLD,
                                format!("{sign}    {}", metric(key)),
                            )
                        }
                        let value = now
                            .and_then(|x| x.as_ref())
                            .map(|s| {
                                format!(
                                    "HP {}      ATK {}      AP {}      DEF {}      MR {}",
                                    s.hp, s.atk, s.magic, s.armor, s.resist
                                )
                            })
                            .unwrap_or_else(|| "—".into());
                        u.left(
                            737,
                            y,
                            1030,
                            54,
                            24,
                            if sign == "=" { SOFT } else { MINT },
                            value,
                        );
                    }
                }
            }
            2 => {
                let n = self.n();
                let count = self.rounds() * (n / 2);
                for (i, label) in [
                    format!("{} #{}", t("p_league"), self.league + 1),
                    format!("{} ×{}", t("p_cycle"), self.cycles + 1),
                    format!("Bo{}", 2 * self.best + 1),
                    format!("{} {}", t("p_cards"), self.cards),
                    format!("{} {}/{}", t("p_round"), self.number + 1, self.rounds()),
                    format!("{}  {n}", t("p_mock")),
                ]
                .into_iter()
                .enumerate()
                {
                    action(u, i, label, false, 6)
                }
                for (i, (a, b)) in round(n, self.number)
                    .into_iter()
                    .skip(self.offset)
                    .take(7)
                    .enumerate()
                {
                    row(u, i, club(a), format!("vs    {}", club(b)), VIOLET)
                }
                u.left(
                    88,
                    879,
                    1100,
                    56,
                    21,
                    MINT,
                    format!(
                        "{}  {count}    ·    {}  ≤ {}    ·    {}  ≤ {}",
                        t("p_series"),
                        t("p_sets"),
                        count * (2 * self.best + 1),
                        t("p_cards"),
                        count * 2 * self.cards
                    ),
                );
            }
            4 => {
                action(u, 0, t("p_pin").into(), false, 2);
                action(u, 1, t("reset").into(), false, 2);
                if let (Some(a), Some(b)) = (self.pinned.as_ref(), self.track().map(|v| &v.latest))
                {
                    row(u, 0, a.label(), b.label(), VIOLET);
                    let (al, bl) = (lineup(&a.roster), lineup(&b.roster));
                    let mut total = 0i16;
                    let mut complete = true;
                    for (i, pos) in POSITIONS.iter().enumerate() {
                        let val = |c: &Card, p: Option<(usize, u8)>| {
                            p.and_then(|(id, v)| {
                                Some(format!(
                                    "{} #{id}   ·   {v}",
                                    c.roster.iter().find(|r| r.id == id)?.name
                                ))
                            })
                            .unwrap_or_else(|| "—".into())
                        };
                        let gap = if let (Some((_, x)), Some((_, y))) = (al[i], bl[i]) {
                            let v = x as i16 - y as i16;
                            total += v;
                            format!("{v:+}")
                        } else {
                            complete = false;
                            "—".into()
                        };
                        row(
                            u,
                            i + 1,
                            format!(
                                "{}    ·    {}",
                                l.field_label(&format!("field.position.{pos}")),
                                val(a, al[i])
                            ),
                            format!("{}       A − B   {gap}", val(b, bl[i])),
                            SOFT,
                        )
                    }
                    row(
                        u,
                        6,
                        "Σ OVR     A − B".into(),
                        if complete {
                            format!("{total:+}")
                        } else {
                            "—".into()
                        },
                        MINT,
                    )
                } else {
                    u.mid(75, 567, 1710, 92, 25, SOFT, t("p_compare"))
                }
            }
            5 => {
                action(
                    u,
                    0,
                    format!("{} #{}", t("p_league"), self.league + 1),
                    false,
                    3,
                );
                if self.games.is_empty() {
                    u.mid(76, 557, 1700, 92, 25, SOFT, t(self.archive_message.unwrap_or("p_no_games")))
                }
                for (i, g) in self.games.iter().skip(self.offset).take(7).enumerate() {
                    row(
                        u,
                        i,
                        format!("{}   #{}    ·    {}", g.date, g.id, g.win),
                        format!(
                            "{}    {}     ·    {}   {}",
                            g.score,
                            g.lose,
                            t("p_replays"),
                            g.sets
                        ),
                        MINT,
                    )
                }
            }
            6 => self.recent(u, l),
            7 => self.preferences(u, l),
            _ => {}
        }
        let total = self.pagesize();
        if self.tab != 2 {
            u.left(
                81,
                875,
                1072,
                52,
                21,
                SOFT,
                (if self.tab == 5 && !self.games.is_empty() {
                    self.archive_message
                } else {
                    self.feedback
                })
                    .map(t)
                    .unwrap_or_else(|| if self.tab == 7 { "" } else { t("p_local") }),
            )
        }
        if total > 7 {
            u.button(1300, 882, 92, 52, "‹", false, event(Shift(false)));
            u.mid(
                1400,
                882,
                260,
                52,
                21,
                SOFT,
                format!("{} / {}", self.offset / 7 + 1, total.div_ceil(7)),
            );
            u.button(1667, 882, 126, 52, "›", false, event(Shift(true)));
        }
    }
}
#[cfg(test)]
mod checks {
    use super::*;
    fn sample(id: usize) -> Snapshot {
        Snapshot {
            id,
            team_id: Some(9),
            members: vec![Member {
                id,
                name: "Twin".into(),
                skills: [Some(60); 12],
                roles: [Some(80); 5],
            }],
            ..Default::default()
        }
    }
    #[test]
    fn long_history_browsing_does_not_change_eviction_or_pins() {
        let mut p = Plan::default();
        for i in 0..4800 {
            p.observe(
                &sample(i % 16),
                Some((
                    2026 + (i / 336) as i32,
                    (i / 28 % 12 + 1) as u32,
                    (i % 28 + 1) as u32,
                )),
            );
            for _ in 0..(i % 7) {
                p.next_track();
            }
        }
        assert_eq!(p.logs.len(), 16);
        assert!(p.logs.iter().all(|t| t.points.len() == 24));
        p.observe(&sample(25), Some((2050, 1, 1)));
        assert!(p.logs.iter().all(|t| t.latest.id != 0));
        p.next_track();
        p.pinned = Some(p.track().unwrap().latest.clone());
        p.forget();
        assert!(p.pinned.is_none());
        for _ in 0..20 {
            p.next_track();
            p.forget();
        }
        assert!(p.track().is_none());
    }
    #[test]
    fn archive_delayed_reply_cannot_fill_another_league_or_reappear_after_failure() {
        use crate::archive::{Report, ResultRow, UNAVAILABLE};
        let mut p = Plan { tab: 5, archive_pending: Some(7), offset: 7, ..Default::default() };
        let mut answer = Report { league: 6, rows: vec![ResultRow {
            id: 97, date: "2026-02-12".into(), winner: 0, loser: 1, won: 3, lost: 1, refs: 4,
        }], partial: true };
        assert!(!p.accept_archive(answer.clone(), |_| panic!()));
        answer.league = 7;
        assert!(p.accept_archive(answer.clone(), |id| (id == 0).then(|| "Club".into())));
        assert_eq!(p.offset, 0);
        assert_eq!(p.games[0].win, "Club");
        assert_eq!(p.games[0].lose, "#1");
        assert_eq!(p.archive_message, Some("p_archive_partial"));
        p.archive_failed();
        assert_eq!(p.archive_message, Some(UNAVAILABLE));
        assert!(p.games.is_empty());
        assert!(!p.accept_archive(answer, |_| panic!()));
    }
    #[test]
    fn archive_rejects_impossible_calendar_entries() {
        let mut d = serde_json::json!({"id":0,"date":"2026-02-29","replays":[],"running_state":{"End":{"winner":0,"loser":3,"team1_score":1,"team2_score":0}}});
        assert!(series(0, &d, |_| None).is_none());
        d["date"] = "2028-02-29".into();
        assert!(series(0, &d, |_| None).is_some());
    }
    #[test]
    fn identical_names_do_not_join_histories() {
        let mut p = Plan::default();
        for id in [2, 3, 2] {
            p.observe(&sample(id), Some((2026, 2, 3)))
        }
        assert_eq!(p.logs.len(), 2);
        assert_eq!(p.logs[0].points.len(), 1);
        let mut s = sample(2);
        s.team_id = None;
        p.observe(&s, Some((2026, 2, 4)));
        assert_eq!(p.logs[0].points.len(), 1);
    }
    #[test]
    fn clock_rewind_and_changed_generation_drop_history() {
        let mut p = Plan::default();
        for id in 0..22 {
            p.observe(&sample(id), Some((2026, 1, 1)))
        }
        assert_eq!(p.logs.len(), 16);
        for n in 1..=29 {
            p.observe(&sample(21), Some((2026, 1, n)))
        }
        assert_eq!(p.logs[0].points.len(), 24);
        p.pinned = Some(p.logs[0].latest.clone());
        p.observe(&sample(21), Some((2026, 1, 2)));
        assert!(p.pinned.is_none());
        assert_eq!(p.logs.len(), 1);
        assert_eq!(p.logs[0].points.len(), 1);
        p.observe(&sample(0), None);
        assert!(p.logs.is_empty());
    }
    #[test]
    fn board_removes_followups_and_blocked_moves() {
        let mut b = Board::default();
        assert!(b.add("one"));
        assert!(!b.add("one"));
        b.mode = 1;
        assert!(b.add("two"));
        b.mode = 2;
        assert!(b.add("three"));
        b.rewind(1);
        assert_eq!(b.moves.len(), 1);
        assert_eq!(b.mode, 1);
        b.exclude("one".into());
        assert!(b.moves.is_empty());
        assert!(!b.add("one"));
    }
    #[test]
    fn schedule_handles_every_bye_and_home_away_mirror() {
        for n in 2..=64 {
            let mut pairs = BTreeSet::new();
            let rounds = n + n % 2 - 1;
            for i in 0..rounds {
                let mut ids = BTreeSet::new();
                for ((a, b), (d, c)) in round(n, i).into_iter().zip(round(n, i + rounds)) {
                    assert!(ids.insert(a) && ids.insert(b));
                    assert_eq!((a, b), (c, d));
                    assert!(pairs.insert((a.min(b), a.max(b))));
                }
                assert_eq!(ids.len(), n - n % 2);
            }
            assert_eq!(pairs.len(), n * (n - 1) / 2);
        }
    }
    #[test]
    fn matching_uses_each_player_once_even_when_the_first_is_flexible() {
        let mut ms = (0..5)
            .map(|i| sample(i).members[0].clone())
            .collect::<Vec<_>>();
        for (i, m) in ms.iter_mut().enumerate().skip(1) {
            m.roles = [None; 5];
            m.roles[i - 1] = Some(20)
        }
        let a = lineup(&ms);
        assert_eq!(a[4], Some((0, 60)));
        assert_eq!(a[0], Some((1, 60)));
        ms[3].skills[0] = None;
        assert_eq!(lineup(&ms).iter().flatten().count(), 4);
        ms.push(ms[0].clone());
        assert_eq!(lineup(&ms), [None; 5]);
    }
    #[test]
    fn records_match_identity_and_ignore_incomplete_states() {
        let mut m = serde_json::json!({"id":4,"date":"2026-02-13T16:00:00","replays":[4,5,6],"running_state":{"End":{"winner":10,"loser":2,"team1_score":1,"team2_score":2}}});
        assert!(series(5, &m, |_| None).is_none());
        let g = series(4, &m, |_| None).unwrap();
        assert_eq!(g.score, "2–1");
        assert_eq!(g.sets, 3);
        m["running_state"] = "Wait".into();
        assert!(series(4, &m, |_| None).is_none());
    }
    #[test]
    fn champion_order_uses_selected_opponent_and_exclusions() {
        let mut p = Plan::default();
        p.tab = 1;
        p.sheet.insert(
            "a".into(),
            Some(Sheet {
                atk: 55,
                ..Default::default()
            }),
        );
        p.sheet.insert(
            "b".into(),
            Some(Sheet {
                magic: 55,
                ..Default::default()
            }),
        );
        p.sheet.insert(
            "c".into(),
            Some(Sheet {
                armor: 45,
                resist: 22,
                ..Default::default()
            }),
        );
        p.board.mode = 1;
        p.board.add("c");
        assert_eq!(p.keys(), ["b", "a"]);
        p.board.exclude("b".into());
        assert_eq!(p.keys(), ["a"]);
    }
    #[test]
    fn every_tab_has_disjoint_targets_across_scales_and_locales() {
        let mut s = State::default();
        s.studio.page = Page::Lab;
        s.plan.observe(&sample(3), Some((2026, 1, 1)));
        s.plan.pinned = Some(s.plan.logs[0].latest.clone());
        for i in 0..40 {
            s.plan.sheet.insert(format!("champ{i}"), None);
        }
        for i in 0..15 {
            s.plan.board.mode = i / 5;
            s.plan.board.add(&format!("champ{i}"));
        }
        for tab in 0..TABS.len() {
            s.plan.tab = tab;
            for l in Locale::ALL {
                s.locale = l;
                for scale in [0.53, 0.67, 0.72, 1.0] {
                    let mut u = Ui::new(scale);
                    s.studio_panel(&mut u);
                    assert!(u.buttons.len() <= SLOTS);
                    for (i, &[x, y, w, h]) in u.rects.iter().enumerate() {
                        assert!(
                            x >= 0 && x + w <= 1880 && y >= 0 && y + h <= 1040 && w > 0 && h > 0
                        );
                        for &[a, b, c, d] in &u.rects[i + 1..] {
                            assert!(
                                x >= a + c || a >= x + w || y >= b + d || b >= y + h,
                                "tab {tab} {x},{y},{w},{h} versus {a},{b},{c},{d}"
                            );
                        }
                    }
                }
            }
        }
    }
}
