use super::*;
use std::collections::BTreeSet;
fn badge(r: Option<Rule>) -> String {
    match r {
        Some(Rule::Set(n)) => format!("= {n}"),
        Some(Rule::Adjust(n)) => format!("{n:+}"),
        None => "—".into(),
    }
}
impl Page {
    pub(in crate::client::roster_view) fn draw(&self, u: &mut Ui, l: Locale, v: &View) {
        let t = |s| l.text(s);
        let review = self.review.is_some();
        let edit = !review && self.mode == Mode::Edit;
        let library = self.mode == Mode::Library;
        let rules = if library {
            self.selected().map(|(_, r)| *r)
        } else {
            self.rules()
        };
        let plan = Plan {
            players: self.players.clone(),
            rules: rules.unwrap_or([None; FIELDS]),
        };
        let cells = plan.cells();
        let changes = cells.iter().filter(|c| c.before != c.after).count();
        let affected = cells
            .iter()
            .filter(|c| c.before != c.after)
            .map(|c| c.player)
            .collect::<BTreeSet<_>>()
            .len();
        let capped = cells.iter().filter(|c| c.capped).count();
        let valid = rules.is_some_and(|r| bulk::valid(&r));
        let label = if review {
            "review_changes"
        } else if library {
            "bx_presets"
        } else if self.mode == Mode::Save {
            "bx_save"
        } else {
            "bx_open"
        };
        u.block(0, 0, 306, 1040, "#101c2aff", 12);
        u.logo();
        u.block(18, 83, 268, 1, LINE, 0);
        u.left(24, 98, 248, 36, 19, SOFT, t("stats"));
        for i in 0..FIELDS {
            let y = 148 + i as i32 * 61;
            let active = edit && self.field == i;
            let r = if library {
                Ok(plan.rules[i])
            } else {
                parse(&self.raw[i], self.adjust[i])
            };
            let marked = r != Ok(None);
            u.block(
                14,
                y,
                278,
                53,
                if active { "#204b4eff" } else { "#18273aff" },
                8,
            );
            u.left(
                28,
                y,
                188,
                53,
                19,
                if active { MINT } else { TEXT },
                skill(l, i),
            );
            u.mid(
                219,
                y,
                66,
                53,
                18,
                if r.is_err() {
                    GOLD
                } else if marked {
                    VIOLET
                } else {
                    SOFT
                },
                r.map(badge).unwrap_or_else(|_| "!".into()),
            );
            if edit && !active {
                u.hit(14, y, 278, 53, Input::Select(i))
            }
        }
        if self.allowed_undo(v).is_some() {
            u.button(16, 907, 273, 54, t("undo"), false, Input::Undo)
        } else {
            u.mid(
                16,
                902,
                272,
                44,
                18,
                SOFT,
                format!("{}  ·  {}", t("stats"), plan.rules.iter().flatten().count()),
            )
        }
        u.left(333, 14, 438, 51, 30, TEXT, t(label));
        u.button(1070, 17, 166, 44, l.native_name(), false, Input::Language);
        if edit {
            if !self.clean() {
                u.button(1252, 17, 258, 44, t("rv_discard"), false, Input::Discard);
            } else {
                u.button(1252, 17, 258, 44, t(if self.from_scout { "sc_title" } else { "rv_back" }), false, Input::Back);
            }
            if changes > 0 && valid {
                u.primary(1525, 17, 326, 44, t("preview"), Input::Preview)
            } else {
                u.passive(1525, 17, 326, 44, t("preview"))
            }
        } else {
            u.button(1252, 17, 258, 44, t("cancel"), false, Input::CancelReview);
            if review {
                if self.confirm().is_some() {
                    u.primary(1525, 17, 326, 44, t("apply"), Input::Apply)
                } else if self
                    .review
                    .as_ref()
                    .is_some_and(|r| r.page + 1 == cells.len().div_ceil(ROWS))
                {
                    u.passive(1525, 17, 326, 44, t("apply"))
                } else {
                    u.primary(1525, 17, 326, 44, t("rv_next"), Input::Page(true))
                }
            } else if library {
                if !self.deleting {
                    u.primary(1525, 17, 326, 44, t("bx_load"), Input::LoadPreset)
                }
            } else if self.modified_presets(true).is_ok() {
                u.primary(1525, 17, 326, 44, t("bx_save"), Input::SaveRecipe)
            } else {
                u.passive(1525, 17, 326, 44, t("bx_save"))
            }
        }
        u.panel(328, 84, 1524, 139);
        for (i, (key, n, c)) in [
            ("selected", self.players.len(), TEXT),
            ("bx_affected", affected, MINT),
            ("bx_changes", changes, VIOLET),
            ("bx_same", cells.len() - changes, SOFT),
            ("bx_capped", capped, if capped > 0 { GOLD } else { SOFT }),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 360 + i as i32 * 300;
            if i > 0 {
                u.block(x - 24, 107, 1, 90, LINE, 0)
            }
            u.left(x, 105, 254, 34, 19, SOFT, t(key));
            u.left(x, 141, 254, 60, 40, c, n.to_string());
        }
        u.panel(328, 242, 900, 725);
        u.panel(1246, 242, 606, 725);
        if library {
            self.library_panel(u, l)
        } else {
            u.left(
                350,
                254,
                560,
                48,
                24,
                TEXT,
                if review {
                    t("bx_review").to_owned()
                } else {
                    skill(l, self.field)
                },
            );
            let pag = self.review.as_ref().map_or(self.page, |r| r.page);
            let total = if review {
                cells.len()
            } else {
                self.players.len()
            };
            let pages = total.div_ceil(ROWS);
            u.mid(
                968,
                256,
                226,
                44,
                19,
                SOFT,
                format!("{}   /   {}", pag + 1, pages),
            );
            u.block(348, 311, 860, 1, LINE, 0);
            u.left(364, 319, 300, 33, 17, SOFT, t("players"));
            for (x, w, key) in [
                (674, 166, "stats"),
                (852, 104, "current"),
                (964, 124, "proposed"),
                (1091, 108, "rv_delta"),
            ] {
                u.mid(x, 319, w, 33, 17, SOFT, t(key))
            }
            for i in 0..ROWS {
                let j = pag * ROWS + i;
                if j >= total {
                    break;
                }
                let (p, f, b, a, clipped) = if review {
                    let c = &cells[j];
                    let p = self.players.iter().find(|p| p.id == c.player).unwrap();
                    (p, c.field, c.before, c.after, c.capped)
                } else {
                    let p = &self.players[j];
                    let b = p.stats[self.field];
                    let (a, c) = parse(&self.raw[self.field], self.adjust[self.field])
                        .ok()
                        .flatten()
                        .map_or((b, false), |rule| rule.apply(b));
                    (p, self.field, b, a, c)
                };
                let y = 358 + i as i32 * 59;
                let tint = if clipped {
                    GOLD
                } else if b != a {
                    VIOLET
                } else {
                    SOFT
                };
                u.block(
                    346,
                    y,
                    864,
                    55,
                    if i % 2 == 0 { INK } else { "#152031ff" },
                    6,
                );
                u.left(361, y + 1, 88, 53, 17, SOFT, format!("#{}", p.id));
                u.left(449, y, 216, 29, 19, TEXT, &p.name);
                u.left(
                    449,
                    y + 27,
                    216,
                    25,
                    15,
                    SOFT,
                    p.team
                        .as_ref()
                        .map(|(id, n)| format!("#{id}  {n}"))
                        .unwrap_or_else(|| t("rv_free").to_owned()),
                );
                if review {
                    u.mid(674, y, 166, 55, 17, TEXT, skill(l, f))
                } else {
                    for (dy, value, color) in [(18, b, MINT), (31, a, tint)] {
                        u.block(684, y + dy, 147, 7, LINE, 3);
                        if value > 0 {
                            u.block(684, y + dy, 147 * value as i32 / 100, 7, color, 3)
                        }
                    }
                }
                u.mid(852, y, 104, 55, 21, TEXT, b.to_string());
                u.mid(
                    964,
                    y,
                    124,
                    55,
                    21,
                    tint,
                    format!("{a}{}", if clipped { " *" } else { "" }),
                );
                u.mid(
                    1091,
                    y,
                    108,
                    55,
                    19,
                    if a > b {
                        MINT
                    } else if a < b {
                        GOLD
                    } else {
                        SOFT
                    },
                    if a == b {
                        "—".into()
                    } else {
                        format!("{:+}", a as i16 - b as i16)
                    },
                );
            }
            if self.mode == Mode::Edit {
                if pag > 0 {
                    u.button(352, 900, 76, 44, "‹", false, Input::Page(false))
                }
                if pag + 1 < pages {
                    u.button(1128, 900, 76, 44, "›", false, Input::Page(true))
                }
            }
            let hidden = self.hidden > 0;
            u.mid(
                438,
                895,
                681,
                54,
                18,
                if hidden { GOLD } else { SOFT },
                if hidden {
                    format!("{}  ·  {}", t("hidden_selected"), self.hidden)
                } else {
                    t("bx_all").to_owned()
                },
            );
            if review {
                u.left(1280, 270, 535, 53, 25, TEXT, t("review_changes"));
                u.left(1280, 353, 535, 60, 21, VIOLET, t("bx_review_hint"));
                u.left(1280, 431, 535, 51, 19, SOFT, t("bx_all"));
                u.left(
                    1280,
                    516,
                    535,
                    60,
                    20,
                    if capped > 0 { GOLD } else { SOFT },
                    t("bx_bounds"),
                );
                u.block(1280, 613, 535, 1, LINE, 0);
                u.left(1280, 657, 535, 68, 19, TEXT, t("sf_cancel"));
                u.left(1280, 745, 535, 60, 19, MINT, t("rv_save_hint"));
                if let Some(r) = self.review.as_ref().filter(|r| r.page + 1 == pages) {
                    let mark = if r.armed { "[x]" } else { "[ ]" };
                    u.button(
                        1280,
                        851,
                        535,
                        75,
                        format!("{}  {}  ·  {}", mark, t("bx_ack"), self.players.len()),
                        r.armed,
                        Input::Arm,
                    );
                }
            } else if self.mode == Mode::Save {
                u.left(1280, 272, 532, 48, 26, TEXT, t("bx_save"));
                u.left(1280, 330, 532, 58, 19, SOFT, t("bx_rules"));
                u.left(1280, 434, 532, 46, 19, MINT, t("bx_name"));
                if let Err(e) = self.modified_presets(true) {
                    if !self.name.is_empty() {
                        u.left(1280, 570, 532, 44, 18, GOLD, t(e))
                    }
                }
                u.left(1280, 662, 532, 70, 19, SOFT, t("bx_keep"));
            } else {
                let adj = self.adjust[self.field];
                u.left(1280, 265, 535, 45, 25, TEXT, skill(l, self.field));
                u.button(1280, 334, 261, 54, t("bx_set"), !adj, Input::SetMode(false));
                u.button(1557, 334, 261, 54, t("bx_add"), adj, Input::SetMode(true));
                u.left(
                    1280,
                    416,
                    536,
                    52,
                    20,
                    if rules.is_none() { GOLD } else { SOFT },
                    t(if adj { "bx_adjust" } else { "rv_limit" }),
                );
                u.button(1280, 575, 163, 47, t("reset"), false, Input::Restore);
                u.left(1467, 567, 347, 62, 17, SOFT, t("bx_bounds"));
                u.block(1280, 663, 538, 1, LINE, 0);
                u.left(1280, 687, 532, 48, 23, TEXT, t("bx_presets"));
                if self.clean() && !self.library.is_empty() {
                    u.button(1280, 756, 261, 52, t("bx_load"), false, Input::Presets)
                } else {
                    u.passive(1280, 756, 261, 52, t("bx_load"))
                }
                if valid && self.writable {
                    u.button(1557, 756, 261, 52, t("bx_save"), false, Input::SaveAs)
                } else {
                    u.passive(1557, 756, 261, 52, t("bx_save"))
                }
                u.left(
                    1280,
                    845,
                    536,
                    60,
                    18,
                    SOFT,
                    t(if !self.writable {
                        "bx_locked"
                    } else {
                        "bx_rules"
                    }),
                );
            }
        }
        let (note, color) = if let Some(n) = self.notice {
            (
                n,
                if matches!(n, "bx_locked" | "bx_full" | "bx_exists") {
                    GOLD
                } else {
                    MINT
                },
            )
        } else if rules.is_none() {
            ("invalid_edit_value", GOLD)
        } else if valid && changes == 0 {
            ("no_change", GOLD)
        } else if review {
            ("rv_review_hint", VIOLET)
        } else {
            ("bx_hint", SOFT)
        };
        u.left(334, 977, 906, 44, 18, color, t(note));
        u.mid(1246, 977, 606, 44, 17, SOFT, t("rv_save"));
    }
    fn library_panel(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        u.left(367, 267, 800, 48, 24, TEXT, t("bx_presets"));
        for (i, (name, r)) in self.library.iter().take(MAX_PRESETS).enumerate() {
            let y = 341 + 74 * i as i32;
            let selected = self.pick == i;
            u.block(354, y, 848, 62, if selected { "#204b4eff" } else { INK }, 8);
            u.left(
                380,
                y,
                545,
                62,
                22,
                if selected { MINT } else { TEXT },
                name,
            );
            u.mid(
                939,
                y,
                242,
                62,
                17,
                SOFT,
                format!("{}  ·  {}", t("stats"), r.iter().flatten().count()),
            );
            u.hit(354, y, 848, 62, Input::PickPreset(i))
        }
        if let Some((name, _)) = self.selected() {
            u.left(1280, 272, 532, 52, 25, TEXT, name);
            u.left(1280, 362, 532, 62, 19, VIOLET, t("bx_rules"));
            u.left(1280, 461, 532, 61, 19, SOFT, t("bx_keep"));
            if self.writable {
                if self.deleting {
                    u.left(1280, 610, 532, 60, 19, GOLD, t("bx_sure"))
                }
                u.button(
                    1280,
                    706,
                    532,
                    52,
                    t(if self.deleting {
                        "bx_confirm_delete"
                    } else {
                        "bx_delete"
                    }),
                    false,
                    Input::DeletePreset,
                );
            }
        }
    }
}
