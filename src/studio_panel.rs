//! All workspace routes use the same Design A surface and native text controls.
use super::*;
fn kind_key(k: RecordKind) -> &'static str {
    match k {
        Athlete => "players",
        Staff => "staff",
        Team => "teams",
    }
}
fn queue_field(l: Locale, key: &str) -> String {
    key.strip_prefix("mastery.")
        .map(str::to_owned)
        .unwrap_or_else(|| l.field_label(&format!("field.{key}")).into_owned())
}

impl State {
    pub(super) fn studio_panel(&self, u: &mut Ui) {
        if self.studio.page==Page::Lab && self.review.is_none() && self.studio.confirm.is_none() && self.pending.is_none() && !self.performance_review {
            self.plan.draw(u,self.locale);return
        }
        let l = self.locale;
        let t = |k| l.text(k);
        let rail = (matches!(self.studio.page, Page::Graphics | Page::Home)
            || self.studio.page == Page::Queue && self.staged.is_empty()
            || self.studio.page == Page::Move && self.transfer_source.is_none())
            && self.review.is_none()
            && self.studio.confirm.is_none()
            && self.pending.is_none();
        if rail {
            u.chrome();
        } else {
            u.logo();
        }
        if self.pending.is_some() {
            u.mid(80, 476, 1720, 80, 31, MINT, t("processing"));
            return;
        }
        if let Some(r) = &self.review {
            self.review_panel(u, r);
            return;
        }
        if let Some(q) = self.studio.confirm {
            let stale = self
                .studio
                .queue_guard
                .as_ref()
                .is_some_and(|(asked, rows)| {
                    self.studio.page != Page::Queue
                        || *asked != q
                        || rows != &self.staged
                        || matches!(q, Question::Remove(i) if !self.queue_row_visible(i))
                });
            if stale
                || matches!(q, Question::Remove(i) if i >= self.staged.len())
                || (q == Question::Clear && self.staged.is_empty())
            {
                u.panel(312, 301, 1256, 391);
                u.left(371, 353, 1122, 90, 27, GOLD, t("q_changed"));
                u.button(371, 522, 470, 68, t("cancel"), false, W(Cancel));
                return;
            }
            if let Question::Remove(i) = q {
                if let Some(d) = self.staged.get(i) {
                    let e = &d.edit;
                    u.panel(312, 230, 1256, 548);
                    u.heading(371, 270, 1122, 60, 34, t("ws_remove_title"));
                    u.left(
                        371,
                        345,
                        621,
                        46,
                        23,
                        MINT,
                        format!(
                            "{}  #{}   ·   {}",
                            t(kind_key(e.kind)),
                            e.id,
                            t(section_tab_key(d.section))
                        ),
                    );
                    u.left(1004, 345, 488, 46, 24, TEXT, &d.name_at_stage);
                    u.block(371, 407, 1122, 79, INK, 9);
                    u.left(394, 407, 433, 79, 25, TEXT, queue_field(l, &e.key));
                    let (before, after) = field_pair(l, &e.key, &e.before, &e.after);
                    u.mid(831, 407, 291, 79, 25, SOFT, before);
                    u.mid(1124, 407, 62, 79, 24, MINT, "→");
                    u.mid(1189, 407, 287, 79, 25, VIOLET, after);
                    u.left(371, 508, 1122, 58, 23, SOFT, t("ws_remove_note"));
                    u.button(371, 602, 470, 68, t("cancel"), false, W(Cancel));
                    u.primary(881, 602, 612, 68, t("ws_remove"), W(Confirm));
                    return;
                }
            }
            if q == Question::Clear {
                let records = self.queue_counts().iter().sum::<usize>();
                u.panel(312, 260, 1256, 502);
                u.heading(371, 301, 1122, 62, 34, t("q_clear_all"));
                u.block(371, 398, 1122, 85, INK, 9);
                u.left(
                    404,
                    398,
                    521,
                    85,
                    26,
                    VIOLET,
                    format!("{}  ·  {}", t("q_items"), self.staged.len()),
                );
                u.left(
                    943,
                    398,
                    519,
                    85,
                    26,
                    TEXT,
                    format!("{}  ·  {records}", t("reviewed_records")),
                );
                u.left(371, 504, 1122, 61, 23, GOLD, t("q_clear_note"));
                u.button(371, 602, 470, 68, t("cancel"), false, W(Cancel));
                u.primary(881, 602, 612, 68, t("discard"), W(Confirm));
                return;
            }
            u.panel(312, 277, 1256, 471);
            let key = match q {
                Question::Clear => "discard",
                Question::Scope => "reset_scope",
                Question::Undo => "ws_undo_batch",
                Question::Remove(_) => "ws_remove",
            };
            u.left(371, 331, 1106, 67, 36, GOLD, t(key));
            let name = match q {
                Question::Remove(_) => t("ws_empty").into(),
                Question::Scope => format!(
                    "{}   ·   {}",
                    scope_label(l, self.batch_scope, self.record_scope().as_ref()),
                    t(section_tab_key(self.section()))
                ),
                Question::Undo => t("ws_undo").into(),
                Question::Clear => format!("{}   ·   {}", t("pending_changes"), self.staged.len()),
            };
            u.left(371, 437, 1120, 59, 26, TEXT, name);
            if matches!(q, Question::Undo) {
                u.left(371, 511, 1120, 52, 23, SOFT, t("ws_undo_owner"));
            }
            u.button(371, 602, 470, 68, t("cancel"), false, W(Cancel));
            u.primary(881, 602, 612, 68, t(key), W(Confirm));
            return;
        }
        if rail {
            self.workspace_chrome(u);
        } else if !self.performance_review {
            // Full-width details keep their current context and locked actions.
            u.return_to(t("roster_source"), W(Dashboard));
            u.button(462, 14, 254, 46, t("ws_title"), false, W(Home));
            if self.studio.page == Page::Fields {
                u.button(731, 14, 254, 46, t("sc_results"), false, W(BackToList))
            } else {
                u.button(731, 14, 254, 46, t("sc_title"), false, W(ResumeScout))
            }
            u.button(
                1000,
                14,
                355,
                46,
                format!("{}  ·  {}", t("ws_queue"), self.staged.len()),
                self.studio.page == Page::Queue || !self.staged.is_empty(),
                W(Queue),
            );
            self.studio_language(u);
        }
        match self.studio.page {
            Page::Home | Page::Lab => self.workspace_panel(u),
            Page::Graphics => self.graphics_panel(u),
            Page::Fields => self.fields_panel(u),
            Page::Queue => self.queue_panel(u),
            Page::Move => self.move_panel(u),
        }
        let remind = self.status_key == "ready" && !u.fields.is_empty();
        let msg = match self.status_key {
            "ready" if remind => t("input_save_hint").into(),
            "error" => self.status_message.clone(),
            "rv_pending" => t("ws_locked").into(),
            k => format!("{}  {}", t(k), self.status_message),
        };
        u.left(
            if rail { 260 } else { 40 },
            978,
            if rail { 1390 } else { 1620 },
            44,
            22,
            if self.status_key == "ready" && !remind {
                SOFT
            } else {
                GOLD
            },
            msg,
        );
        u.mid(1682, 978, 157, 44, 19, SOFT, "v1.2");
    }
    // Pixel symbols, drawn with the same grid as the roster. Each run is a
    // single rectangle, independent of font coverage and game asset paths.
    fn symbol(u: &mut Ui, n: usize, x: i32, y: i32, color: &str) {
        const ICONS: [[u16; 12]; 6] = [
            [
                0x0f0, 0x30c, 0x402, 0x4f2, 0x9f9, 0xdfb, 0xdfb, 0xc03, 0x03a, 0x01c, 0x3c0, 0x7e0,
            ],
            [
                0x0f0, 0x6f6, 0x402, 0x5f2, 0x402, 0x5f2, 0x402, 0x5c2, 0x402, 0x402, 0x7fe, 0x000,
            ],
            [
                0x000, 0x060, 0x0f0, 0x6f6, 0x666, 0x000, 0x696, 0x979, 0x1f8, 0x1f8, 0x000, 0x000,
            ],
            [
                0x010, 0x018, 0x7fc, 0x7fe, 0x00c, 0x018, 0x180, 0x300, 0x7fe, 0x3fe, 0x180, 0x080,
            ],
            [
                0x000, 0x006, 0x006, 0x006, 0x066, 0x066, 0x066, 0x666, 0x666, 0x666, 0x000, 0xfff,
            ],
            [
                0x000, 0xfff, 0x801, 0x801, 0x801, 0x801, 0x801, 0xfff, 0xfff, 0x060, 0x1f8, 0x000,
            ],
        ];
        for (row, bits) in ICONS[n].iter().enumerate() {
            let mut col = 0;
            while col < 12 {
                if bits & (0x800 >> col) == 0 {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < 12 && bits & (0x800 >> col) != 0 {
                    col += 1;
                }
                u.block(
                    x + start * 5,
                    y + 5 * row as i32,
                    (col - start) * 5,
                    5,
                    color,
                    0,
                );
            }
        }
    }

    fn studio_language(&self, u: &mut Ui) {
        let l = self.locale;
        let name = if self.locale_override.is_none() {
            format!("{} · {}", l.text("automatic"), l.native_name())
        } else {
            l.native_name().into()
        };
        u.button(1375, 14, 295, 46, name, false, W(LocaleNext));
        u.button(1685, 14, 169, 46, l.text("close"), false, W(Close));
    }

    fn workspace_chrome(&self, u: &mut Ui) {
        let l = self.locale;
        let t = |k| l.text(k);
        if self.performance_review {
            u.left(
                260,
                11,
                950,
                52,
                27,
                TEXT,
                format!("{}    ›    {}", t("performance"), t("review_changes")),
            );
            u.image(29, 131, 31, 31, "lock");
            u.left(24, 183, 190, 52, 20, TEXT, t("review_changes"));
            return;
        }
        let (title, active) = match self.studio.page {
            Page::Graphics => ("performance", Port::Page(Tool::Graphics)),
            Page::Move => ("transfers", Port::Page(Tool::Transfers)),
            Page::Queue => ("ws_queue", Port::Page(Tool::Queue)),
            _ => ("ws_title", Port::Overview),
        };
        u.return_to(t("roster_source"), W(Dashboard));
        u.left(477, 10, 593, 54, 27, TEXT, t(title));
        if self.studio.page == Page::Graphics {
            u.button(1153, 14, 207, 46, t("refresh"), false, W(Refresh));
        }
        self.studio_language(u);
        u.tool_rail(l, active, self.staged.len(), |port| {
            Some(W(match port {
                Port::Overview => Home,
                Port::Roster => Dashboard,
                Port::Scout => ResumeScout,
                Port::Club if self.rail_club().is_some() && self.staged.is_empty() => ClubPage,
                Port::Club => return None,
                Port::Page(tool) => match tool {
                    Tool::Search(k) => Browse(k),
                    Tool::Queue => Queue,
                    Tool::Economy => Economy,
                    Tool::Graphics => Graphics,
                    Tool::Transfers => Move,
                },
            }))
        });
        self.rail_footer(u);
    }

    fn workspace_panel(&self, u: &mut Ui) {
        let t = |k| self.locale.text(k);
        u.primary(1080,14,278,46,t("p_title"),W(Plan(plan::Do::Open)));
        let (area, kind) = self.scout_destination();
        let count = self.checked_count(area, kind);
        u.panel(260, 96, 1594, 148);
        u.heading(
            292,
            112,
            1110,
            61,
            37,
            t(if self.can_resume_scout() {
                "ws_resume"
            } else {
                "p49_find"
            }),
        );
        let scope = if area == Area::Search {
            "search"
        } else {
            "ws_separate"
        };
        u.left(
            292,
            173,
            504,
            47,
            22,
            SOFT,
            format!("{}  ·  {}", t(kind_key(kind)), t(scope)),
        );
        u.left(
            832,
            173,
            477,
            47,
            22,
            SOFT,
            format!("{}  ·  {count}", t("selected")),
        );
        u.primary(1440, 139, 380, 61, t("ws_open_scout"), W(ResumeScout));
        for (y, key) in [(260, "sc_title"), (620, "rv_tools")] {
            u.heading(262, y, 1044, 56, 27, t(key));
        }
        for (i, (title, hint, cmd)) in [
            ("players", "ws_players", Browse(Athlete)),
            ("staff", "ws_people", Browse(Staff)),
            ("teams", "ws_clubs", Browse(Team)),
            ("transfers", "ws_moves", Move),
            ("economy", "ws_market", Economy),
            ("performance", "ws_video", Graphics),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 260 + i as i32 % 3 * 389;
            let y = 330 + i as i32 / 3 * 360;
            let accent = if i < 3 { MINT } else { VIOLET };
            u.panel(x, y, 371, 268);
            Self::symbol(u, i, x + 26, y + 34, accent);
            u.mid(x + 293, y + 34, 54, 60, 31, SOFT, "→");
            if let Browse(k) = cmd {
                let n = self.checked_count(Area::Search, k);
                if n > 0 {
                    u.mid(
                        x + 91,
                        y + 39,
                        202,
                        45,
                        19,
                        MINT,
                        format!("{}  {n}", t("selected")),
                    );
                }
            }
            u.left(x + 23, y + 124, 327, 53, 31, TEXT, t(title));
            u.left(x + 23, y + 182, 327, 49, 20, SOFT, t(hint));
            u.hit(x, y, 371, 268, W(cmd));
        }
        u.panel(1430, 278, 424, 680);
        u.heading(1456, 303, 366, 58, 28, t("ws_queue"));
        u.left(1456, 368, 282, 49, 20, SOFT, t("pending_changes"));
        u.mid(1743, 365, 83, 53, 30, VIOLET, self.staged.len().to_string());
        u.block(1456, 435, 370, 1, LINE, 0);
        for (i, k) in [Athlete, Staff, Team].into_iter().enumerate() {
            let n = self.staged.iter().filter(|d| d.edit.kind == k).count();
            let y = 449 + i as i32 * 56;
            u.left(1456, y, 279, 51, 22, SOFT, t(kind_key(k)));
            u.mid(
                1743,
                y,
                83,
                51,
                23,
                if n == 0 { SOFT } else { VIOLET },
                n.to_string(),
            );
        }
        u.button(1456, 644, 371, 60, t("ws_queue"), true, W(Queue));
        u.block(1456, 742, 371, 1, LINE, 0);
        if self.wage_undo.is_some() {
            u.button(1456, 782, 371, 57, t("ws_wage_undo"), false, W(Economy));
        } else {
            u.button(
                1456,
                782,
                371,
                57,
                t("ws_undo_batch"),
                false,
                W(Ask(Question::Undo)),
            );
        }
        u.button(
            1456,
            865,
            371,
            57,
            t(if self.compact {
                "expand_panel"
            } else {
                "restore_panel"
            }),
            false,
            W(Resize),
        );
    }
    fn review_panel(&self, u: &mut Ui, r: &Review) {
        let l = self.locale;
        let t = |k| l.text(k);
        u.left(
            322,
            13,
            if r.kind == super::super::super::PreviewKind::Staged {
                423
            } else {
                1004
            },
            53,
            30,
            if r.irreversible() { GOLD } else { TEXT },
            t(if r.irreversible() {
                "review_no_undo"
            } else {
                "review_changes"
            }),
        );
        u.mid(
            1412,
            13,
            425,
            53,
            24,
            MINT,
            format!("{}  {} / {}", t("page"), r.page + 1, r.pages),
        );
        let outside = if r.kind == super::super::super::PreviewKind::Staged {
            self.staged
                .iter()
                .filter(|d| {
                    let e = &d.edit;
                    !self
                        .reviewed_drafts
                        .contains(&(e.kind, e.id, e.key.clone()))
                })
                .count()
        } else {
            0
        };
        if outside > 0 {
            u.mid(
                755,
                13,
                631,
                53,
                23,
                GOLD,
                format!("{}  ·  {outside}", t("q_remaining")),
            );
        }
        u.panel(26, 84, 1828, 780);
        u.left(
            54,
            98,
            908,
            42,
            23,
            SOFT,
            format!(
                "{}  {}    ·    {}  {}",
                t("reviewed_records"),
                r.affected,
                t("reviewed_changes"),
                r.total
            ),
        );
        u.mid(1020, 98, 370, 42, 22, SOFT, t("current"));
        u.mid(1430, 98, 382, 42, 22, VIOLET, t("proposed"));
        for (i, c) in r.changes.iter().enumerate() {
            let y = 151 + i as i32 * 43;
            if i % 2 == 0 {
                u.block(44, y, 1788, 41, INK, 6)
            }
            if c.before.is_null() && c.after.is_null() {
                u.left(61, y, 1746, 41, 21, TEXT, l.field_label(&c.label));
                continue;
            }
            // The lineup belongs to the outgoing club. Its ID comes from
            // the server's reviewed lineup, never the player being moved.
            let identity = if r.irreversible() && c.label != "release_lineup" {
                let record = if r.kind == super::super::super::PreviewKind::Release {
                    self.browse.detail.as_ref().map(|d| &d.summary)
                } else {
                    self.transfer_source.as_ref()
                };
                record.map_or_else(|| c.name.clone(), |who| format!("#{}  {}", who.id, c.name))
            } else {
                c.name.clone()
            };
            u.left(61, y, 399, 41, 21, TEXT, identity);
            u.left(470, y, 533, 41, 21, SOFT, l.field_label(&c.label));
            let (a, b) = change_values(l, c);
            u.mid(1020, y, 370, 41, 21, TEXT, a);
            u.mid(1392, y, 36, 41, 22, MINT, "→");
            u.mid(1430, y, 382, 41, 21, VIOLET, b);
        }
        let hint = r
            .changes
            .iter()
            .find_map(|c| review_notice(&c.label))
            .unwrap_or(if !r.last() {
                "review_incomplete"
            } else if r.needs_ack() && !r.acknowledged {
                "ack_hint"
            } else if outside > 0 {
                "q_untouched"
            } else {
                "ready"
            });
        u.left(43, 871, 1790, 53, 22, GOLD, t(hint));
        u.button(38, 939, 245, 60, t("cancel"), false, W(Cancel));
        if r.page > 0 {
            u.button(303, 939, 204, 60, t("previous"), false, W(Next(false)))
        }
        if !r.last() {
            u.primary(1525, 939, 306, 60, t("next"), W(Next(true)))
        } else {
            if r.needs_ack() {
                u.button(
                    543,
                    939,
                    915,
                    60,
                    t(if r.irreversible() {
                        "ack_move"
                    } else {
                        "ack_pages"
                    }),
                    r.acknowledged,
                    W(Ack),
                )
            }
            if r.apply_request().is_some() {
                u.primary(1503, 939, 328, 60, t("apply"), W(Apply))
            } else {
                u.passive(1503, 939, 328, 60, t("apply"))
            }
        }
    }
    fn graphics_panel(&self, u: &mut Ui) {
        let l = self.locale;
        let t = |k| l.text(k);
        let review = self.performance_review;
        let status = self.performance.as_ref();
        let state = status.map(|p| p.state);
        let pending = matches!(
            state,
            Some(PresetState::PendingEnable | PresetState::PendingRestore)
        );
        let (key, color) = match state {
            Some(PresetState::Off) => ("performance_off", SOFT),
            Some(PresetState::On) => ("performance_on", MINT),
            Some(PresetState::PendingEnable) => ("performance_pending_enable", GOLD),
            Some(PresetState::PendingRestore) => ("performance_pending_restore", GOLD),
            None => ("perf_unavailable", GOLD),
        };
        // The current and proposed values come from one inspection. The
        // explicit preview still refreshes and owns the scheduling action.
        use crate::performance::PresetField;
        u.panel(260, 96, 1594, 141);
        u.heading(292, 108, 950, 62, 36, t("p49_settings"));
        u.left(292, 172, 962, 43, 21, SOFT, t("performance_settings_scope"));
        u.mid(1264, 117, 548, 56, 25, color, t(key));
        if let Some(p) = status {
            u.mid(
                1264,
                173,
                548,
                40,
                20,
                VIOLET,
                format!("{}   ·   {}", t("performance_preview"), p.changes.len()),
            );
        }
        u.panel(260, 258, 1036, 551);
        u.panel(1316, 258, 538, 551);
        u.heading(
            292,
            280,
            957,
            56,
            29,
            t(if review {
                "review_changes"
            } else {
                "performance_preview"
            }),
        );
        let Some(p) = status else {
            u.left(292, 395, 950, 56, 23, GOLD, t("perf_unavailable"));
            if review {
                u.button(1500, 848, 315, 67, t("cancel"), false, W(Cancel));
            }
            return;
        };
        if p.changes.is_empty() {
            u.mid(298, 444, 949, 110, 25, SOFT, t("ws_none"));
        } else {
            u.block(292, 360, 972, 51, "#223249ff", 7);
            u.left(313, 360, 365, 51, 20, SOFT, t("ws_setting"));
            u.mid(687, 360, 229, 51, 20, SOFT, t("current"));
            u.mid(1004, 360, 240, 51, 20, VIOLET, t("proposed"));
            for (i, c) in p.changes.iter().enumerate() {
                let y = 415 + i as i32 * 70;
                u.left(313, y, 365, 66, 23, TEXT, t(c.field.label_key()));
                u.mid(
                    687,
                    y,
                    229,
                    66,
                    23,
                    SOFT,
                    display_preset(l, c.field, &c.before),
                );
                u.mid(925, y, 70, 66, 23, SOFT, "→");
                u.mid(
                    1004,
                    y,
                    240,
                    66,
                    23,
                    VIOLET,
                    display_preset(l, c.field, &c.after),
                );
                u.block(292, y + 68, 972, 1, LINE, 0);
            }
        }
        // A partial restore can omit a dimension. Never substitute a nominal preset.
        let after = |field| {
            p.changes
                .iter()
                .find(|c| c.field == field)
                .map(|c| display_preset(l, c.field, &c.after))
                .unwrap_or_else(|| "—".into())
        };
        u.heading(1346, 280, 478, 56, 27, t("p49_display"));
        u.frame(1384, 379, 402, 214, "#536081ff", "#232a41ff", 12);
        u.mid(1394, 405, 382, 58, 21, SOFT, after(PresetField::ScreenMode));
        u.mid(
            1394,
            466,
            382,
            74,
            34,
            TEXT,
            format!(
                "{} × {}",
                after(PresetField::Width),
                after(PresetField::Height)
            ),
        );
        u.block(1552, 593, 66, 33, "#42516bff", 0);
        u.block(1493, 625, 184, 9, "#42516bff", 4);
        for (idx, field) in [PresetField::FrameLimit, PresetField::VerticalSync]
            .into_iter()
            .enumerate()
        {
            let y = 668 + idx as i32 * 59;
            u.left(1346, y, 300, 53, 21, SOFT, t(field.label_key()));
            u.mid(1650, y, 175, 53, 23, VIOLET, after(field));
        }
        u.panel(260, 828, 1594, 130);
        let can_apply = !pending && (p.state == PresetState::On || !p.changes.is_empty());
        if pending || can_apply {
            u.left(
                291,
                838,
                875,
                48,
                22,
                GOLD,
                t(if pending {
                    "performance_restart"
                } else {
                    "ws_exit"
                }),
            );
        }
        if let Some(error) = p.last_error {
            u.left(291, 893, 874, 48, 21, GOLD, t(error.message_key()));
        } else if !review && can_apply {
            u.left(291, 893, 874, 48, 21, SOFT, t("ws_check_preset"));
        }
        if p.preserved > 0 {
            u.left(313, 764, 793, 39, 18, VIOLET, t("performance_preserved"));
            u.mid(1122, 764, 112, 39, 21, VIOLET, p.preserved.to_string());
        }
        if review {
            u.button(1190, 862, 238, 61, t("cancel"), false, W(Cancel));
        }
        if can_apply {
            let action = if p.state == PresetState::On {
                "performance_restore"
            } else {
                "performance_enable"
            };
            if review {
                u.primary(1449, 862, 371, 61, t(action), W(Schedule));
            } else {
                u.primary(1449, 862, 371, 61, t("review_changes"), W(ShowPreset));
            }
        }
    }
    fn fields_panel(&self, u: &mut Ui) {
        let l = self.locale;
        let t = |k| l.text(k);
        let Some(d) = &self.browse.detail else {
            u.mid(100, 411, 1680, 120, 30, SOFT, t("record_unavailable"));
            return;
        };
        let r = &d.summary;
        let s = self.section();
        u.panel(24, 88, 418, 872);
        u.panel(458, 88, 838, 872);
        u.panel(1312, 88, 544, 872);
        u.left(
            50,
            115,
            364,
            56,
            29,
            TEXT,
            detail_heading(l, &r.name, d.retirement_year, 30),
        );
        u.left(
            50,
            175,
            369,
            45,
            22,
            MINT,
            format!("{}  #{}   ·   {}", t(kind_key(r.kind)), r.id, r.subtitle),
        );
        for (i, &tab) in self.sections().iter().enumerate() {
            u.section(
                50,
                251 + i as i32 * 66,
                363,
                56,
                t(section_tab_key(tab)),
                s == tab,
                W(Tab(i)),
            )
        }
        if r.kind == Athlete || (r.kind == Staff && r.team_id.is_some()) {
            u.button(51, 727, 363, 56, t("transfer"), false, W(Transfer))
        }
        if r.kind == Team {
            u.button(51, 727, 363, 56, t("rosters"), false, W(Roster))
        }
        if s == Section::Contracts && r.team_id.is_some() {
            u.button(51, 792, 363, 56, t("release_contract"), false, W(Release))
        }
        u.button(51, 876, 363, 51, t("refresh"), false, W(Refresh));
        u.heading(486, 112, 743, 51, 31, t("ws_batch"));
        u.left(489, 183, 386, 44, 22, SOFT, t("field_heading"));
        u.mid(881, 183, 186, 44, 22, SOFT, t("current"));
        u.mid(1075, 183, 190, 44, 22, VIOLET, t("proposed"));
        for i in 0..FIELD_ROWS {
            let Some(f) = self.field_at(i) else { break };
            let y = 234 + i as i32 * 62;
            let selected = self.active().is_some_and(|a| a.key == f.key);
            let (x, w) = if s == Section::Mastery {
                let checked = self.browse.checked_mastery.contains(&f.key);
                if f.editable {
                    u.button(
                        479,
                        y,
                        52,
                        54,
                        if checked { "✓" } else { "+" },
                        checked,
                        W(Check(i)),
                    )
                }
                (539, 733)
            } else {
                (479, 793)
            };
            u.block(x, y, w, 54, if selected { "#1d4849ff" } else { INK }, 8);
            u.hit(x, y, w, 54, W(Field(i)));
            u.left(
                x + 11,
                y,
                863 - x,
                54,
                21,
                if selected {
                    MINT
                } else if f.editable {
                    TEXT
                } else {
                    SOFT
                },
                l.field_label(&f.label),
            );
            let (current, proposed) = match self.staged_value(f) {
                Some(v) => field_pair(l, &f.key, &f.value, &v),
                None => (display_field(l, &f.key, &f.value), "—".to_owned()),
            };
            u.mid(881, y, 186, 54, 21, TEXT, current);
            u.mid(1075, y, 190, 54, 21, VIOLET, proposed);
        }
        let page = self.browse.field_page;
        let pages = self.field_count().div_ceil(FIELD_ROWS).max(1);
        if self.field_count() == 0 {
            u.mid(
                485,
                333,
                770,
                88,
                23,
                SOFT,
                t(if s == Section::Contracts {
                    "no_contract"
                } else {
                    "no_batch_fields"
                }),
            )
        }
        if page > 0 {
            u.button(482, 799, 189, 49, t("previous"), false, W(Next(false)))
        }
        if page + 1 < pages {
            u.button(1083, 799, 189, 49, t("next"), false, W(Next(true)))
        }
        u.mid(
            696,
            799,
            365,
            49,
            22,
            MINT,
            format!("{}  {} / {}", t("page"), page + 1, pages),
        );
        if s == Section::Mastery {
            u.button(
                481,
                874,
                337,
                54,
                t(self.browse.mastery_subset.label()),
                false,
                W(Subset),
            );
            u.button(
                829,
                874,
                443,
                54,
                format!(
                    "{}  ·  {}",
                    t("mastery_clear_checks"),
                    self.browse.checked_mastery.len()
                ),
                false,
                W(ClearChecks),
            )
        } else {
            u.left(489, 874, 772, 54, 21, SOFT, t("ws_hint"))
        }
        self.field_control(u);
        let scope = self.record_scope();
        let count = scope
            .as_ref()
            .map_or(0, |scope| self.scoped_drafts(scope).count());
        u.block(1334, 535, 500, 2, LINE, 0);
        u.button(
            1340,
            554,
            488,
            52,
            scope_label(l, self.batch_scope, scope.as_ref()),
            true,
            W(Scope),
        );
        if matches!(
            s,
            Section::Stats | Section::Team | Section::Staff | Section::Mastery
        ) {
            let checked = s == Section::Mastery && !self.browse.checked_mastery.is_empty();
            u.scout_field(1, 1340, 621, 197, 53, &self.studio.batch);
            u.button(
                1546,
                621,
                282,
                53,
                t(if s == Section::Team {
                    "set_budgets"
                } else if checked {
                    "mastery_set_checked"
                } else {
                    "set_all"
                }),
                false,
                W(Set),
            );
            if s != Section::Team {
                u.button(1340, 686, 231, 54, t("adjust_by"), false, W(Adjust));
                u.button(
                    1581,
                    686,
                    247,
                    54,
                    t(if checked {
                        "mastery_max_checked"
                    } else {
                        "max_all"
                    }),
                    false,
                    W(Max),
                );
            }
        }
        u.left(
            1341,
            763,
            488,
            46,
            22,
            VIOLET,
            format!("{}  ·  {}", t("pending_changes"), count),
        );
        if count > 0 {
            u.button(
                1340,
                813,
                488,
                50,
                t("reset_scope"),
                false,
                W(Ask(Question::Scope)),
            );
            u.primary(1340, 877, 488, 55, t("preview"), W(Preview))
        } else {
            u.passive(1340, 877, 488, 55, t("preview"))
        }
    }
    fn field_control(&self, u: &mut Ui) {
        use super::super::super::{is_contract_date, optional_bonus, trait_active};
        let l = self.locale;
        let t = |k| l.text(k);
        let Some(f) = self.active() else {
            u.left(1342, 121, 480, 57, 26, TEXT, t("choose_field"));
            if self.section() == Section::Mastery {
                u.left(1342, 245, 482, 48, 21, SOFT, t("ws_points"))
            }
            return;
        };
        let value = self.staged_value(f).unwrap_or_else(|| f.value.clone());
        u.left(1342, 116, 485, 56, 26, TEXT, l.field_label(&f.label));
        let choice = crate::records::field_options(&f.key).is_some();
        let hint = if !f.editable {
            t("uneditable").into()
        } else if optional_bonus(&f.key) {
            t("contract_bonus_amount").into()
        } else if is_contract_date(&f.key) {
            t("date_input_hint").into()
        } else if let (Some(min), Some(max)) = (f.min, f.max) {
            format!(
                "{}  ·  {min} – {max}",
                t(if f.section == Section::Mastery {
                    "ws_points"
                } else {
                    "proposed"
                })
            )
        } else {
            t("proposed").into()
        };
        u.left(1341, 176, 481, 45, 21, SOFT, hint);
        if f.editable {
            if choice {
                u.button(
                    1340,
                    238,
                    488,
                    56,
                    format!("{}   ⇄", display_field(l, &f.key, &value)),
                    true,
                    W(Choice),
                )
            } else {
                u.scout_field(0, 1340, 238, 263, 56, &self.studio.value);
                u.primary(1614, 238, 214, 56, t("stage"), W(Stage));
            }
        }
        if f.section == Section::Languages {
            if let (Some(id), Some(c)) = (
                crate::communication::region_for_key(&f.key),
                self.browse
                    .detail
                    .as_ref()
                    .and_then(|d| d.communication.as_ref()),
            ) {
                let row = c.regions.iter().find(|p| p.id == id);
                let label = if c.native_region == Some(id) {
                    "communication_native"
                } else if row.is_some_and(|p| p.learned) {
                    "communication_language_learned"
                } else {
                    "communication_language_available"
                };
                u.left(1341, 310, 486, 41, 21, SOFT, t(label));
                u.left(
                    1341,
                    354,
                    486,
                    41,
                    21,
                    SOFT,
                    format!(
                        "{} · {}",
                        t("communication_pending_xp"),
                        row.and_then(|p| p.pending_xp)
                            .map_or_else(|| "—".into(), |n| l.format_integer(n))
                    ),
                );
            }
            if f.editable {
                u.button(
                    1340,
                    413,
                    269,
                    57,
                    t(if value.is_null() {
                        "communication_add_region"
                    } else {
                        "communication_remove_region"
                    }),
                    false,
                    W(Region),
                );
                u.button(
                    1622,
                    413,
                    206,
                    57,
                    t("communication_max_selected"),
                    false,
                    W(MaxRegion),
                );
            }
        } else if f.editable && f.section == Section::Traits {
            u.button(
                1340,
                323,
                488,
                56,
                t(if value.as_i64().is_some_and(trait_active) {
                    "deactivate_trait"
                } else {
                    "activate_trait"
                }),
                false,
                W(Trait),
            );
            u.button(1340, 398, 488, 56, t("remove_trait"), false, W(ClearTrait))
        } else if f.editable && f.value.is_number() && !self.browse.selection.is_empty() {
            u.left(
                1341,
                324,
                480,
                54,
                22,
                SOFT,
                format!(
                    "{}   ·   {}",
                    t("selected_records"),
                    self.browse.selection.len()
                ),
            );
            u.button(1340, 395, 488, 56, t("bulk_preview"), false, W(Bulk))
        }
    }
    fn empty_queue(&self, u: &mut Ui) {
        let t = |k| self.locale.text(k);
        u.panel(260, 96, 829, 862);
        u.panel(1110, 96, 744, 862);
        for (x, y, w, h) in [
            (111, 310, 65, 8),
            (111, 331, 45, 8),
            (95, 352, 8, 40),
            (184, 352, 8, 40),
            (95, 388, 97, 8),
            (96, 352, 32, 8),
            (160, 352, 32, 8),
            (123, 359, 42, 8),
        ] {
            u.block(x + 531, y, w, h, MINT, 1);
        }
        u.mid(
            286,
            443,
            779,
            44,
            21,
            MINT,
            format!("{}   0", t("pending_changes")),
        );
        u.mid(286, 498, 779, 82, 38, TEXT, t("ws_empty"));
        let key = if self.can_resume_scout() {
            "ws_resume"
        } else {
            "ws_open_scout"
        };
        u.primary(460, 640, 429, 63, t(key), W(ResumeScout));
        u.heading(1150, 145, 671, 65, 32, t("ws_start"));
        for (i, (label, detail)) in [
            ("sc_title", "ws_find"),
            ("stage", "ws_enter"),
            ("preview", "ws_inspect"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 256 + i as i32 * 216;
            u.block(1150, y, 663, 1, LINE, 0);
            u.left(1150, y + 46, 56, 56, 23, VIOLET, format!("0{}", i + 1));
            u.left(1209, y + 46, 602, 56, 26, TEXT, t(label));
            u.left(1150, y + 113, 661, 51, 21, SOFT, t(detail));
        }
    }
    fn queue_panel(&self, u: &mut Ui) {
        let l = self.locale;
        let t = |k| l.text(k);
        let n = self.staged.len();
        if n == 0 {
            self.empty_queue(u);
            return;
        }
        let p = self.queue_slice();
        let counts = self.queue_counts();
        u.panel(27, 95, 1826, 123);
        u.heading(54, 105, 505, 57, 33, t("pending_changes"));
        u.left(54, 162, 1311, 42, 21, SOFT, t("q_guide"));
        for (idx, (key, count)) in ["players", "staff", "teams"]
            .into_iter()
            .zip(counts)
            .enumerate()
        {
            let x = 580 + idx as i32 * 258;
            u.mid(x, 112, 162, 47, 22, SOFT, t(key));
            u.mid(
                x + 163,
                112,
                84,
                47,
                25,
                if count == 0 { SOFT } else { MINT },
                count.to_string(),
            );
        }
        u.button(
            1405,
            127,
            403,
            56,
            t("discard"),
            false,
            W(Ask(Question::Clear)),
        );

        u.panel(27, 234, 1826, 724);
        u.left(67, 242, 420, 48, 21, SOFT, t("ws_record"));
        u.left(533, 242, 204, 48, 21, SOFT, t("ws_section"));
        u.left(745, 242, 315, 48, 21, SOFT, t("ws_field"));
        u.mid(1065, 242, 492, 48, 21, SOFT, t("ws_value_pair"));
        for (i, d) in self
            .staged
            .iter()
            .enumerate()
            .skip(p * QUEUE_ROWS)
            .take(QUEUE_ROWS)
        {
            let y = 295 + 58 * (i % QUEUE_ROWS) as i32;
            let e = &d.edit;
            u.block(
                47,
                y,
                1555,
                54,
                if i % 2 == 0 { INK } else { "#172334ff" },
                6,
            );
            // A truncated label must never consume space reserved for the numeric identity.
            u.left(66, y, 137, 54, 20, SOFT, t(kind_key(e.kind)));
            u.left(205, y, 116, 54, 22, MINT, format!("#{}", e.id));
            u.left(322, y, 200, 54, 23, TEXT, &d.name_at_stage);
            u.left(533, y, 204, 54, 21, SOFT, t(section_tab_key(d.section)));
            u.left(745, y, 315, 54, 21, TEXT, queue_field(l, &e.key));
            let (before, after) = field_pair(l, &e.key, &e.before, &e.after);
            u.mid(1065, y, 228, 54, 22, TEXT, before);
            u.mid(1294, y, 34, 54, 22, SOFT, "→");
            u.mid(1329, y, 228, 54, 22, VIOLET, after);
            u.mid(1560, y, 35, 54, 25, MINT, "›");
            u.hit(47, y, 1555, 54, W(Load(i)));
            u.button(
                1617,
                y + 2,
                213,
                50,
                t("ws_remove"),
                false,
                W(Ask(Question::Remove(i))),
            );
        }
        let pages = n.div_ceil(QUEUE_ROWS);
        u.block(54, 881, 1767, 1, LINE, 0);
        u.left(
            67,
            889,
            592,
            55,
            22,
            SOFT,
            format!(
                "{}    {}–{} / {}",
                t("q_items"),
                p * QUEUE_ROWS + 1,
                n.min((p + 1) * QUEUE_ROWS),
                n
            ),
        );
        if p > 0 {
            u.button(721, 892, 268, 52, t("previous"), false, W(QueuePage(false)))
        }
        u.mid(
            1007,
            892,
            531,
            52,
            23,
            TEXT,
            format!("{}  {} / {}", t("page"), p + 1, pages),
        );
        if p + 1 < pages {
            u.button(1557, 892, 273, 52, t("next"), false, W(QueuePage(true)))
        }
    }
    fn move_panel(&self, u: &mut Ui) {
        let t = |k| self.locale.text(k);
        let source = self.transfer_source.as_ref();
        let Some(s) = source else {
            u.panel(260, 96, 1594, 139);
            u.heading(292, 107, 1524, 58, 35, t("p49_move"));
            u.left(292, 168, 1524, 48, 22, SOFT, t("ws_pick"));
            u.panel(260, 254, 1594, 87);
            for (i, key) in ["ws_source", "destination_team", "review_changes"]
                .into_iter()
                .enumerate()
            {
                let x = 296 + i as i32 * 521;
                u.left(
                    x,
                    264,
                    483,
                    63,
                    23,
                    if i == 0 { MINT } else { SOFT },
                    format!("0{}    {}", i + 1, t(key)),
                );
            }
            u.panel(260, 361, 877, 448);
            u.heading(291, 380, 810, 58, 27, t("ws_source"));
            for (i, (label, hint, cmd)) in [
                ("players", "ws_guide_player", Source),
                ("staff", "ws_guide_staff", StaffSource),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 467 + i as i32 * 164;
                let color = if i == 0 { MINT } else { VIOLET };
                u.block(291, y, 814, 143, INK, 11);
                Self::symbol(u, i, 318, y + 39, color);
                u.left(409, y + 16, 582, 56, 29, TEXT, t(label));
                u.left(409, y + 74, 626, 48, 21, SOFT, t(hint));
                u.mid(1036, y + 31, 56, 74, 33, color, "→");
                u.hit(291, y, 814, 143, W(cmd));
            }
            u.panel(1158, 361, 696, 448);
            u.heading(1192, 380, 612, 58, 27, t("destination_team"));
            u.image(1469, 497, 72, 72, "lock");
            u.mid(1193, 598, 625, 60, 26, SOFT, t("p49_first"));
            u.passive(1192, 702, 628, 65, t("transfer_pick_team"));
            u.frame(260, 830, 1594, 128, "#463937ff", "#251f21ff", 12);
            u.left(294, 845, 1524, 47, 24, GOLD, t("review_no_undo"));
            u.left(294, 895, 1524, 45, 22, TEXT, t("p49_move_check"));
            return;
        };
        let staff = s.kind == Staff;
        u.panel(25, 97, 1830, 525);
        u.heading(69, 124, 575, 68, 37, t("transfers"));
        u.block(651, 127, 866, 63, "#392f2aff", 10);
        u.mid(669, 127, 830, 63, 24, GOLD, t("review_no_undo"));
        if source.is_some() && !staff {
            u.button(1556, 133, 248, 54, t("refresh"), false, W(Refresh));
        }
        for (i, (item, title, cmd)) in [
            (
                source,
                if staff { "staff" } else { "source_player" },
                Source,
            ),
            (
                self.transfer_destination.as_ref(),
                "transfer_pick_team",
                Destination,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 69 + i as i32 * 925;
            let accent = if i == 0 { MINT } else { VIOLET };
            u.block(x, 222, 810, 187, INK, 11);
            let name = item.map_or_else(
                || {
                    t(if i == 0 {
                        "ws_source"
                    } else {
                        "destination_team"
                    })
                    .into()
                },
                |r| {
                    let label = format!("#{}    {}", r.id, r.name);
                    if r.kind == Team || r.subtitle.trim().is_empty() && !r.free_agent {
                        label
                    } else {
                        format!("{label}    ·    {}", scout::cell(r, self.locale, 1))
                    }
                },
            );
            u.block(
                x + 32,
                248,
                52,
                48,
                if i == 0 { "#183e42ff" } else { "#302f4bff" },
                9,
            );
            u.mid(x + 32, 248, 52, 48, 23, accent, format!("0{}", i + 1));
            u.left(x + 106, 242, 666, 61, 27, accent, name);
            if i == 0 {
                u.button(
                    x + 32,
                    320,
                    357,
                    60,
                    t("players"),
                    source.is_some() && !staff,
                    W(Source),
                );
                u.button(x + 410, 320, 367, 60, t("staff"), staff, W(StaffSource));
            } else if source.is_some() {
                u.button(x + 32, 320, 745, 60, t(title), false, W(cmd));
            } else {
                u.passive(x + 32, 320, 745, 60, t(title));
            }
        }
        u.mid(886, 266, 98, 92, 36, SOFT, "→");
        let note = if staff {
            "staff_move_note"
        } else if s.free_agent {
            "transfer_fair_salary"
        } else {
            "transfer_fee_note"
        };
        if !staff && !s.free_agent {
            u.left(70, 500, 322, 61, 23, TEXT, t("ct_fee"));
            u.scout_field(2, 402, 500, 412, 61, &self.studio.fee);
        }
        let block = if staff
            && self
                .transfer_destination
                .as_ref()
                .is_some_and(|d| Some(d.id) == s.team_id)
        {
            Some("ws_already_here")
        } else {
            self.transfer_block()
        };
        let owner_destination = self.move_basis().is_some_and(|b| {
            b.owner.is_some() && b.owner == self.transfer_destination.as_ref().map(|d| d.id)
        });
        if let Some(reason) = block.filter(|why| {
            self.transfer_destination.is_some() && (!owner_destination || *why == "same_team")
        }) {
            u.left(70, 420, 1712, 56, 23, GOLD, t(reason));
        } else {
            u.left(70, 420, 1712, 56, 23, SOFT, t(note));
        }
        if self.transfer_destination.is_some() && block.is_none() {
            u.primary(1329, 496, 475, 67, t("preview"), W(Preview));
        } else {
            u.passive(1329, 496, 475, 67, t("preview"));
        }
        u.panel(25, 648, 1830, 312);
        if staff {
            u.left(
                70,
                668,
                1714,
                61,
                29,
                TEXT,
                format!("{}   ·   #{}   {}", t("contracts"), s.id, s.name),
            );
            for (index, (key, col)) in [
                ("teams", 1),
                ("comparison_age", 3),
                ("comparison_wage", 6),
                ("comparison_end", 7),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 70 + index as i32 * 439;
                u.block(x, 756, 417, 151, INK, 10);
                u.left(x + 22, 774, 371, 44, 20, SOFT, t(key));
                u.left(
                    x + 22,
                    821,
                    371,
                    60,
                    25,
                    if col == 1 { MINT } else { TEXT },
                    scout::cell(s, self.locale, col),
                );
            }
            return;
        }
        u.left(70, 668, 388, 58, 29, TEXT, t("mk_offers"));
        let Some(b) = self.move_basis() else {
            u.left(70, 749, 1675, 70, 23, GOLD, t("ws_load_terms"));
            return;
        };
        let options = market::Options::new(&b.agreement, b.owner, b.policy);
        let club = b.owner.map_or_else(|| "—".into(), |v| format!("#{v}"));
        u.left(
            463,
            670,
            514,
            56,
            22,
            MINT,
            format!("{}   {club}", t("mk_owner")),
        );
        u.left(
            984,
            670,
            816,
            56,
            21,
            VIOLET,
            format!(
                "{}   {}",
                t("signing_policy"),
                market::panel::policy_text(self.locale, b.policy)
            ),
        );
        let message = options.message;
        let accent = if message == "ct_news" { MINT } else { GOLD };
        u.block(70, 741, 1734, 64, INK, 8);
        u.left(96, 743, 1685, 59, 23, accent, t(message));
        for (i, act) in market::ACTIONS.into_iter().enumerate() {
            let x = 70 + i as i32 * 585;
            let label = t(market::offer_key(act));
            if options.allows(act) {
                u.button(x, 844, 564, 65, label, false, W(Offer(act)))
            } else {
                u.passive(x, 844, 564, 65, label)
            }
        }
    }
}
