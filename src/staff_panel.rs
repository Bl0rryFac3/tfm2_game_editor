use super::*;

fn label(l: Locale, i: usize) -> String {
    l.text(&format!("field.{}", staff::key(i))).to_owned()
}
fn role(l: Locale, r: &str) -> String {
    let key = staff::role_key(r);
    if key == "field.staff.role" {
        r.to_owned()
    } else {
        l.text(key).to_owned()
    }
}
fn usd(l: Locale, n: Option<f64>) -> String {
    n.filter(|v| v.abs() <= 1e18)
        .map(|v| format!("≈ ${}", l.format_integer((v / 1200.).round() as i64)))
        .unwrap_or_else(|| "—".into())
}
fn units(l: Locale, n: Option<f64>) -> String {
    n.map(|v| l.format_decimal(v)).unwrap_or_else(|| "—".into())
}
fn duties(r: &str) -> (&'static str, &'static str) {
    match r {
        "HeadCoach" => ("sf_head_work", "sf_head_warn"),
        "Scouter" => ("sf_scout_work", "transfer_scout_notice"),
        "TrainingCoach" => ("sf_coach_work", "transfer_training_coach_notice"),
        "Analyst" => ("sf_analyst_work", "transfer_analyst_notice"),
        _ => ("rv_missing", "staff_move_note"),
    }
}
fn bar(u: &mut Ui, x: i32, y: i32, w: i32, n: Option<u64>, color: &str) {
    u.block(x, y, w, 9, LINE, 4);
    if let Some(v) = n {
        u.block(x, y, (w as u64 * v.min(100) / 100) as i32, 9, color, 4)
    }
}
impl Page {
    pub(in crate::client::roster_view) fn draw(&self, u: &mut Ui, l: Locale, v: &View) {
        let p = self.person();
        let t = |k| l.text(k);
        let review = self.token.is_some();
        let terms = matches!(self.mode, Mode::Terms(_));
        self.rail(u, l, v);
        u.left(
            322,
            14,
            415,
            51,
            30,
            TEXT,
            t(if review { "review_changes" } else { "sf_open" }),
        );
        u.button(1284, 17, 164, 44, l.native_name(), false, Input::Language);
        if self.home() {
            if (0..10).any(|i| p.available(i)) {
                u.primary(723, 17, 250, 44, t("sf_edit"), Input::Edit)
            }
            if (10..13).any(|i| p.available(i)) {
                u.button(987, 17, 271, 44, t("ct_edit"), false, Input::Terms)
            }
            u.button(1461, 17, 143, 44, t("rv_refresh"), false, Input::Refresh);
            u.button(
                1616,
                17,
                237,
                44,
                t(if v.desk.is_some() {
                    "cb_open"
                } else if self.from_scout { "sc_title" } else {
                    "rv_back"
                }),
                false,
                Input::Back,
            );
        } else {
            u.mid(
                770,
                18,
                485,
                44,
                19,
                if self.moving() { GOLD } else { VIOLET },
                t(if self.moving() {
                    "review_no_undo"
                } else if review {
                    "rv_review_hint"
                } else {
                    "rv_draft"
                }),
            );
            u.button(
                1461,
                17,
                198,
                44,
                t(if review || self.moving() {
                    "cancel"
                } else {
                    "rv_discard"
                }),
                false,
                if review {
                    Input::CancelReview
                } else {
                    Input::Discard
                },
            );
            let (title, event, enabled) = if !review {
                ("preview", Input::Preview, self.plan().is_some())
            } else if self.moving() {
                (
                    if matches!(self.mode, Mode::Release) {
                        "ct_end"
                    } else {
                        "ct_confirm"
                    },
                    Input::Confirm,
                    self.armed,
                )
            } else {
                ("apply", Input::Apply, true)
            };
            if enabled {
                u.primary(1670, 17, 183, 44, t(title), event)
            } else {
                u.passive(1670, 17, 183, 44, t(title))
            }
        }
        u.panel(320, 82, 1534, 153);
        u.block(343, 104, 108, 108, "#223349ff", 15);
        if let Some(crest) = &self.data.crest {
            u.art(358, 119, 78, crest, true)
        } else {
            u.mid(346, 104, 102, 108, 24, MINT, format!("#{}", p.id))
        }
        u.left(
            478,
            100,
            398,
            35,
            18,
            SOFT,
            p.club
                .as_ref()
                .map(|(id, name)| format!("{name}   /   #{id}"))
                .unwrap_or_else(|| t("no_contract").into()),
        );
        u.left(478, 134, 399, 46, 34, TEXT, &p.name);
        u.left(
            478,
            182,
            403,
            35,
            19,
            MINT,
            format!(
                "{}   ·   #{}    ·    {} {}",
                role(l, &p.role),
                p.id,
                t("field.age"),
                p.age.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
            ),
        );
        for (j, (k, value, c)) in [
            (
                "field.contract.end_date",
                contracts::text(p.value(12)),
                TEXT,
            ),
            ("field.contract.annual_salary", usd(l, p.annual()), MINT),
            ("field.team.staff_payroll", usd(l, p.payroll()), VIOLET),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 894 + j as i32 * 314;
            u.block(x, 111, 1, 94, LINE, 0);
            u.mid(x + 4, 113, 304, 40, 18, SOFT, t(k));
            u.mid(x + 4, 158, 304, 43, 25, c, value);
        }
        u.panel(320, 254, 902, 710);
        u.panel(1242, 254, 612, 710);
        if self.moving() {
            self.assignment(u, l)
        } else {
            if terms {
                self.terms_table(u, l)
            } else {
                self.skills_table(u, l)
            }
            self.detail(u, l);
        }
        let (note, color) = match self.notice {
            Some("rv_pending") => (format!("{}  ·  {}", t("rv_pending"), t("rv_finish")), GOLD),
            Some(k) => (format!("{}  ·  {}", t(k), t("sf_reload")), MINT),
            None if self.moving() => (t("staff_move_note").to_owned(), GOLD),
            None if self.home() => (t("sf_role_note").to_owned(), SOFT),
            _ => (t("sf_reload").to_owned(), SOFT),
        };
        u.left(325, 978, 927, 42, 18, color, note);
        u.mid(1262, 978, 580, 42, 16, SOFT, t("cb_conversion"));
    }
    fn rail(&self, u: &mut Ui, l: Locale, v: &View) {
        let p = self.person();
        u.block(0, 0, 298, 1040, "#101c2aff", 12);
        u.logo();
        u.block(18, 83, 260, 1, LINE, 0);
        u.left(22, 105, 250, 36, 19, SOFT, l.text("staff"));
        let n = p.members.len();
        let here = p
            .members
            .iter()
            .position(|r| r.id == p.id)
            .unwrap_or_default();
        let start = here / ROWS * ROWS;
        for (i, m) in p.members.iter().skip(start).take(ROWS).enumerate() {
            let y = 155 + 83 * i as i32;
            let active = p.id == m.id;
            u.block(
                14,
                y,
                269,
                74,
                if active { "#204b4eff" } else { "#18273aff" },
                9,
            );
            u.left(
                32,
                y + 3,
                237,
                35,
                21,
                if active { MINT } else { TEXT },
                &m.name,
            );
            u.left(32, y + 37, 237, 30, 17, SOFT, role(l, &m.role));
            if self.home() && !active {
                u.hit(14, y, 269, 74, Input::Player(m.id))
            }
        }
        if n == 0 {
            u.mid(15, 156, 265, 65, 19, MINT, l.text("no_contract"));
        }
        if n > ROWS && self.home() {
            u.button(
                15,
                830,
                50,
                41,
                "<",
                false,
                Input::Player(
                    p.members[if start > 0 {
                        start - ROWS
                    } else {
                        (n - 1) / ROWS * ROWS
                    }]
                    .id,
                ),
            );
            u.button(
                230,
                830,
                50,
                41,
                ">",
                false,
                Input::Player(p.members[if start + ROWS < n { start + ROWS } else { 0 }].id),
            );
        }
        if n > 0 {
            u.mid(68, 828, 155, 43, 17, SOFT, format!("{}  /  {n}", here + 1));
        }
        if self.home() && v.staff_undo.is_some_and(|x| x.0 == p.id) {
            u.button(15, 885, 266, 49, l.text("undo"), false, Input::Undo)
        }
        u.block(18, 956, 260, 1, LINE, 0);
        u.mid(18, 967, 260, 51, 18, SOFT, date(v.date));
    }
    fn skills_table(&self, u: &mut Ui, l: Locale) {
        let p = self.person();
        let edit = matches!(self.mode, Mode::Skills(_));
        let review = self.token.is_some();
        u.heading(347, 268, 398, 46, 27, l.text("sf_skills"));
        u.mid(958, 270, 115, 42, 18, SOFT, l.text("current"));
        if edit {
            u.mid(1076, 270, 125, 42, 18, SOFT, l.text("proposed"))
        }
        for i in 0..10 {
            let y = 329 + 62 * i as i32;
            let before = p.value(i).as_u64();
            let after = self.proposal(i).and_then(|v| v.as_u64());
            let selected = self.selected() == Some(i) && !review;
            let changed = before != after;
            u.block(337, y, 868, 54, if selected { "#204b4eff" } else { INK }, 7);
            u.left(
                355,
                y,
                285,
                54,
                20,
                if selected { MINT } else { TEXT },
                label(l, i),
            );
            let color = if changed { VIOLET } else { MINT };
            bar(
                u,
                648,
                y + if changed { 14 } else { 22 },
                289,
                before,
                if changed { SOFT } else { MINT },
            );
            if changed {
                bar(u, 648, y + 31, 289, after, VIOLET)
            }
            u.mid(958, y, 115, 54, 22, TEXT, contracts::text(p.value(i)));
            if edit {
                u.mid(
                    1076,
                    y,
                    125,
                    54,
                    22,
                    if changed { color } else { SOFT },
                    after.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                );
            }
            if edit && !review && p.available(i) {
                u.hit(337, y, 868, 54, Input::Select(i))
            }
        }
    }
    fn terms_table(&self, u: &mut Ui, l: Locale) {
        let p = self.person();
        u.heading(350, 275, 290, 45, 26, l.text("contracts"));
        u.mid(612, 275, 275, 45, 18, SOFT, l.text("current"));
        u.mid(895, 275, 299, 45, 18, VIOLET, l.text("proposed"));
        for i in 10..13 {
            let y = 354 + (i - 10) as i32 * 92;
            let active = self.selected() == Some(i) && self.token.is_none();
            let old = p.value(i);
            let value = self.proposal(i);
            u.block(339, y, 862, 79, if active { "#204b4eff" } else { INK }, 8);
            u.left(
                357,
                y,
                252,
                79,
                19,
                if active { MINT } else { TEXT },
                label(l, i),
            );
            u.mid(612, y, 275, 79, 19, TEXT, contracts::display(l, old));
            u.mid(
                895,
                y,
                299,
                79,
                19,
                if value.as_ref() != Some(old) {
                    VIOLET
                } else {
                    SOFT
                },
                value
                    .as_ref()
                    .map(|v| contracts::display(l, v))
                    .unwrap_or_else(|| "—".into()),
            );
            if self.token.is_none() && p.available(i) {
                u.hit(339, y, 862, 79, Input::Select(i))
            }
        }
        let annual = self.proposal(10).as_ref().and_then(economy::annual_wage);
        let payroll = p
            .payroll()
            .zip(p.annual())
            .zip(annual)
            .map(|((total, old), new)| total - old + new);
        for (i, (k, old, new)) in [
            ("field.contract.annual_salary", p.annual(), annual),
            ("field.team.staff_payroll", p.payroll(), payroll),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 676 + i as i32 * 79;
            u.left(355, y, 255, 60, 19, SOFT, l.text(k));
            u.mid(612, y, 275, 60, 20, TEXT, units(l, old));
            u.mid(895, y, 299, 60, 20, VIOLET, units(l, new));
        }
        u.block(351, 854, 836, 1, LINE, 0);
        u.left(356, 875, 815, 55, 18, SOFT, l.text("ct_units"));
    }
}

impl Page {
    fn detail(&self, u: &mut Ui, l: Locale) {
        let p = self.person();
        let t = |k| l.text(k);
        let review = self.token.is_some();
        if let Some(i) = self.selected() {
            let edits = self.edits();
            u.left(
                1275,
                276,
                542,
                56,
                24,
                TEXT,
                t(if review { "review_changes" } else { "rv_draft" }),
            );
            u.left(
                1275,
                341,
                545,
                42,
                20,
                SOFT,
                format!("{}   ·   #{}", p.name, p.id),
            );
            if review {
                u.left(
                    1275,
                    417,
                    542,
                    52,
                    24,
                    VIOLET,
                    format!(
                        "{}   ·   {}",
                        t("rv_changes"),
                        edits.as_ref().map(|e| e.len()).unwrap_or_default()
                    ),
                );
                u.left(1275, 487, 540, 44, 19, TEXT, t("cb_confirm"));
                u.left(1275, 552, 540, 44, 18, SOFT, t("sf_cancel"));
                u.block(1275, 662, 538, 1, LINE, 0);
                u.left(1275, 698, 542, 52, 21, MINT, t("rv_save_hint"));
                u.left(1275, 773, 542, 44, 18, SOFT, t("sf_reload"));
            } else {
                u.left(1279, 415, 540, 54, 23, MINT, label(l, i));
                u.button(1280, 578, 167, 48, t("reset"), false, Input::Restore);
                u.mid(
                    1454,
                    578,
                    363,
                    48,
                    17,
                    SOFT,
                    t(if i < 10 {
                        "sf_range"
                    } else if i == 10 {
                        "cb_entry"
                    } else {
                        "date_input_hint"
                    }),
                );
                u.left(
                    1278,
                    659,
                    541,
                    53,
                    19,
                    if edits.is_err() { GOLD } else { VIOLET },
                    match edits {
                        Err(k) => t(k).to_owned(),
                        Ok(e) => format!("{}   ·   {}", t("rv_changes"), e.len()),
                    },
                );
                u.block(1276, 740, 541, 1, LINE, 0);
                u.left(
                    1278,
                    763,
                    539,
                    51,
                    18,
                    SOFT,
                    t(if i == 10 { "cb_precision" } else { "sf_select" }),
                );
                u.left(1278, 833, 539, 52, 18, SOFT, t("sf_cancel"));
            }
            return;
        }
        u.heading(1276, 273, 535, 50, 26, t("sf_best"));
        let mut order: Vec<_> = (0..10).filter(|&i| p.value(i).is_u64()).collect();
        order.sort_by_key(|&i| Reverse(p.value(i).as_u64()));
        for (j, &i) in order.iter().take(3).enumerate() {
            let y = 341 + 61 * j as i32;
            u.block(1277, y + 13, 9, 22, if j == 0 { MINT } else { VIOLET }, 3);
            u.left(1307, y, 395, 50, 20, TEXT, label(l, i));
            u.mid(1725, y, 89, 50, 24, MINT, contracts::text(p.value(i)));
        }
        u.block(1275, 545, 544, 1, LINE, 0);
        u.left(1276, 571, 540, 44, 22, TEXT, role(l, &p.role));
        u.left(1276, 622, 542, 56, 19, SOFT, t(duties(&p.role).0));
        u.block(1275, 714, 544, 1, LINE, 0);
        if p.clear_offers() {
            u.left(1276, 739, 541, 44, 19, GOLD, t("ct_final"));
            u.button(1276, 804, 260, 60, t("transfer"), false, Input::Clubs);
            u.button(
                1551,
                804,
                267,
                60,
                t("release_contract"),
                false,
                Input::Release,
            );
            u.left(1276, 886, 541, 43, 18, SOFT, t("staff_move_note"));
        } else {
            u.left(
                1276,
                781,
                541,
                63,
                20,
                SOFT,
                t(if p.club.is_none() {
                    "sf_free"
                } else {
                    "staff_pending_offers"
                }),
            );
        }
    }
    fn assignment(&self, u: &mut Ui, l: Locale) {
        let p = self.person();
        let t = |k| l.text(k);
        let release = matches!(self.mode, Mode::Release);
        let review = self.token.is_some();
        let head = p.role == "HeadCoach";
        if let Mode::Move {
            pick: None, page, ..
        } = &self.mode
        {
            let found = self.results();
            u.left(
                348,
                274,
                845,
                54,
                25,
                TEXT,
                t(if head {
                    "sf_vacant"
                } else {
                    "transfer_pick_team"
                }),
            );
            for (i, (id, name)) in found.iter().skip(page * ROWS).take(ROWS).enumerate() {
                u.button(
                    349,
                    342 + i as i32 * 66,
                    839,
                    55,
                    format!("{name}    ·    #{id}"),
                    false,
                    Input::Destination(*id),
                );
            }
            if found.is_empty() {
                u.mid(345, 510, 842, 55, 24, SOFT, t("no_results"))
            } else {
                let pages = found.len().div_ceil(ROWS);
                if *page > 0 {
                    u.button(352, 887, 186, 45, t("previous"), false, Input::Page(false))
                }
                u.mid(
                    570,
                    888,
                    380,
                    46,
                    19,
                    SOFT,
                    format!("{}  /  {pages}", page + 1),
                );
                if *page + 1 < pages {
                    u.button(997, 887, 186, 45, t("next"), false, Input::Page(true))
                }
            }
            u.heading(1275, 291, 542, 55, 26, t("transfer"));
            u.left(1275, 418, 542, 49, 20, MINT, t("ct_clubs"));
            u.left(
                1275,
                619,
                542,
                50,
                19,
                SOFT,
                t(if head { "sf_vacant" } else { "sf_keep" }),
            );
            u.left(1275, 721, 542, 44, 19, GOLD, t("ct_lost"));
            return;
        }
        let source = p
            .club
            .as_ref()
            .map(|(id, n)| format!("{n}   ·   #{id}"))
            .unwrap_or_default();
        let destination = match &self.mode {
            Mode::Move {
                pick: Some((id, n)),
                ..
            } => format!("{n}   ·   #{id}"),
            _ => t("no_contract").to_owned(),
        };
        u.left(
            349,
            274,
            833,
            54,
            24,
            TEXT,
            t(if release {
                "release_contract"
            } else {
                "transfer"
            }),
        );
        for (i, (k, text, color)) in [("current", source, TEXT), ("proposed", destination, VIOLET)]
            .into_iter()
            .enumerate()
        {
            let y = 356 + i as i32 * 118;
            u.block(347, y, 844, 98, INK, 10);
            u.left(377, y, 233, 98, 19, SOFT, t(k));
            u.left(623, y, 532, 98, 23, color, text);
        }
        if !release && !review {
            u.button(352, 616, 395, 52, t("ct_clubs"), false, Input::Restore)
        }
        u.left(
            355,
            698,
            825,
            54,
            21,
            MINT,
            t(if release { "release_notice" } else { "sf_keep" }),
        );
        u.left(355, 783, 824, 54, 20, SOFT, t(duties(&p.role).1));
        u.left(355, 868, 822, 49, 19, SOFT, t("sf_reload"));
        u.left(1275, 285, 540, 56, 24, GOLD, t("review_no_undo"));
        u.left(1275, 392, 540, 55, 21, TEXT, t("ct_lost"));
        u.left(1275, 494, 540, 59, 19, SOFT, t("cb_confirm"));
        u.left(1275, 581, 540, 59, 19, SOFT, t("sf_role_note"));
        if review {
            u.button(
                1276,
                762,
                541,
                75,
                format!(
                    "{}  {}",
                    if self.armed { "[x]" } else { "[ ]" },
                    t("ct_ack")
                ),
                self.armed,
                Input::Arm,
            );
        } else {
            u.left(1275, 762, 541, 54, 19, VIOLET, t("rv_review_hint"))
        }
    }
}
