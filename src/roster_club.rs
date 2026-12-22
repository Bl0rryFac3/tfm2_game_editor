//! Club finance workspace shared by the Design A roster and the team browser.
use super::super::{PendingKind, State};
use super::*;
use crate::{
    club::{Report, KEYS},
    protocol::{Edit, Request},
};
use serde_json::Value;

pub(super) struct Desk {
    from_scout: bool,
    report: Box<Report>,
    manager_annual: Option<f64>,
    raw: [String; 2],
    selected: Option<usize>,
    review: Option<u64>,
    notice: Option<&'static str>,
}
impl Desk {
    fn new(report: Box<Report>) -> Self {
        let raw = std::array::from_fn(|i| contracts::text(&report.accounts.amounts[i]));
        Self {
            report,
            from_scout: false,
            manager_annual: None,
            raw,
            selected: None,
            review: None,
            notice: None,
        }
    }
    pub(super) fn id(&self) -> usize {
        self.report.accounts.id
    }
    pub(super) fn entry(&self) -> Option<String> {
        self.selected
            .filter(|_| self.review.is_none())
            .map(|i| self.raw[i].clone())
    }
    pub(super) fn type_text(&mut self, s: String) -> bool {
        if let Some(i) = self
            .selected
            .filter(|&i| self.review.is_none() && s != self.raw[i])
        {
            self.raw[i] = s;
            return true;
        }
        false
    }
    fn inputs(&self) -> Result<[f64; 2], &'static str> {
        Ok([
            contracts::money(&self.raw[0]).ok_or("cb_range")?,
            contracts::money(&self.raw[1]).ok_or("cb_range")?,
        ])
    }
    fn plan(&self) -> Result<([Value; 3], Vec<Edit>), &'static str> {
        self.report.accounts.plan(self.inputs()?)
    }
    fn accept(&mut self, team: usize, token: u64, edits: Vec<Edit>) -> bool {
        if team != self.id()
            || self.selected.is_none()
            || self.review.is_some()
            || token == 0
            || edits.is_empty()
            || !self.plan().is_ok_and(|(_, expected)| edits == expected)
        {
            return false;
        }
        self.review = Some(token);
        true
    }
    pub(super) fn local(&mut self, input: Input) {
        match input {
            Input::Edit if self.selected.is_none() => {
                self.selected = Some(0);
                self.notice = None
            }
            Input::CancelReview => self.review = None,
            _ if self.review.is_some() || self.selected.is_none() => {}
            Input::Select(i) if i < 2 => self.selected = Some(i),
            Input::Restore => {
                let i = self.selected.unwrap();
                self.raw[i] = contracts::text(&self.report.accounts.amounts[i]);
            }
            Input::Discard => {
                self.selected = None;
                self.raw =
                    std::array::from_fn(|i| contracts::text(&self.report.accounts.amounts[i]));
            }
            _ => {}
        }
    }
}
impl State {
    pub(in crate::client) fn open_club(&mut self, ctx: &mut StableClient<'_>, team: usize) {
        self.request(ctx, PendingKind::Club(team), Request::Club { team });
    }
    pub(in crate::client) fn club_action(
        &mut self,
        ctx: &mut StableClient<'_>,
        input: Input,
    ) -> bool {
        if self.roster.desk.is_none() {
            let team = match input {
                Input::Club if !self.roster.editing() => {
                    self.roster.data.as_ref().and_then(|s| s.team_id)
                }
                _ => return false,
            };
            if let Some(id) = team {
                self.open_club(ctx, id)
            }
            return true;
        }
        if let Input::ClubPort(port) = input {
            let d = self.roster.desk.as_ref().unwrap();
            if d.selected.is_none()
                && d.review.is_none()
                && self.roster.slots.contains(&input)
                && self.pending.is_none()
                && self.review.is_none()
                && self.receipt.is_none()
                && self.staged.is_empty()
                && !self.performance_review
                && !self.nav.alert
                && self.studio.confirm.is_none()
            {
                self.finish_scout(ctx, true);
                self.workspace_home(ctx);
                self.side_destination(ctx, port);
            }
            return true;
        }
        let d = self.roster.desk.as_mut().unwrap();
        let team = d.id();
        self.dirty = true;
        match input {
            Input::Language => self.act(ctx, Action::Locale),
            Input::Back if d.selected.is_none() => {
                if let Some(id) = self.roster.data.as_ref().map(|s| s.id) {
                    self.roster.notice = None;
                    self.request(
                        ctx,
                        PendingKind::Roster(Some(id)),
                        Request::Roster {
                            player: Some(id),
                            club: None,
                            navigating: false,
                        },
                    )
                } else {
                    self.roster.hide(ctx);
                    self.status("ready");
                    if self.scouting() && !self.browse.loaded {
                        self.list(ctx, self.browse.page)
                    }
                }
            }
            Input::Staff if d.selected.is_none() => {
                self.open_staff(ctx, crate::staff::Selection::Team(team))
            }
            Input::Refresh if d.selected.is_none() => self.open_club(ctx, team),
            Input::Edit | Input::Undo | Input::Apply | Input::Preview
                if !self.staged.is_empty() =>
            {
                d.notice = Some("rv_pending")
            }
            Input::Preview
                if d.review.is_none()
                    && d.selected.is_some()
                    && d.plan().is_ok_and(|(_, e)| !e.is_empty()) =>
            {
                let req = Request::ClubDraft {
                    baseline: Box::new(d.report.accounts.clone()),
                    inputs: d.inputs().unwrap(),
                };
                self.request(ctx, PendingKind::ClubPreview(team), req)
            }
            Input::Apply => {
                if let (Some(token), Ok((_, edits))) = (d.review, d.plan()) {
                    self.request(
                        ctx,
                        PendingKind::ClubWrite(team, Some(token), edits.len()),
                        Request::Apply { token },
                    )
                }
            }
            Input::Undo if d.selected.is_none() => {
                if let Some((_, token, count)) = self.roster.club_undo.filter(|x| x.0 == team) {
                    self.request(
                        ctx,
                        PendingKind::ClubWrite(team, None, count),
                        Request::ClubUndo { team, token },
                    )
                }
            }
            _ => d.local(input),
        }
        true
    }
    pub(in crate::client) fn club_received(
        &mut self,
        ctx: &mut StableClient<'_>,
        kind: PendingKind,
        report: Box<Report>,
    ) {
        if kind != PendingKind::Club(report.accounts.id) {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        if self.open {
            let mut d = Desk::new(report);
            // The profile already supplies annual game units. This separate
            // expense is absent from native salary-budget usage. Never feed
            // it into Accounts, the budget floor, preview or Undo.
            d.manager_annual = ctx.manager_profiles().and_then(|profiles| {
                manager_annual(d.id(), profiles.iter().map(|p| (p.team_id, p.salary)))
            });
            d.from_scout = self.scout.originates_here();
            d.notice = self
                .roster
                .desk
                .as_ref()
                .filter(|old| old.id() == d.id())
                .and_then(|old| old.notice)
                .filter(|k| *k != "rv_pending");
            self.roster.staff = None;
            self.roster.desk = Some(d);
            self.roster.date = ctx.game_date();
        }
        self.status("ready");
    }
    pub(in crate::client) fn club_review(
        &mut self,
        kind: PendingKind,
        team: usize,
        token: u64,
        edits: Vec<Edit>,
    ) {
        if kind != PendingKind::ClubPreview(team)
            || !self.open
            || !self
                .roster
                .desk
                .as_mut()
                .is_some_and(|d| d.accept(team, token, edits))
        {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.status("ready");
    }
    pub(in crate::client) fn club_written(
        &mut self,
        ctx: &mut StableClient<'_>,
        kind: PendingKind,
        count: usize,
    ) {
        let PendingKind::ClubWrite(id, token, expected) = kind else {
            return;
        };
        if expected != count || count == 0 {
            return self.request_failed("stale_preview");
        }
        self.pending = None;
        self.roster.invalidate_undo();
        self.roster.club_undo = token.map(|t| (id, t, count));
        self.browse.loaded = false;
        for b in self.browser_cache.values_mut() {
            b.loaded = false
        }
        self.transfer_source = None;
        self.transfer_destination = None;
        if let Some(d) = self
            .roster
            .desk
            .as_mut()
            .filter(|d| self.open && d.id() == id)
        {
            d.notice = Some(if token.is_some() {
                "rv_applied"
            } else {
                "rv_undone"
            });
            self.open_club(ctx, id)
        } else {
            self.status("ready")
        }
    }
}
// If wages exceed budget, show the entire wage bill with a budget marker.
// Clipping players at the budget would hide the staff contribution.
fn wage_bar(players: f64, total: f64, budget: f64) -> (i32, i32, Option<i32>) {
    let scale = total.max(budget);
    if scale <= 0. {
        return (0, 0, None);
    }
    let width = |n: f64| (1528. * (n / scale).clamp(0., 1.)).round() as i32;
    (
        width(players),
        width(total),
        (total > budget).then(|| width(budget)),
    )
}
// Do not guess from the user's club or the first row of an ambiguous snapshot.
fn manager_annual(
    club: usize,
    rows: impl IntoIterator<Item = (Option<usize>, f64)>,
) -> Option<f64> {
    let mut matches = rows.into_iter().filter(|(id, _)| *id == Some(club));
    let (_, salary) = matches.next()?;
    (matches.next().is_none() && (0.0..=1e18).contains(&salary)).then_some(salary)
}

fn shown(l: Locale, n: Option<f64>) -> String {
    n.filter(|v| v.is_finite())
        .map(|n| l.format_decimal(n))
        .unwrap_or_else(|| "—".into())
}
fn dollars(l: Locale, n: Option<f64>) -> String {
    n.filter(|v| v.abs() <= 1e18)
        .map(|n| format!("≈ ${}", l.format_integer((n / 1200.).round() as i64)))
        .unwrap_or_else(|| "—".into())
}
impl Desk {
    fn overview(&self, u: &mut Ui, l: Locale, v: &View) {
        let t = |k| l.text(k);
        let a = &self.report.accounts;
        let info = |key: &str| {
            self.report
                .info
                .get(key)
                .map(|val| contracts::display(l, val))
                .unwrap_or_else(|| "—".into())
        };
        let balance = a.amounts[0].as_f64();
        let budget = a.amounts[1].as_f64();
        let recruitment = a.amounts[2].as_f64();
        let pay = a.total();
        let room = budget.zip(pay).map(|(s, p)| s - p);
        let over = room.is_some_and(|r| r < 0.);
        let share = budget.zip(recruitment).and_then(|(s, r)| {
            (s >= 0. && r >= 0. && 2. * s + r > 0.).then(|| 2. * s / (2. * s + r))
        });
        u.chrome();
        u.tool_rail(l, Port::Club, v.queued, |dest| {
            if dest == Port::Club || v.queued > 0 {
                None
            } else if dest == Port::Roster && !self.from_scout && v.data.is_some() {
                Some(Input::Back)
            } else if dest == Port::Scout && self.from_scout {
                Some(Input::Back)
            } else {
                Some(Input::ClubPort(dest))
            }
        });
        u.club_foot(a.id, &a.name, self.report.crest.as_deref(), &date(v.date));
        u.return_to(
            t(if self.from_scout {
                "sc_title"
            } else if v.data.is_some() {
                "roster_source"
            } else {
                "rv_back"
            }),
            Input::Back,
        );
        u.heading(472, 11, 304, 53, 26, t("cb_title"));
        if a.wages[1].as_ref().is_some_and(|ls| !ls.is_empty()) {
            u.button(784, 14, 234, 46, t("sf_open"), false, Input::Staff);
        }
        if v.club_undo.is_some_and(|pair| pair.0 == a.id) {
            u.button(1031, 14, 148, 46, t("undo"), false, Input::Undo);
        }
        u.button(1192, 14, 178, 46, l.native_name(), false, Input::Language);
        u.button(1383, 14, 166, 46, t("rv_refresh"), false, Input::Refresh);
        if pay.is_some()
            && a.amounts.iter().all(|n| {
                n.as_f64()
                    .is_some_and(|x| (0.0..=crate::economy::MAX_MONEY as f64).contains(&x))
            })
        {
            u.primary(1563, 14, 291, 46, t("cb_edit"), Input::Edit);
        } else {
            u.passive(1563, 14, 291, 46, t("rv_missing"));
        }
        u.panel(260, 96, 1594, 145);
        if let Some(k) = &self.report.crest {
            u.art(291, 125, 86, k, true);
        }
        u.heading(402, 115, 500, 61, 36, &a.name);
        u.left(
            402,
            176,
            496,
            42,
            20,
            SOFT,
            format!("#{}    ·    {}", a.id, date(v.date)),
        );
        for (idx, (label, value, color)) in [
            ("field.team.total_balance", balance, MINT),
            ("field.team.combined_payroll", pay, TEXT),
            ("cb_room", room, if over { GOLD } else { VIOLET }),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 930 + idx as i32 * 301;
            u.frame(
                x,
                117,
                286,
                103,
                LINE,
                if idx == 0 { "#173337ff" } else { "#1c293bff" },
                9,
            );
            u.left(x + 16, 125, 254, 33, 17, SOFT, t(label));
            u.left(x + 16, 158, 254, 50, 29, color, dollars(l, value));
        }
        u.panel(260, 260, 1014, 365);
        u.heading(289, 276, 531, 49, 26, t("cb_plan"));
        u.mid(827, 278, 412, 45, 18, SOFT, t("cb_units"));
        u.block(288, 340, 957, 41, "#202e41ff", 6);
        u.mid(572, 340, 370, 41, 18, SOFT, t("current"));
        u.mid(959, 340, 271, 41, 18, SOFT, t("cb_usd"));
        for (idx, key) in [
            "field.team.total_balance",
            "field.team.salary_budget",
            "cb_recruit",
        ]
        .into_iter()
        .enumerate()
        {
            let y = 382 + idx as i32 * 58;
            let n = &a.amounts[idx];
            u.left(
                300,
                y,
                266,
                57,
                20,
                if idx == 2 { MINT } else { TEXT },
                t(key),
            );
            u.mid(
                572,
                y,
                370,
                57,
                21,
                TEXT,
                if n.is_number() {
                    contracts::display(l, n)
                } else {
                    "—".into()
                },
            );
            u.mid(959, y, 271, 57, 20, SOFT, dollars(l, n.as_f64()));
            u.block(288, y + 57, 957, 1, LINE, 0);
        }
        u.left(291, 565, 937, 49, 18, SOFT, t("cb_link"));
        u.panel(1294, 260, 560, 365);
        u.heading(1322, 276, 504, 49, 26, t("cb_allocation"));
        // The reserve is a two-year share of the allocation, independent of cash.
        u.block(
            1329,
            344,
            156,
            156,
            if share.is_some() { MINT } else { LINE },
            78,
        );
        if let Some(f) = share {
            let mut sector = vec![(1407, 422)];
            for j in 0..=80 {
                let angle = f * TAU * (j as f64 / 80.);
                sector.push((
                    1407 + (78. * angle.sin()).round() as i32,
                    422 - (78. * angle.cos()).round() as i32,
                ));
            }
            u.polygon(&sector, VIOLET, 1);
        }
        u.block(1348, 363, 118, 118, PANEL, 59);
        u.image(1389, 404, 36, 36, "finance");
        for (idx, (key, value, c)) in [
            ("cb_reserve", share, VIOLET),
            ("cb_recruit", share.map(|s| 1. - s), MINT),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 367 + idx as i32 * 62;
            u.block(1514, y + 17, 11, 11, c, 3);
            u.left(1535, y, 213, 45, 18, SOFT, t(key));
            u.mid(
                1751,
                y,
                74,
                45,
                22,
                c,
                value
                    .map(|n| format!("{:.0}%", n * 100.))
                    .unwrap_or_else(|| "—".into()),
            );
        }
        u.block(1320, 517, 505, 1, LINE, 0);
        for (idx, key) in [
            "fan_count",
            "popularity",
            "sponsor_grade",
            "sponsor_grade_score",
        ]
        .into_iter()
        .enumerate()
        {
            let x = 1313 + idx as i32 * 130;
            let label = match key {
                "sponsor_grade_score" => t("p49_points"),
                "sponsor_grade" => t("p49_grade"),
                _ => {
                    if key == "fan_count" {
                        t("field.team.fan_count")
                    } else {
                        t("field.team.popularity")
                    }
                }
            };
            u.mid(x, 527, 128, 34, 16, SOFT, label);
            u.mid(
                x,
                563,
                128,
                45,
                22,
                if idx == 2 { MINT } else { TEXT },
                info(key),
            );
        }
        u.panel(260, 644, 1014, 325);
        u.heading(289, 656, 538, 48, 25, t("field.team.combined_payroll"));
        u.mid(838, 658, 405, 45, 18, SOFT, t("p49_annual"));
        u.left(289, 712, 460, 54, 32, MINT, shown(l, pay));
        u.left(
            779,
            715,
            313,
            51,
            19,
            SOFT,
            t("field.team.payroll_budget_percent"),
        );
        let ratio = pay
            .zip(budget)
            .filter(|(_, s)| *s > 0.)
            .map(|(p, s)| format!("{}%", l.format_decimal(p / s * 100.)));
        u.mid(
            1096,
            709,
            149,
            58,
            26,
            if over { GOLD } else { TEXT },
            ratio.unwrap_or_else(|| "—".into()),
        );
        u.block(290, 786, 954, 14, LINE, 6);
        if let (Some(players), Some(total), Some(limit)) = (a.payroll(0), pay, budget) {
            let (p, w, mark) = wage_bar(players, total, limit);
            let scale = |n: i32| (n * 954 + 764) / 1528;
            u.block(290, 786, scale(p), 14, MINT, 5);
            u.block(290 + scale(p), 786, scale(w) - scale(p), 14, VIOLET, 5);
            if let Some(x) = mark {
                u.block(287 + scale(x), 778, 6, 30, GOLD, 1);
            }
        }
        for (idx, (key, value, color)) in [
            ("field.team.player_payroll", a.payroll(0), MINT),
            ("field.team.staff_payroll", a.payroll(1), VIOLET),
            ("cb_room", room, if over { GOLD } else { SOFT }),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 290 + idx as i32 * 323;
            let mut name = t(key).to_string();
            if let Some(Some(list)) = a.wages.get(idx) {
                name.push_str(&format!(" ({})", list.len()));
            }
            u.block(x, 829, 11, 11, color, 3);
            u.left(x + 21, 815, 284, 39, 18, SOFT, name);
            u.left(
                x,
                853,
                303,
                40,
                20,
                if over && idx == 2 { GOLD } else { TEXT },
                shown(l, value),
            );
        }
        if let Some(manager) = self.manager_annual {
            u.block(290, 906, 949, 1, LINE, 0);
            u.left(
                290,
                911,
                940,
                48,
                19,
                VIOLET,
                format!(
                    "{}    {}",
                    t("cb_manager_separate"),
                    dollars(l, Some(manager))
                ),
            );
        }
        u.panel(1294, 644, 560, 325);
        u.heading(1323, 656, 505, 48, 25, t("p49_match"));
        for (idx, key) in [
            "home_match_count",
            "total_home_attendance",
            "total_entrance_income",
        ]
        .into_iter()
        .enumerate()
        {
            let y = 715 + idx as i32 * 65;
            u.left(
                1323,
                y,
                284,
                63,
                19,
                SOFT,
                l.text(&format!("field.team.{key}")),
            );
            u.mid(1615, y, 214, 63, 20, TEXT, info(key));
            u.block(1323, y + 64, 498, 1, LINE, 0);
        }
        u.left(1323, 915, 495, 44, 17, SOFT, t("cb_read"));
        u.left(
            265,
            981,
            815,
            46,
            19,
            GOLD,
            match self.notice {
                Some("rv_pending") => format!("{} · {}", t("rv_pending"), t("rv_finish")),
                Some(k) => format!("{} · {}", t(k), t("cb_reload")),
                None => String::new(),
            },
        );
        u.mid(1100, 981, 743, 46, 18, SOFT, t("cb_conversion"));
    }
    pub(super) fn draw(&self, u: &mut Ui, l: Locale, v: &View) {
        let t = |k| l.text(k);
        let a = &self.report.accounts;
        if self.selected.is_none() {
            self.overview(u, l, v);
            return;
        }
        let review = self.review.is_some();
        let plan = self.plan();
        let proposed = plan.as_ref().ok().map(|(p, _)| p);
        let changed = plan.as_ref().is_ok_and(|(_, e)| !e.is_empty());
        let numbers = proposed;
        let amount = |i: usize| numbers.and_then(|p| p[i].as_f64());
        let payroll = a.total();
        let headroom = amount(1).zip(payroll).map(|(s, p)| s - p);
        let ratio = payroll
            .zip(amount(1))
            .filter(|(_, s)| *s > 0.)
            .map(|(p, s)| p / s);
        let info = |key: &str| {
            self.report
                .info
                .get(key)
                .map(|v| contracts::display(l, v))
                .unwrap_or_else(|| "—".into())
        };
        u.block(0, 0, 238, 1040, "#101c2aff", 12);
        u.logo();
        u.block(18, 83, 202, 1, LINE, 0);
        if let Some(k) = &self.report.crest {
            u.art(67, 127, 104, k, true)
        } else {
            u.mid(25, 127, 188, 104, 42, MINT, format!("#{}", a.id))
        }
        u.mid(11, 249, 216, 44, 24, TEXT, &a.name);
        u.mid(
            11,
            301,
            216,
            32,
            17,
            SOFT,
            format!("#{}    ·    {}", a.id, date(v.date)),
        );
        u.block(18, 365, 202, 1, LINE, 0);
        for (i, k) in [
            "sponsor_grade",
            "sponsor_grade_score",
            "fan_count",
            "popularity",
        ]
        .into_iter()
        .enumerate()
        {
            let y = 401 + 147 * i as i32;
            u.mid(12, y, 214, 35, 18, SOFT, l.text(&format!("field.team.{k}")));
            u.mid(
                10,
                y + 39,
                218,
                58,
                if i == 0 { 42 } else { 28 },
                if i == 0 { MINT } else { TEXT },
                info(k),
            );
        }
        u.left(
            265,
            15,
            550,
            53,
            31,
            TEXT,
            t(if review { "cb_review" } else { "cb_title" }),
        );
        u.button(1284, 17, 165, 44, l.native_name(), false, Input::Language);
        {
            u.mid(
                891,
                15,
                375,
                48,
                19,
                if review { VIOLET } else { MINT },
                t(if review { "rv_review_hint" } else { "rv_draft" }),
            );
            u.button(
                1461,
                17,
                201,
                44,
                t(if review { "cancel" } else { "rv_discard" }),
                false,
                if review {
                    Input::CancelReview
                } else {
                    Input::Discard
                },
            );
            if changed {
                u.primary(
                    1674,
                    17,
                    179,
                    44,
                    t(if review { "apply" } else { "preview" }),
                    if review { Input::Apply } else { Input::Preview },
                );
            } else {
                u.passive(1674, 17, 179, 44, t("preview"))
            }
        }
        for (j, (key, n, color)) in [
            ("field.team.total_balance", amount(0), MINT),
            ("field.team.combined_payroll", payroll, TEXT),
            (
                "cb_room",
                headroom,
                if headroom.is_some_and(|x| x < 0.) {
                    GOLD
                } else {
                    VIOLET
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 260 + 537 * j as i32;
            u.panel(x, 91, 521, 145);

            u.left(x + 50, 110, 448, 40, 20, SOFT, t(key));
            u.left(x + 50, 151, 450, 60, 37, color, dollars(l, n));
        }
        // Keep exact amounts on screen throughout entry and review, including
        // the automatically derived recruitment allocation.
        u.panel(260, 254, 973, 445);
        u.left(288, 274, 578, 46, 25, TEXT, t("cb_plan"));
        u.mid(877, 279, 325, 38, 17, SOFT, t("cb_units"));
        for (x, w, title) in [
            (285, 243, ""),
            (523, 339, "current"),
            (871, 339, "proposed"),
        ] {
            u.mid(x, 338, w, 38, 19, SOFT, t(title));
        }
        for (i, key) in [
            "field.team.total_balance",
            "field.team.salary_budget",
            "cb_recruit",
        ]
        .iter()
        .enumerate()
        {
            let y = 393 + 86 * i as i32;
            let active = self.selected == Some(i) && !review;
            u.block(277, y, 938, 72, if active { "#20494eff" } else { INK }, 9);
            if !review && i < 2 {
                u.button(286, y + 9, 224, 54, t(key), active, Input::Select(i));
                u.hit(513, y, 695, 72, Input::Select(i));
            } else {
                u.left(
                    300,
                    y,
                    215,
                    72,
                    20,
                    if i == 2 { MINT } else { TEXT },
                    t(key),
                );
            }
            let old = &a.amounts[i];
            let new = numbers.map(|p| &p[i]);
            let formatted = |v: &Value| {
                if v.is_number() {
                    contracts::display(l, v)
                } else {
                    "—".to_owned()
                }
            };
            u.mid(523, y, 339, 72, 21, TEXT, formatted(old));
            u.mid(
                871,
                y,
                339,
                72,
                21,
                if new.is_some_and(|n| n != old) {
                    VIOLET
                } else {
                    SOFT
                },
                new.map(formatted).unwrap_or_else(|| "—".into()),
            );
        }
        u.left(295, 646, 908, 40, 18, SOFT, t("cb_link"));
        u.panel(1250, 254, 605, 445);
        u.left(1280, 274, 537, 46, 25, TEXT, t("cb_allocation"));
        let share = amount(1)
            .zip(amount(2))
            .and_then(|(s, r)| (s * 2. + r > 0.).then(|| s * 2. / (s * 2. + r)));
        u.block(1280, 352, 538, 17, LINE, 6);
        if let Some(f) = share {
            let w = (538. * f).round() as i32;
            u.block(1280, 352, w, 17, VIOLET, 5);
            u.block(1280 + w, 352, 538 - w, 17, MINT, 5);
        }
        for (x, name, color, n) in [
            (1280, "cb_reserve", VIOLET, share),
            (1560, "cb_recruit", MINT, share.map(|x| 1. - x)),
        ] {
            u.block(x, 398, 12, 12, color, 3);
            u.left(x + 21, 384, 173, 40, 18, SOFT, t(name));
            u.mid(
                x + 200,
                384,
                62,
                40,
                18,
                color,
                n.map(|f| format!("{:.0}%", f * 100.))
                    .unwrap_or_else(|| "—".into()),
            );
        }
        if let Some(i) = self.selected.filter(|_| !review) {
            u.left(
                1280,
                440,
                530,
                40,
                20,
                MINT,
                l.text(&format!("field.{}", KEYS[i])),
            );
            u.button(1280, 576, 176, 49, t("reset"), false, Input::Restore);
            u.mid(1466, 576, 355, 49, 18, SOFT, t("cb_entry"));
            u.left(
                1280,
                642,
                543,
                38,
                18,
                if plan.is_err() { GOLD } else { SOFT },
                t(plan.as_ref().err().copied().unwrap_or("cb_precision")),
            );
        } else {
            u.block(1280, 447, 540, 1, LINE, 0);
            if review {
                u.left(1280, 475, 538, 49, 22, VIOLET, t("cb_check"));
                u.left(1280, 537, 538, 42, 20, SOFT, t("cb_confirm"));
                u.left(1280, 602, 538, 42, 20, MINT, t("cb_cache"));
            }
        }
        u.panel(260, 718, 1595, 249);
        u.left(
            292,
            738,
            720,
            43,
            24,
            TEXT,
            t("field.team.combined_payroll"),
        );
        u.left(292, 790, 535, 56, 32, MINT, shown(l, payroll));
        if let Some(manager) = self.manager_annual {
            u.mid(
                780,
                738,
                574,
                43,
                18,
                VIOLET,
                format!(
                    "{}   {}",
                    t("cb_manager_separate"),
                    dollars(l, Some(manager))
                ),
            );
        }
        u.mid(795, 790, 523, 48, 17, SOFT, t("ct_units"));
        u.mid(
            1400,
            747,
            445,
            37,
            19,
            SOFT,
            t("field.team.payroll_budget_percent"),
        );
        u.mid(
            1450,
            790,
            368,
            43,
            25,
            if headroom.is_some_and(|n| n < 0.) {
                GOLD
            } else {
                TEXT
            },
            ratio
                .map(|r| format!("{}%", l.format_decimal(r * 100.)))
                .unwrap_or_else(|| "—".into()),
        );
        u.block(292, 864, 1528, 16, LINE, 6);
        if let (Some(p), Some(total), Some(budget)) = (a.payroll(0), payroll, amount(1)) {
            let (players, w, limit) = wage_bar(p, total, budget);
            u.block(292, 864, players, 16, MINT, 5);
            u.block(292 + players, 864, w - players, 16, VIOLET, 5);
            if let Some(x) = limit {
                u.block(287 + x, 853, 10, 38, INK, 3);
                u.block(290 + x, 854, 4, 36, GOLD, 2);
                let label_x = (292 + x - 110).clamp(292, 1600);
                u.mid(
                    label_x,
                    818,
                    220,
                    32,
                    16,
                    GOLD,
                    t("field.team.salary_budget"),
                );
            }
        }
        for (j, (k, c, n)) in [
            ("field.team.player_payroll", MINT, a.payroll(0)),
            ("field.team.staff_payroll", VIOLET, a.payroll(1)),
            (
                "cb_room",
                if headroom.is_some_and(|n| n < 0.) {
                    GOLD
                } else {
                    SOFT
                },
                headroom,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 292 + 514 * j as i32;
            u.block(x, 915, 12, 12, c, 3);
            let mut name = t(k).to_string();
            if j < 2 {
                if let Some(list) = &a.wages[j] {
                    name.push_str(&format!(" ({})", list.len()))
                }
            }
            u.left(x + 20, 898, 241, 45, 18, SOFT, name);
            u.mid(x + 267, 898, 225, 45, 19, TEXT, shown(l, n));
        }
        u.left(
            268,
            978,
            826,
            46,
            18,
            if self.notice == Some("rv_pending") {
                GOLD
            } else {
                MINT
            },
            match self.notice {
                Some("rv_pending") => format!("{} · {}", t("rv_pending"), t("rv_finish")),
                Some(k) => format!("{} · {}", t(k), t("cb_reload")),
                None => t("cb_reload").to_owned(),
            },
        );
        u.mid(1120, 978, 732, 46, 17, SOFT, t("cb_conversion"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::club::Accounts;
    use serde_json::json;
    #[test]
    fn p44_manager_pay_uses_only_the_selected_club_and_annual_units() {
        let rows = [(None, 100.), (Some(3), 500.), (Some(7), 119_200_000.)];
        assert_eq!(manager_annual(7, rows), Some(119_200_000.));
        assert_eq!(manager_annual(3, rows), Some(500.));
        assert_eq!(manager_annual(0, rows), None);
        assert_eq!(manager_annual(0, [(Some(0), 0.)]), Some(0.));
    }
    #[test]
    fn p44_ambiguous_missing_or_invalid_manager_pay_stays_hidden() {
        assert_eq!(manager_annual(7, []), None);
        assert_eq!(manager_annual(7, [(Some(7), 1.), (Some(7), 1.)]), None);
        for bad in [f64::NAN, f64::INFINITY, -1., 1e19] {
            assert_eq!(manager_annual(7, [(Some(7), bad)]), None);
        }
    }
    #[test]
    fn p44_manager_pay_never_changes_the_contract_floor_or_plan() {
        let mut d = sample();
        d.local(Input::Edit);
        assert!(d.type_text("40000".into()));
        let before = d.plan().unwrap();
        d.manager_annual = Some(119_200_000.);
        assert_eq!(d.report.accounts.total(), Some(8320.));
        let after = d.plan().unwrap();
        assert_eq!(before.0, after.0);
        assert_eq!(
            serde_json::to_value(before.1).unwrap(),
            serde_json::to_value(after.1).unwrap()
        );
    }
    #[test]
    fn over_budget_bar_preserves_staff_and_shows_limit() {
        assert_eq!(wage_bar(150., 200., 100.), (1146, 1528, Some(764)));
        assert_eq!(wage_bar(150., 200., 0.), (1146, 1528, Some(0)));
        assert_eq!(wage_bar(150., 200., 400.), (573, 764, None));
        assert_eq!(wage_bar(0., 0., 0.), (0, 0, None));
    }
    fn sample() -> Desk {
        Desk::new(Box::new(Report {
            accounts: Accounts {
                id: 7,
                name: "Rapid Storm".into(),
                amounts: [json!(30000.25), json!(10000.0), json!(10000.25)],
                wages: [Some(vec![(2, 150.)]), Some(vec![(3, 10.)])],
            },
            crest: None,
            info: Default::default(),
        }))
    }
    #[test]
    fn club_draft_preserves_zeroes_cancel_reset_and_discard() {
        let mut d = sample();
        d.local(Input::Edit);
        assert!(d.type_text("40000.00".to_owned()));
        d.local(Input::Select(1));
        assert!(d.type_text("20000".to_owned()));
        let (p, e) = d.plan().unwrap();
        assert_eq!(p[2], json!(0.0));
        assert!(d.accept(7, 1, e));
        assert!(d.entry().is_none());
        assert!(!d.type_text("1".into()));
        d.local(Input::CancelReview);
        assert_eq!(d.entry().unwrap(), "20000");
        d.local(Input::Restore);
        assert_eq!(d.entry().unwrap(), "10000");
        assert_eq!(d.raw[0], "40000.00");
        d.local(Input::Discard);
        assert!(d.entry().is_none());
        assert!(d.plan().unwrap().1.is_empty())
    }
    #[test]
    fn exact_club_review_requires_all_rows_and_target() {
        let mut d = sample();
        d.local(Input::Edit);
        d.type_text("40000".into());
        let (_, e) = d.plan().unwrap();
        assert!(!d.accept(8, 1, e.clone()));
        assert!(!d.accept(7, 0, e.clone()));
        assert!(!d.accept(7, 1, e[1..].to_vec()));
        let mut other = e.clone();
        other[1].id = 8;
        assert!(!d.accept(7, 1, other));
        let mut other = e.clone();
        other[0].before = json!(30000.);
        assert!(!d.accept(7, 1, other));
        assert!(d.accept(7, 1, e));
    }
    #[test]
    fn invalid_amounts_never_enable_preview() {
        let mut d = sample();
        d.local(Input::Edit);
        for s in [
            "1e5",
            "+5",
            "00.1.2",
            "1,200",
            "1000000000000001",
            "1.0000000000000001",
            "-4",
            "",
            "1.",
        ] {
            d.type_text(s.to_owned());
            assert!(d.plan().is_err(), "{s}");
        }
        let a = &d.report.accounts;
        assert_eq!(a.plan([30000., 8300.]).unwrap_err(), "cb_floor");
        assert_eq!(a.plan([30000., 16000.]).unwrap_err(), "cb_funds");
        assert!(a.plan([f64::NAN, 12000.]).is_err());
        assert!(a.plan([30000., f64::INFINITY]).is_err());
    }
    #[test]
    fn preserve_existing_gap_types_and_release_funds_before_increasing_costs() {
        let mut a = sample().report.accounts;
        a.amounts = [json!(30001), json!(10000), json!(9999)];
        let (p, e) = a.plan([30001., 11000.]).unwrap();
        assert_eq!(p[2], json!(7999));
        assert_eq!(e[0].key, KEYS[2]);
        let (_, e) = a.plan([30001., 9000.]).unwrap();
        assert_eq!(e[0].key, KEYS[1]);
        assert!(a.plan([30001.5, 11000.]).is_err());
        a.amounts[2] = json!(-1);
        assert!(a.plan([30000., 10000.]).is_err());
        a.amounts[2] = json!(1e-60);
        assert!(a.plan([30002., 10000.]).is_err());
    }
    #[test]
    fn all_club_views_fit_every_locale_and_block_invalid_actions() {
        let mut d = sample();
        for stage in 0..4 {
            match stage {
                1 => {
                    d.local(Input::Edit);
                    d.type_text("1".into());
                }
                2 => {
                    d.type_text("42000".into());
                }
                3 => assert!(d.accept(7, 3, d.plan().unwrap().1)),
                _ => {}
            }
            for l in Locale::ALL {
                for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.), (2560., 1440.)] {
                    let mut u = Ui::new(View::scaling(w, h));
                    d.draw(&mut u, l, &View::default());
                    assert!(u.buttons.len() <= SLOTS);
                    let has = |k| u.buttons.iter().any(|b| b.1 == k);
                    assert_eq!(has(Input::Preview), stage == 2);
                    assert_eq!(has(Input::Apply), stage == 3);
                    assert_eq!(has(Input::Back), stage == 0);
                    assert_eq!(
                        u.buttons
                            .iter()
                            .any(|(_, a)| matches!(a, Input::ClubPort(_))),
                        stage == 0
                    );
                    if stage == 0 {
                        assert!(u.rects.contains(&[260, 14, 187, 46]));
                        assert!(u.labels.iter().any(|(_, v)| v == l.text("p49_annual")));
                        assert!(u.labels.iter().any(|(_, v)| v == l.text("p49_points")));
                    }
                    assert!(u.labels.iter().all(|(_, s)| !s.starts_with("cb_")));
                }
            }
        }
    }
}
