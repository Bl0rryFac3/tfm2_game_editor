//! Design A · player-specific rules, directory and verified career links.
use super::super::{PendingKind, State};
use super::*;
use crate::protocol::Request;
use crate::support::{Command, Options, Panel, Team};
use Input::Support as B;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Cmd {
    Open,
    Back,
    Section(u8),
    Toggle(usize),
    Review,
    Start,
    Cancel,
    Stop,
    Undo,
    ConfirmUndo,
    Region(bool),
    League(bool),
    Page(bool),
    Club(usize),
}
pub(super) struct Page {
    data: Box<Panel>,
    options: Options,
    tab: u8,
    region: usize,
    league: usize,
    page: usize,
    undo: bool,
    seen: std::collections::BTreeSet<usize>,
}
impl View {
    pub(in crate::client) fn support_failed(&mut self, warning: Option<&'static str>) {
        if let Some(page) = &mut self.journal {
            // A timeout may mean the host accepted a change. Require a new read.
            page.data.reviewed = None;
            page.data.running = None;
            page.data.undo = false;
            page.data.available = false;
            page.data.ticket = 0;
            page.options = Options::default();
            page.tab = 0;
            page.page = 0;
            page.undo = false;
            page.data.alert = true;
            page.data.blocked = warning == Some("rollback_failed_restore_backup");
        }
    }
    pub(in crate::client) fn install_panel(&mut self, data: Box<Panel>) -> bool {
        if self.editing() || self.tab != 6 {
            return false;
        }
        let tab = self.journal.as_ref().map_or(0, |j| j.tab);
        let page = Page {
            options: data.reviewed.unwrap_or_default(),
            data,
            tab,
            region: 0,
            league: 0,
            page: 0,
            undo: false,
            seen: Default::default(),
        };
        if !self.data.as_ref().is_some_and(|d| page.matches(d)) {
            return false;
        }
        self.journal = Some(page);
        true
    }
}
impl State {
    pub(in crate::client) fn support_action(&mut self, ctx: &mut StableClient<'_>, cmd: Cmd) {
        let v = &mut self.roster;
        if v.editing() || v.tab != 6 {
            return;
        }
        let Some(d) = v.data.as_ref() else { return };
        let id = d.id;
        self.dirty = true;
        let q = match cmd {
            Cmd::Open => Command::Read,
            Cmd::Back => {
                v.journal = None;
                return;
            }
            _ => {
                let Some(j) = v.journal.as_mut().filter(|j| j.matches(d)) else {
                    return;
                };
                let t = j.data.ticket;
                match cmd {
                    Cmd::Section(tab) => {
                        j.tab = tab;
                        j.page = 0;
                        return;
                    }
                    Cmd::Toggle(i)
                        if j.data.reviewed.is_none() && j.data.running.is_none() && !j.undo =>
                    {
                        j.options.toggle(i);
                        return;
                    }
                    Cmd::Cancel => {
                        j.data.reviewed = None;
                        j.undo = false;
                        return;
                    }
                    Cmd::Review => Command::Review(t, j.options),
                    Cmd::Start if j.data.reviewed == Some(j.options) => Command::Start(t),
                    Cmd::Stop => Command::Stop(t),
                    Cmd::Undo if j.data.undo && !j.data.last.is_empty() => {
                        j.undo = true;
                        j.seen = std::collections::BTreeSet::from([0]);
                        j.page = 0;
                        return;
                    }
                    Cmd::ConfirmUndo if j.can_confirm() => Command::Undo(t),
                    Cmd::Region(next) => {
                        j.region = step(j.region, j.regions().len() + 1, next);
                        j.league = 0;
                        j.page = 0;
                        return;
                    }
                    Cmd::League(next) => {
                        j.league = step(j.league, j.leagues().len() + 1, next);
                        j.page = 0;
                        return;
                    }
                    Cmd::Page(next) => {
                        j.page = step(j.page, j.pages(), next);
                        if j.undo {
                            j.seen.insert(j.page);
                        }
                        return;
                    }
                    Cmd::Club(team) if j.teams().iter().any(|x| x.id == team) => {
                        v.journal = None;
                        self.open_club(ctx, team);
                        return;
                    }
                    _ => return,
                }
            }
        };
        let write = matches!(q, Command::Start(_) | Command::Undo(_) | Command::Stop(_));
        self.request(
            ctx,
            PendingKind::Support(id, write),
            Request::Support(id, q),
        )
    }
}
const RULES: [&str; 7] = [
    "br_xp", "br_gain", "br_bonus", "br_decay", "br_age", "br_term", "br_delay",
];
impl Page {
    pub(super) fn matches(&self, d: &Snapshot) -> bool {
        d.id == self.data.player
            && d.team_id == self.data.team
            && d.members
                .iter()
                .any(|p| p.id == d.id && p.name == self.data.name)
    }
    fn regions(&self) -> Vec<usize> {
        self.data
            .leagues
            .iter()
            .filter_map(|x| x.region)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn region_id(&self) -> Option<usize> {
        self.regions().get(self.region.wrapping_sub(1)).copied()
    }
    fn leagues(&self) -> Vec<&crate::support::League> {
        let region = self.region_id();
        self.data
            .leagues
            .iter()
            .filter(|x| region.is_none() || x.region == region)
            .collect()
    }
    fn league_id(&self) -> Option<usize> {
        self.leagues()
            .get(self.league.wrapping_sub(1))
            .map(|l| l.id)
    }
    fn teams(&self) -> Vec<&Team> {
        let leagues = self.leagues();
        let id = self.league_id();
        self.data
            .teams
            .iter()
            .filter(|t| {
                if let Some(i) = id {
                    t.league == Some(i)
                } else {
                    self.region == 0 || leagues.iter().any(|x| Some(x.id) == t.league)
                }
            })
            .collect()
    }
    fn pages(&self) -> usize {
        (if self.undo {
            self.data.last.len().div_ceil(8)
        } else if self.tab == 1 {
            self.teams().len().div_ceil(12)
        } else {
            self.data.alumni.len().div_ceil(8)
        })
        .max(1)
    }
    fn can_confirm(&self) -> bool {
        self.undo
            && self.data.undo
            && !self.data.last.is_empty()
            && (0..self.pages()).all(|p| self.seen.contains(&p))
    }
    fn pager(&self, u: &mut Ui) {
        if self.pages() > 1 {
            u.button(1408, 934, 68, 52, "‹", false, B(Cmd::Page(false)));
            u.mid(
                1476,
                934,
                260,
                52,
                21,
                TEXT,
                format!("{} / {}", self.page + 1, self.pages()),
            );
            u.button(1736, 934, 68, 52, "›", false, B(Cmd::Page(true)));
        }
    }
    pub(super) fn draw(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        u.panel(260, 328, 1596, 691);
        let d = &self.data;
        if self.undo {
            u.heading(288, 350, 1260, 52, 27, t("br_revert"));
            for (i, (key, a, b)) in d.last.iter().skip(8 * self.page).take(8).enumerate() {
                let y = 420 + 60 * i as i32;
                let label = match key.as_str() {
                    "contract.InContract.end_date" => t("br_end"),
                    "retirement.Decided.retire_after_year" => t("br_exit"),
                    _ => key.as_str(),
                };
                u.left(293, y, 800, 55, 20, TEXT, label);
                let change = format!("{b} → {a}");
                u.left(1120, y, 680, 55, 21, VIOLET, change);
            }
            u.button(288, 932, 330, 55, t("br_cancel"), false, B(Cmd::Cancel));
            if self.can_confirm() {
                u.primary(650, 932, 435, 55, t("br_undo"), B(Cmd::ConfirmUndo));
            } else {
                u.left(650, 932, 742, 55, 20, GOLD, t("br_all_pages"));
            }
            self.pager(u);
            return;
        }
        if d.reviewed.is_none() {
            for (i, k) in ["br_rules", "br_find", "br_alumni"].iter().enumerate() {
                u.button(
                    286 + i as i32 * 333,
                    346,
                    315,
                    55,
                    t(k),
                    i as u8 == self.tab,
                    B(Cmd::Section(i as u8)),
                );
            }
            u.button(1310, 346, 234, 55, t("br_reload"), false, B(Cmd::Open));
            u.button(1568, 346, 254, 55, t("pf_details"), false, B(Cmd::Back));
        } else {
            u.heading(288, 345, 1440, 55, 27, t("br_check"))
        }
        match self.tab {
            1 => self.directory(u, l),
            2 => {
                u.left(288, 414, 1510, 58, 21, SOFT, t("br_links"));
                if d.alumni.is_empty() {
                    u.mid(300, 594, 1500, 100, 28, TEXT, t("br_none"))
                }
                for (i, s) in d.alumni.iter().skip(8 * self.page).take(8).enumerate() {
                    let y = 480 + i as i32 * 54;
                    u.left(304, y, 568, 50, 23, TEXT, &s.name);
                    u.mid(
                        895,
                        y,
                        345,
                        50,
                        22,
                        MINT,
                        format!("{} #{}", t("br_player"), s.player),
                    );
                    u.mid(1255, y, 94, 50, 22, SOFT, "→");
                    u.mid(
                        1374,
                        y,
                        400,
                        50,
                        22,
                        VIOLET,
                        format!("{} #{}", t("br_staff"), s.staff),
                    )
                }
                self.pager(u)
            }
            _ => self.rules(u, l),
        }
    }
    fn directory(&self, u: &mut Ui, l: Locale) {
        let leagues = self.leagues();
        let club = self.teams();
        let region = self
            .region_id()
            .map(|id| super::super::region_label(l, id))
            .unwrap_or_else(|| l.text("br_all_regions").into());
        let league = leagues
            .get(self.league.wrapping_sub(1))
            .map(|v| format!("#{}  {}", v.id, v.name))
            .unwrap_or_else(|| l.text("br_all_leagues").into());
        for (i, label) in [region, league].iter().enumerate() {
            let x = 287 + 775 * i as i32;
            let cmd = |n| {
                if i == 0 {
                    Cmd::Region(n)
                } else {
                    Cmd::League(n)
                }
            };
            u.button(x, 427, 68, 56, "‹", false, B(cmd(false)));
            u.mid(x + 72, 427, 601, 56, 24, MINT, label);
            u.button(x + 680, 427, 68, 56, "›", false, B(cmd(true)));
        }
        for (i, v) in club.iter().skip(self.page * 12).take(12).enumerate() {
            let x = 288 + 775 * (i / 6) as i32;
            let y = 505 + 68 * (i % 6) as i32;
            let label = leagues
                .iter()
                .find(|l| Some(l.id) == v.league)
                .map_or("—", |l| l.name.as_str());
            u.button(
                x,
                y,
                747,
                56,
                format!("{label}   ·   #{}   {}", v.id, v.name),
                false,
                B(Cmd::Club(v.id)),
            );
        }
        u.left(
            292,
            930,
            980,
            56,
            21,
            SOFT,
            format!("{}   ·   {}", club.len(), l.text("br_clubs")),
        );
        self.pager(u)
    }
    fn rules(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        let d = &self.data;
        let running = d.running.as_ref();
        let selected = running.map_or(self.options, |r| r.2);
        let flags = selected.flags();
        for (i, &k) in RULES.iter().enumerate() {
            let y = 424 + i as i32 * 67;
            let enabled = d.available
                && match i {
                    5 => d.later.is_some(),
                    6 => d.delay_available,
                    4 => d.age.is_some_and(|a| a >= 25),
                    _ => true,
                };
            // One-time and recurring contracts are mutually exclusive. Both
            // are opt-in. A locked review always names the selected cadence.
            if i == 5 && enabled && d.reviewed.is_none() && running.is_none() {
                for (x, width, key, on, id) in [
                    (286, 341, "br_once", selected.one_year, 5),
                    (639, 434, "br_again", selected.extend, 7),
                ] {
                    u.button(
                        x,
                        y,
                        width,
                        54,
                        format!("{}   {}", if on { "✓" } else { "+" }, t(key)),
                        on,
                        B(Cmd::Toggle(id)),
                    );
                }
                continue;
            }
            let k = if i == 5 && !selected.has_term() {
                "br_duration"
            } else if i == 5 && selected.one_year {
                "br_once"
            } else {
                k
            };
            if d.reviewed.is_some() || running.is_some() || !enabled {
                u.left(
                    298,
                    y,
                    641,
                    55,
                    22,
                    if flags[i] { MINT } else { SOFT },
                    t(k),
                );
                u.mid(
                    941,
                    y,
                    128,
                    55,
                    22,
                    TEXT,
                    if flags[i] {
                        if running.is_some() {
                            d.counts[i].to_string()
                        } else {
                            "✓".to_string()
                        }
                    } else {
                        "—".into()
                    },
                )
            } else {
                u.button(
                    286,
                    y,
                    787,
                    54,
                    format!("{}   {}", if flags[i] { "✓" } else { "+" }, t(k)),
                    flags[i],
                    B(Cmd::Toggle(i)),
                );
            }
        }
        u.block(1097, 430, 1, 460, LINE, 0);
        let headline = running
            .map(|(i, name, _)| format!("{}  #{i}  {name}", t("br_on")))
            .unwrap_or_else(|| format!("#{}  {}", d.player, d.name));
        u.left(1126, 420, 690, 60, 26, MINT, headline);
        let detail = if selected.extend {
            "br_repeat_warning"
        } else if selected.one_year {
            "br_once_info"
        } else if selected.trait_gain {
            "br_traits_info"
        } else {
            "br_skip"
        };
        for (i, k) in ["br_scope", "br_steps", "br_stop_info", detail]
            .iter()
            .enumerate()
        {
            u.left(
                1126,
                486 + i as i32 * 44,
                691,
                43,
                19,
                if i == 3 && selected.extend {
                    GOLD
                } else {
                    SOFT
                },
                t(k),
            )
        }
        let end = |v: &Option<String>| {
            v.as_deref()
                .and_then(|x| x.get(..10))
                .unwrap_or("—")
                .to_string()
        };
        // Display a proposed date only when that option is really selected.
        let current = running.is_none_or(|(id, _, _)| *id == d.player);
        let term = if !current {
            t("br_different").to_owned()
        } else if let Some(y) = d.decision {
            if running.is_none() && selected.delay && d.delay_available {
                format!("{}   {y} → {}", t("br_exit"), y + 1)
            } else {
                format!("{}   {y}", t("br_exit"))
            }
        } else if running.is_none() && selected.has_term() && d.later.is_some() {
            format!("{}   {} → {}", t("br_end"), end(&d.until), end(&d.later))
        } else {
            format!("{}   {}", t("br_end"), end(&d.until))
        };
        u.left(1126, 668, 685, 47, 21, VIOLET, term);
        u.left(
            1126,
            724,
            685,
            46,
            20,
            TEXT,
            if current {
                format!("{}   {}", t("br_ambush"), optional(d.ambush))
            } else {
                String::new()
            },
        );
        u.left(1126, 775, 685, 46, 18, SOFT, t("br_nature"));
        if d.blocked {
            u.left(
                1126,
                830,
                685,
                54,
                20,
                GOLD,
                t("rollback_failed_restore_backup"),
            )
        } else if d.alert {
            u.left(1126, 830, 685, 54, 20, GOLD, t("br_warn"))
        } else if !d.available {
            u.left(1126, 830, 685, 54, 20, GOLD, t("br_ineligible"))
        } else if d.uncertain_dates && current && d.last.is_empty() {
            u.left(1126, 830, 685, 54, 19, GOLD, t("br_uncertain"))
        } else if let Some((key, a, b)) = d.last.first() {
            if key == "contract.InContract.end_date" {
                u.left(
                    1126,
                    830,
                    685,
                    54,
                    19,
                    MINT,
                    format!("{}   {a} → {b}", t("br_end")),
                )
            } else if !a.is_empty() {
                let label = if key == "retirement.Decided.retire_after_year" {
                    t("br_exit")
                } else {
                    key.as_str()
                };
                u.left(1126, 830, 685, 54, 19, MINT, format!("{label}  {a} → {b}"))
            }
        }
        u.block(287, 901, 1535, 1, LINE, 0);
        u.left(
            292,
            922,
            810,
            64,
            20,
            if d.reviewed.is_some() { GOLD } else { SOFT },
            t(if d.reviewed.is_some() {
                "br_ack"
            } else {
                "br_session"
            }),
        );
        if running.is_some() {
            u.primary(1423, 925, 393, 60, t("br_stop"), B(Cmd::Stop))
        } else if d.reviewed.is_some() {
            u.button(1112, 925, 321, 60, t("br_cancel"), false, B(Cmd::Cancel));
            u.primary(1456, 925, 360, 60, t("br_start"), B(Cmd::Start));
        } else {
            if d.undo {
                u.button(1114, 925, 345, 60, t("br_undo"), false, B(Cmd::Undo))
            }
            if d.available && selected.enabled() {
                u.primary(1480, 925, 336, 60, t("br_review"), B(Cmd::Review))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{Alumni, League};
    fn example() -> Page {
        Page {
            data: Box::new(Panel {
                player: 3,
                team: Some(0),
                name: "A".into(),
                available: true,
                age: Some(26),
                until: Some("2028-12-31".into()),
                later: Some("2029-12-31".into()),
                leagues: (0..4)
                    .map(|id| League {
                        id,
                        name: "Division".into(),
                        region: Some(id / 2),
                    })
                    .collect(),
                teams: (0..120)
                    .map(|id| Team {
                        id,
                        name: "Duplicates".into(),
                        league: Some(id / 30),
                    })
                    .collect(),
                alumni: (0..17)
                    .map(|id| Alumni {
                        player: id,
                        staff: 100 + id,
                        name: "Former".into(),
                    })
                    .collect(),
                last: (0..18)
                    .map(|id| (format!("stat.{id}"), "8".into(), "9".into()))
                    .collect(),
                ..Panel::default()
            }),
            tab: 0,
            options: Options {
                training: true,
                ..Options::default()
            },
            region: 0,
            league: 0,
            page: 0,
            undo: false,
            seen: Default::default(),
        }
    }
    #[test]
    fn last_page_shortcut_cannot_skip_middle_undo_page() {
        let mut p = example();
        p.undo = true;
        p.data.undo = true;
        p.seen.extend([0, 2]);
        assert!(!p.can_confirm());
        p.seen.insert(1);
        assert!(p.can_confirm());
        p.data.undo = false;
        assert!(!p.can_confirm());
    }
    #[test]
    fn filter_using_ids_without_losing_unknown_clubs() {
        let mut p = example();
        p.tab = 1;
        assert_eq!(p.pages(), 10);
        p.data.teams.push(Team {
            id: 140,
            name: "Unassigned".into(),
            league: None,
        });
        assert_eq!(p.pages(), 11);
        p.region = 1;
        assert_eq!(p.teams().len(), 60);
        p.league = 2;
        assert_eq!(
            p.teams().iter().map(|t| t.id).collect::<Vec<_>>(),
            (30..60).collect::<Vec<_>>()
        );
        p.region = 2;
        assert_eq!(p.teams()[0].id, 90);
        p.region = 0;
        p.league = 0;
        p.data.leagues.clear();
        assert_eq!(p.teams().len(), 121);
        assert_eq!(p.regions().len(), 0);
    }
    #[test]
    fn four_languages_at_four_sizes_and_all_tool_states() {
        let mut p = example();
        for l in Locale::ALL {
            for (w, h) in [(1024., 600.), (1280., 720.), (1366., 768.), (1920., 1080.)] {
                for mode in 0..7 {
                    p.tab = match mode {
                        1 => 1,
                        2 => 2,
                        _ => 0,
                    };
                    p.undo = mode == 5;
                    p.data.undo = p.undo;
                    p.seen.clear();
                    p.data.reviewed = (mode == 3).then_some(p.options);
                    p.data.running = (mode == 4).then_some((3, "A".into(), p.options));
                    p.data.blocked = mode == 6;
                    p.data.available = mode != 6;
                    for page in 0..if p.tab == 0 && !p.undo { 1 } else { p.pages() } {
                        p.page = page;
                        if p.undo {
                            p.seen.insert(page);
                        }
                        let mut u = Ui::new(View::scaling(w, h));
                        p.draw(&mut u, l);
                        assert!(u.fields.is_empty() && u.buttons.len() < SLOTS);
                        assert!(!u.labels.iter().any(|x| x.1.starts_with("br_")));
                        assert_eq!(u.buttons.iter().any(|x| x.1 == B(Cmd::Start)), mode == 3);
                        assert_eq!(
                            u.buttons.iter().any(|x| x.1 == B(Cmd::ConfirmUndo)),
                            mode == 5 && page + 1 == p.pages()
                        );
                        if p.tab == 1 {
                            assert_eq!(
                                u.buttons
                                    .iter()
                                    .filter(|x| matches!(x.1, Input::Support(Cmd::Club(_))))
                                    .count(),
                                12
                            )
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn p57b_term_controls_and_loan_notice_are_exclusive() {
        for loc in Locale::ALL {
            for (width, height) in [(1024., 600.), (1280., 720.), (1366., 768.), (1920., 1080.)] {
                for cmd in [5, 7] {
                    let mut p = example();
                    p.options = Options::default();
                    let mut ui = Ui::new(View::scaling(width, height));
                    p.draw(&mut ui, loc);
                    for a in [5, 7] {
                        assert_eq!(
                            ui.buttons
                                .iter()
                                .filter(|k| k.1 == B(Cmd::Toggle(a)))
                                .count(),
                            1
                        );
                    }
                    p.options.toggle(cmd);
                    p.data.reviewed = Some(p.options);
                    let mut ui = Ui::new(View::scaling(width, height));
                    p.draw(&mut ui, loc);
                    let k = if cmd == 5 {
                        "br_once_info"
                    } else {
                        "br_repeat_warning"
                    };
                    assert!(ui.labels.iter().any(|v| v.1 == loc.text(k)));
                    assert!(ui.buttons.iter().any(|v| v.1 == B(Cmd::Start)));
                    assert!(!ui
                        .buttons
                        .iter()
                        .any(|v| matches!(v.1, Input::Support(Cmd::Toggle(_)))));
                    p.data.reviewed = None;
                    p.options = Options::default();
                    p.data.later = None;
                    p.data.delay_available = false;
                    p.data.last.clear();
                    p.data.uncertain_dates = true;
                    let mut ui = Ui::new(View::scaling(width, height));
                    p.draw(&mut ui, loc);
                    assert!(ui.labels.iter().any(|v| v.1 == loc.text("br_uncertain")));
                    for a in [5, 6, 7] {
                        assert!(ui.buttons.iter().all(|v| v.1 != B(Cmd::Toggle(a))));
                    }
                }
            }
        }
    }
}
