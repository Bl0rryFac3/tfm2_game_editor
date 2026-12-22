use super::*;
fn show(l: Locale, key: &str, v: &Value) -> String {
    if key.starts_with("language.") && v.is_null() {
        return l.text("pl_absent").into();
    }
    if key.starts_with("mastery.") {
        if let Some(n) = v.as_i64() {
            return format!("{}  ·  {}", l.format_decimal(n as f64 / 10.), n);
        }
    }
    if v.is_number() {
        return contracts::display(l, v);
    }
    if key == "staff.role" {
        if let Some(role) = v.as_str() {
            let k = crate::staff::role_key(role);
            if k != "field.staff.role" {
                return l.text(k).to_string();
            }
        }
    }
    if key == "team.fan_expectation" || key == "team.fan_satisfaction" {
        if let Some(choice) = v.as_str() {
            let k = format!("of_{choice}");
            if l.text(&k) != k {
                return l.text(&k).into();
            }
        }
    }
    display_field(l, key, v)
}
fn current(l: Locale, f: &Field) -> String {
    if let Some(n) = f.value.as_f64() {
        if f.section == Section::Averages {
            return l.format_decimal(n);
        }
        if f.key == "team.payroll_budget_percent" {
            return format!("{}%", l.format_decimal(n));
        }
    }
    show(l, &f.key, &f.value)
}
fn label(l: Locale, key: &str, field: &str) -> String {
    if key.starts_with("mastery.") {
        return field.into();
    }
    if key == "contract.transfer_fee" {
        return l.text("ct_stored").into();
    }
    l.field_label(field).into_owned()
}
fn kind(k: RecordKind) -> &'static str {
    if k == Athlete {
        "players"
    } else if k == Team {
        "teams"
    } else {
        "staff"
    }
}
fn scope_name(l: Locale, scope: &OfficeScope, id: usize) -> String {
    match scope {
        OfficeScope::One => format!("{}  ·  #{id}", l.text("scope_this")),
        OfficeScope::Checked(ids) => format!("{}  ·  {}", l.text("scope_selected"), ids.len()),
        OfficeScope::Club(n) => format!("{}  ·  #{n}", l.text("scope_roster")),
    }
}
impl State {
    pub(in crate::client) fn draw_office(
        &mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.roster.scale = self.roster.fitted(w,h);
        let mut u = Ui::new(self.roster.scale);
        u.logo();
        if self.pending.is_some() {
            u.panel(400, 400, 1080, 240);
            u.mid(450, 480, 980, 80, 32, MINT, self.locale.text("loading"));
        } else {
            self.office_panel(&mut u)
        }
        self.office.as_mut().unwrap().visible = !u.fields.is_empty();
        self.roster.slots = u.buttons.iter().map(|(_, a)| *a).collect();
        u.mount(ctx, actions, None, false)
    }
    pub(super) fn office_panel(&self, u: &mut Ui) {
        let d = self.office.as_ref().unwrap();
        let l = self.locale;
        let t = |k| l.text(k);
        let s = &d.data.summary;
        let staff = s.kind == Staff;
        let player = s.kind == Athlete;
        let last = self.office_undo.filter(|x| x.0 == d.subject());
        if let Some(m) = d.modal {
            u.panel(350, 285, 1180, 470);
            let discard = m == Modal::Discard;
            u.left(
                405,
                343,
                1050,
                60,
                34,
                TEXT,
                t(if discard { "rv_discard" } else { "undo" }),
            );
            u.left(
                405,
                424,
                1080,
                56,
                26,
                MINT,
                format!("{}  #{}    /    {}", t(kind(s.kind)), s.id, s.name),
            );
            let (_, _, n, a) = last.unwrap_or((d.subject(), 0, 0, 0));
            u.left(
                405,
                509,
                1070,
                68,
                22,
                SOFT,
                if discard {
                    t("nav_local").into()
                } else {
                    format!(
                        "{}    ·    {}  {a}    /    {}  {n}",
                        t("of_exact"),
                        t("reviewed_records"),
                        t("reviewed_changes")
                    )
                },
            );
            u.button(405, 631, 401, 61, t("cancel"), false, O(Cancel));
            u.primary(
                1050,
                631,
                422,
                61,
                t(if discard { "rv_discard" } else { "undo" }),
                O(Apply),
            );
            return;
        }
        if let Some(r) = &d.review {
            d.review_panel(u, l, r);
            return;
        }
        u.button(255, 17, 196, 45, t("sc_title"), false, O(Back));
        u.left(
            480,
            15,
            504,
            48,
            23,
            MINT,
            format!("{}    /    #{}", t(kind(s.kind)), s.id),
        );
        if last.is_some() && !d.changed() {
            u.button(1008, 17, 226, 45, t("undo"), false, O(Undo))
        }
        u.button(1247, 17, 162, 45, l.native_name(), false, O(Language));
        if d.changed() {
            u.button(1422, 17, 431, 45, t("rv_discard"), false, O(Discard))
        } else {
            u.button(1422, 17, 153, 45, t("rv_refresh"), false, O(Reload));
            u.button(
                1588,
                17,
                265,
                45,
                t(if player {
                    "nav_player"
                } else if staff {
                    "sf_open"
                } else {
                    "cb_open"
                }),
                true,
                O(Special),
            )
        }
        u.panel(24, 85, 1832, 146);
        u.left(56, 102, 696, 61, 36, TEXT, &s.name);
        let info = if staff || player {
            s.team_id
                .map(|id| format!("{}   /   #{id}", s.subtitle))
                .unwrap_or_else(|| t("free_agents").into())
        } else {
            s.region_id
                .map(|id| super::super::super::region_label(l, id))
                .unwrap_or_else(|| t("teams").into())
        };
        u.left(56, 166, 690, 42, 21, SOFT, info);
        let metrics = if player {
            ["age", "hidden.potential", "contract.weekly_salary"]
        } else if staff {
            ["staff.role", "age", "contract.weekly_salary"]
        } else {
            [
                "team.fan_count",
                "team.popularity",
                "team.payroll_budget_percent",
            ]
        };
        for (i, k) in metrics.iter().enumerate() {
            let x = 778 + i as i32 * 350;
            u.block(x, 104, 335, 109, "#203049ff", 10);
            let field = d.data.fields.iter().find(|f| f.key == *k);
            let v = field
                .map(|f| {
                    if *k == "team.payroll_budget_percent" {
                        format!(
                            "{}%",
                            l.format_decimal(f.value.as_f64().unwrap_or_default())
                        )
                    } else {
                        current(l, f)
                    }
                })
                .unwrap_or_else(|| "—".into());
            u.mid(x + 8, 112, 319, 38, 18, SOFT, l.text(&format!("field.{k}")));
            u.mid(
                x + 7,
                148,
                321,
                56,
                27,
                if i == 2 { VIOLET } else { MINT },
                v,
            );
        }
        u.panel(24, 248, 336, 684);
        for (i, g) in d.groups.iter().enumerate() {
            let y = 273 + 69 * i as i32;
            u.section(42, y, 300, 55, t(g.key(s.kind)), i == d.tab, O(Tab(i)));
        }
        if s.kind == Team && !d.changed() {
            u.block(50, 685, 284, 2, LINE, 1);
            u.left(54, 709, 275, 36, 19, SOFT, t("use_roster_filter"));
            u.button(42, 766, 300, 54, t("players"), false, O(Players));
            u.button(42, 833, 300, 54, t("staff"), false, O(Colleagues))
        }
        u.panel(378, 248, 949, 684);
        u.panel(1345, 248, 511, 684);
        if d.group().rule() {
            d.tools(u, l)
        } else {
            d.fields(u, l)
        }
        let scope = &d.scopes[d.scope];
        u.heading(1372, 270, 454, 42, 25, t("batch_scope"));
        for (i, v) in d.scopes.iter().enumerate() {
            u.button(
                1372,
                321 + i as i32 * 54,
                457,
                46,
                scope_name(l, v, s.id),
                i == d.scope,
                O(Scope(i)),
            );
        }
        u.block(1372, 492, 456, 1, LINE, 0);
        if !d.group().rule() {
            if let Some(i) = d.selected {
                let f = &d.data.fields[i];
                u.left(1372, 505, 453, 48, 21, MINT, label(l, &f.key, &f.label));
                if f.editable {
                    if crate::records::field_options(&f.key).is_some() {
                        u.button(1372, 571, 456, 61, t("field_choice_next"), false, O(Choice))
                    } else {
                        u.scout_field(0, 1374, 571, 452, 61, &d.raw(i))
                    }
                    let help = if let Some((lo, hi)) = f.min.zip(f.max) {
                        format!("{}   –   {}", l.format_integer(lo), l.format_integer(hi))
                    } else if f.key == "name" {
                        "1 – 80".into()
                    } else {
                        t("proposed").into()
                    };
                    u.left(1372, 645, 450, 38, 18, SOFT, help);
                    if d.scope != 0 && d.draft.is_empty() {
                        u.button(1372, 703, 456, 52, t("of_copy"), false, O(CopyCurrent));
                    } else {
                        u.button(1372, 703, 456, 52, t("reset"), false, O(Reset));
                    }
                } else {
                    let msg = if f.section == Section::Languages {
                        match d.data.communication.as_ref().and_then(|c| c.native_region) {
                            None => "communication_native_unresolved",
                            Some(id)
                                if Some(id) == crate::communication::region_for_key(&f.key) =>
                            {
                                "communication_native_read_only"
                            }
                            _ => "communication_region_unavailable",
                        }
                    } else if f.key.starts_with("team.merchandise.")
                        && (f.key.ends_with(".stock") || f.key.ends_with(".sell_price"))
                    {
                        "owner_team_required"
                    } else if f.section == Section::Contracts {
                        "of_pay"
                    } else {
                        "field_read_only"
                    };
                    u.left(1372, 577, 453, 58, 20, SOFT, t(msg));
                    u.left(1372, 650, 453, 52, 21, TEXT, current(l, f));
                }
            }
            u.left(
                1372,
                778,
                453,
                37,
                19,
                SOFT,
                format!("{}    ·    {}", t("rv_changes"), d.draft.len()),
            );
        }
        let plan = d.plan();
        if plan.is_ok() {
            u.primary(1372, 841, 456, 61, t("preview"), O(Preview))
        } else {
            u.passive(1372, 841, 456, 61, t("preview"))
        }
        let (msg, color) = if self.status_key == "error" {
            (self.status_message.as_str(), GOLD)
        } else if let Some(err) = plan.as_ref().err().filter(|_| d.changed()) {
            (t(err), GOLD)
        } else if d.group() == Group::Money || d.independent() {
            (t("of_independent"), GOLD)
        } else if !matches!(scope, OfficeScope::One) {
            (t("of_scope"), GOLD)
        } else if d.group() == Group::Terms {
            (t("of_pay"), SOFT)
        } else {
            (t("of_hint"), SOFT)
        };
        if player {
            d.footer(
                u,
                l,
                msg,
                color,
                self.status_key == "error" || d.changed() && plan.is_err(),
            )
        } else {
            u.left(43, 958, 1788, 51, 21, color, msg);
        }
    }
}
impl Desk {
    fn footer(&self, u: &mut Ui, l: Locale, msg: &str, color: &str, blocked: bool) {
        let t = |k| l.text(k);
        if self.group() == Group::Champions {
            u.left(
                43,
                955,
                951,
                53,
                20,
                if blocked { color } else { SOFT },
                if blocked { msg } else { t("pl_points") },
            );
            u.mid(
                1000,
                955,
                409,
                53,
                20,
                MINT,
                format!(
                    "{}   ·   {}",
                    t("mastery_check_count"),
                    self.player.checked.len()
                ),
            );
            u.button(
                1430,
                953,
                399,
                56,
                t("mastery_clear_checks"),
                false,
                O(ClearChampions),
            );
            return;
        }
        if let Some(i) = self.selected {
            let f = &self.data.fields[i];
            if f.editable && matches!(f.section, Section::Languages | Section::Traits) {
                let value = self.value(i).unwrap_or_else(|| f.value.clone());
                let (help, a, b, ca, cb) = if f.section == Section::Traits {
                    let active = value
                        .as_i64()
                        .is_some_and(super::super::super::trait_active);
                    (
                        t(
                            if crate::records::canonical_key(&f.key) == "trait.playstyle" {
                                "pl_axis"
                            } else {
                                "pl_trait"
                            },
                        )
                        .to_owned(),
                        if active {
                            "deactivate_trait"
                        } else {
                            "activate_trait"
                        },
                        "remove_trait",
                        ToggleTrait,
                        ClearTrait,
                    )
                } else {
                    let id = crate::communication::region_for_key(&f.key);
                    let xp = self
                        .data
                        .communication
                        .as_ref()
                        .and_then(|c| c.regions.iter().find(|r| Some(r.id) == id))
                        .and_then(|r| r.pending_xp);
                    (
                        format!(
                            "{}   ·   {}    /    {}   {}",
                            t(if value.is_null() {
                                "communication_language_available"
                            } else {
                                "communication_language_learned"
                            }),
                            label(l, &f.key, &f.label),
                            t("communication_pending_xp"),
                            xp.map(|v| l.format_integer(v))
                                .unwrap_or_else(|| "—".into())
                        ),
                        if value.is_null() {
                            "communication_add_region"
                        } else {
                            "communication_remove_region"
                        },
                        "communication_max_selected",
                        ToggleRegion,
                        MaxRegion,
                    )
                };
                u.left(
                    44,
                    951,
                    947,
                    57,
                    20,
                    if blocked { color } else { SOFT },
                    if blocked { msg } else { &help },
                );
                u.button(1005, 953, 400, 56, t(a), false, O(ca));
                u.button(1425, 953, 404, 56, t(b), false, O(cb));
                return;
            }
        }
        u.left(43, 958, 1788, 51, 21, color, msg);
    }
    fn independent(&self) -> bool {
        self.subject().0 == Team
            && (self.group() == Group::Tools
                || self
                    .draft
                    .keys()
                    .any(|&i| Group::of(&self.data.fields[i]) == Group::Money))
    }
    fn fields(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        let ids = self.indices();
        let mastery = self.group() == Group::Champions;
        if mastery {
            u.button(
                402,
                260,
                375,
                53,
                format!("{}  ›", t(self.player.subset.label())),
                false,
                O(CycleChampions),
            );
            if ids.is_empty() {
                u.mid(409, 466, 880, 55, 24, SOFT, t("no_results"))
            }
        } else {
            u.left(
                405,
                265,
                380,
                48,
                23,
                TEXT,
                t(self.group().key(self.subject().0)),
            );
        }
        u.left(795, 265, 238, 48, 20, SOFT, t("current"));
        u.left(1050, 265, 246, 48, 20, VIOLET, t("proposed"));
        for (row, &i) in ids.iter().skip(self.page * ROWS).take(ROWS).enumerate() {
            let f = &self.data.fields[i];
            let y = 329 + row as i32 * 58;
            let selected = Some(i) == self.selected;
            let draft = self.staged(i);
            let raw = draft.as_ref();
            u.block(
                397,
                y,
                911,
                52,
                if selected {
                    "#204b4eff"
                } else if row % 2 == 0 {
                    INK
                } else {
                    "#152133ff"
                },
                7,
            );
            let offset = if mastery { 57 } else { 0 };
            if mastery && f.editable {
                let checked = self.player.checked.contains(&f.key);
                u.button(
                    406,
                    y + 4,
                    45,
                    44,
                    if checked { "✓" } else { "+" },
                    checked,
                    O(CheckChampion(i)),
                )
            }
            u.left(
                413 + offset,
                y,
                367 - offset,
                52,
                20,
                if selected {
                    MINT
                } else if f.editable {
                    TEXT
                } else {
                    SOFT
                },
                label(l, &f.key, &f.label),
            );
            u.left(795, y, 242, 52, 20, TEXT, current(l, f));
            if let Some(s) = raw {
                let v = proposed(f, s);
                u.left(
                    1050,
                    y,
                    246,
                    52,
                    20,
                    if v.is_some() { VIOLET } else { GOLD },
                    v.map(|v| show(l, &f.key, &v))
                        .unwrap_or_else(|| t("invalid_value").into()),
                );
            } else {
                u.left(
                    1050,
                    y,
                    240,
                    52,
                    18,
                    SOFT,
                    if f.editable { "—" } else { t("of_read") },
                )
            }
            u.hit(397 + offset, y, 911 - offset, 52, O(Row(i)));
        }
        let n = ids.len().div_ceil(ROWS).max(1);
        if self.page > 0 {
            u.button(401, 861, 187, 45, t("previous"), false, O(Page(false)))
        }
        u.mid(
            718,
            860,
            260,
            43,
            20,
            SOFT,
            format!("{}  /  {n}", self.page + 1),
        );
        if self.page + 1 < n {
            u.button(1118, 861, 186, 45, t("next"), false, O(Page(true)))
        }
    }
    fn tools(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        let team = self.subject().0 == Team;
        let player = self.subject().0 == Athlete;
        let mastery = self.group() == Group::MasteryRule;
        u.left(
            419,
            288,
            866,
            55,
            28,
            TEXT,
            t(self.group().key(self.subject().0)),
        );
        u.left(
            419,
            360,
            870,
            52,
            21,
            SOFT,
            t(if mastery {
                "pl_rule_hint"
            } else if player {
                "pl_stat_hint"
            } else if team {
                "of_three"
            } else {
                "of_ten"
            }),
        );
        for (i, k) in ["set_all", "of_adjust", "max_all"]
            .iter()
            .enumerate()
            .take(if team { 1 } else { 3 })
        {
            u.section(
                414 + 292 * i as i32,
                462,
                282,
                65,
                t(k),
                self.rule == i,
                O(Rule(i)),
            )
        }
        if self.rule != 2 {
            u.scout_field(0, 423, 582, 847, 66, &self.arg);
            let range;
            u.left(
                421,
                670,
                852,
                48,
                21,
                MINT,
                if team {
                    "0 – 1,000,000,000,000,000"
                } else if mastery && self.rule == 1 {
                    "−1000 … −1   /   +1 … +1000"
                } else if mastery {
                    range = format!("{} – 1000", self.highest_floor(&self.keys()));
                    &range
                } else if player && self.rule == 0 {
                    "0 – 100"
                } else if self.rule == 1 {
                    t("bx_adjust")
                } else {
                    "1 – 100"
                },
            );
        }
        if mastery {
            let keys = self.keys();
            let which = if self.player.checked.is_empty() {
                self.player.subset.label()
            } else {
                "mastery_checked"
            };
            u.left(
                423,
                739,
                862,
                46,
                22,
                MINT,
                format!("{}   ·   {}", t(which), keys.len()),
            );
            u.left(
                423,
                790,
                862,
                52,
                20,
                TEXT,
                keys.iter()
                    .take(5)
                    .filter_map(|k| k.strip_prefix("mastery."))
                    .collect::<Vec<_>>()
                    .join("   /   "),
            );
            u.left(423, 851, 862, 48, 19, SOFT, t("pl_filter_hint"));
        }
        u.left(1372, 535, 450, 44, 21, MINT, t("proposed"));
        let val = if self.rule == 2 {
            if mastery {
                "1000"
            } else {
                "100"
            }
        } else {
            self.arg.as_str()
        };
        u.left(1372, 601, 448, 60, 28, VIOLET, val);
        u.button(1372, 706, 456, 52, t("reset"), false, O(Reset));
    }
    fn review_panel(&self, u: &mut Ui, l: Locale, r: &OfficeReview) {
        let t = |k| l.text(k);
        let plan = self.plan().expect("validated office plan");
        u.left(260, 14, 411, 53, 25, TEXT, t("review_changes"));
        u.left(
            683,
            14,
            435,
            53,
            21,
            MINT,
            scope_name(l, &plan.scope, r.subject.1),
        );
        u.left(
            1123,
            14,
            726,
            53,
            21,
            SOFT,
            format!(
                "{}  {}   /   {}      ·      {}  {}",
                t("reviewed_records"),
                r.affected,
                r.scoped,
                t("reviewed_changes"),
                r.total
            ),
        );
        u.panel(24, 94, 1832, 727);
        for (x, w, key) in [
            (55, 343, kind(r.subject.0)),
            (405, 396, "of_field"),
            (811, 490, "current"),
            (1320, 490, "proposed"),
        ] {
            u.left(x, 112, w, 51, 21, SOFT, t(key))
        }
        for (i, line) in r.lines.iter().enumerate() {
            let y = 177 + i as i32 * 68;
            let e = &line.edit;
            u.block(
                42,
                y,
                1796,
                61,
                if i % 2 == 0 { INK } else { "#152133ff" },
                7,
            );
            u.left(
                55,
                y,
                339,
                61,
                21,
                MINT,
                format!("#{}   {}", e.id, line.name),
            );
            if let Some(lo) = line.floor {
                u.left(405, y, 393, 32, 20, TEXT, &line.label);
                u.left(
                    405,
                    y + 31,
                    393,
                    27,
                    17,
                    SOFT,
                    format!("{}   {}", t("rv_floor"), lo),
                );
            } else {
                u.left(405, y, 393, 61, 20, TEXT, label(l, &e.key, &line.label));
            }
            for (x, v, color) in [(811, &e.before, TEXT), (1320, &e.after, VIOLET)] {
                let text = show(l, &e.key, v);
                if e.key == "name" && text.chars().count() > 27 {
                    let chars: Vec<_> = text.chars().collect();
                    for (n, part) in chars.chunks(27).enumerate().take(3) {
                        u.left(
                            x,
                            y + n as i32 * 20,
                            490,
                            21,
                            16,
                            color,
                            part.iter().collect::<String>(),
                        )
                    }
                } else {
                    u.left(x, y, 490, 61, 21, color, text)
                }
            }
        }
        if self.independent() {
            u.mid(268, 840, 1340, 52, 20, GOLD, t("of_independent"));
            u.mid(
                770,
                787,
                340,
                30,
                18,
                SOFT,
                format!("{}   /   {}", r.page + 1, r.last() + 1),
            );
        }
        if r.page > 0 {
            u.button(46, 840, 214, 52, t("previous"), false, O(Page(false)))
        }
        if r.page < r.last() {
            u.button(1623, 840, 214, 52, t("next"), false, O(Page(true)))
        }
        if !self.independent() {
            u.mid(
                785,
                840,
                310,
                52,
                22,
                SOFT,
                format!("{}   /   {}", r.page + 1, r.last() + 1),
            );
        }
        u.button(46, 938, 329, 66, t("cancel"), false, O(Cancel));
        if r.page == r.last() && r.needs_ack(&plan) {
            u.button(
                430,
                938,
                1020,
                66,
                format!(
                    "[{}]   {}",
                    if self.armed { "×" } else { " " },
                    t("ack_pages")
                ),
                self.armed,
                O(Ack),
            )
        } else {
            u.mid(
                414,
                938,
                1050,
                66,
                21,
                GOLD,
                t(if r.page != r.last() {
                    "bx_review_hint"
                } else {
                    "cb_confirm"
                }),
            )
        }
        if r.page == r.last() && self.armed == r.needs_ack(&plan) {
            u.primary(1505, 938, 330, 66, t("apply"), O(Apply))
        } else {
            u.passive(1505, 938, 330, 66, t("apply"))
        }
    }
}
