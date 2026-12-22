//! Fixed-height rows and shared column boundaries keep targets and labels aligned.
use super::*;
use Command as C;
use Input::Scout as S;

const WIDTHS: [i32; 8] = [251, 207, 167, 78, 123, 133, 210, 161];
fn columns(kind: RecordKind, hidden: &BTreeSet<String>) -> Vec<(usize, i32, i32)> {
    let mut keys = vec![0];
    if kind == Team {
        keys.push(8)
    } else {
        for (i, (key, ..)) in COMPARISON_COLUMNS.iter().enumerate() {
            if !hidden.contains(*key) && (kind == Athlete || matches!(i, 0 | 2 | 5 | 6)) {
                keys.push(i + 1)
            }
        }
    }
    let base = |i: usize| if i == 8 { 230 } else { WIDTHS[i] };
    let total: i32 = keys.iter().map(|k| base(*k)).sum();
    let mut x = 474;
    let mut result = vec![];
    for i in keys {
        let w = base(i) * 1330 / total;
        result.push((i, x, w));
        x += w;
    }
    result
}
fn heading(i: usize) -> (&'static str, Option<BrowseSort>) {
    match i {
        0 => ("sort_name", Some(BrowseSort::Name)),
        8 => ("region", None),
        k => {
            let (key, _, sort) = COMPARISON_COLUMNS[k - 1];
            (key, sort)
        }
    }
}
// Keep the entire role set on one line. The detail card uses full native labels.
pub(super) fn roles(r: &RecordSummary, l: Locale) -> String {
    if r.positions.is_empty() {
        return "—".into();
    }
    let names = r
        .positions
        .iter()
        .map(|p| {
            let key = format!("sc_role_{p}");
            l.text(&key).to_owned()
        })
        .collect::<Vec<_>>();
    if names.len() <= 2 {
        names.join(" / ")
    } else {
        r.positions
            .iter()
            .map(|p| match p.as_str() {
                "top" => "TOP",
                "jungle" => "JG",
                "mid" => "MID",
                "bottom" => "BOT",
                "support" => "SUP",
                _ => "?",
            })
            .collect::<Vec<_>>()
            .join("/")
    }
}
pub(in crate::client::roster_view) fn cell(r: &RecordSummary, l: Locale, i: usize) -> String {
    let value = match i {
        0 => Some(r.name.clone()),
        1 => {
            if r.free_agent {
                Some(l.text("free_agents").into())
            } else {
                (!r.subtitle.is_empty()).then(|| r.subtitle.clone())
            }
        }
        2 => (!r.positions.is_empty()).then(|| {
            r.positions
                .iter()
                .map(|p| l.field_label(&format!("field.position.{p}")).into_owned())
                .collect::<Vec<_>>()
                .join(" / ")
        }),
        3 => r.age.map(|v| l.format_integer(v)),
        4 => r.rating.map(|v| l.format_decimal(v)),
        5 => r.potential.map(|v| l.format_integer(v)),
        6 => r.salary.map(|v| l.format_decimal(v)),
        7 => r
            .contract_end
            .as_ref()
            .map(|v| l.format_date(date_only(v)).into_owned()),
        8 => r.region_id.map(|v| format!("#{v}  {}", region_label(l, v))),
        _ => None,
    };
    value.unwrap_or_else(|| "—".to_owned())
}
impl State {
    fn search_box(&self, u: &mut Ui) {
        u.scout_field(QUERY, 854, 101, 614, 46, &self.scout.values[QUERY]);
    }

    // Same native input and bounds on both sides of the reply. Only text
    // fields exist here. Old rows and action slots must not survive a read.
    fn loading_directory(&self, u: &mut Ui) {
        let t = |k| self.locale.text(k);
        let kind = match self.kind {
            Athlete => "players",
            Staff => "staff",
            Team => "teams",
        };
        u.left(477, 10, 560, 54, 27, TEXT, t("sc_title"));
        u.left(428, 99, 403, 50, 22, TEXT, t(kind));
        self.search_box(u);
        u.passive(1489, 99, 160, 50, t("search"));
        u.left(1668, 99, 182, 50, 19, SOFT, t("loading"));
        u.block(0, 74, 381, 854, "#111925ff", 9);
        if self.scout.pane == Pane::Filters {
            u.left(46, 104, 308, 46, 23, TEXT, t("filters"));
            u.block(27, 173, 328, 1, LINE, 0);
            self.filter_fields(u);
        } else {
            u.left(46, 104, 308, 46, 23, SOFT, t(kind));
        }
        u.panel(400, 186, 1456, 742);
        u.left(426, 204, 1374, 42, 24, TEXT, t("sc_results"));
        u.block(418, 262, 1412, 2, LINE, 0);
        u.mid(455, 450, 1340, 66, 32, MINT, t("loading"));
        u.mid(460, 530, 1330, 62, 24, TEXT, t("sc_type_now"));
        u.mid(460, 603, 1330, 53, 21, GOLD, t("input_save_hint"));
        u.left(44, 951, 1790, 56, 21, SOFT, t("sc_enter"));
    }

    pub(super) fn changed_search(&self) -> bool {
        self.scout.submitted(&self.browse).map_or(true, |(q, f)| {
            q != self.browse.query || f != self.browse.filters
        })
    }

    pub(super) fn scout_panel(&self, u: &mut Ui, writable: bool) {
        let l = self.locale;
        let t = |k| l.text(k);
        let sc = &self.scout;
        let b = &self.browse;
        // Keep the native field paths and rectangles stable while results load.
        u.block(0, 0, 1880, 75, "#111925ff", 10);
        u.block(0, 74, 1880, 1, LINE, 0);
        u.logo();
        if self.pending.is_some() {
            if self.search_form().is_some() {
                self.loading_directory(u);
            } else {
                u.panel(400, 400, 1080, 240);
                u.mid(450, 480, 980, 80, 32, MINT, t("loading"));
            }
            return;
        }
        if let Some(c) = &sc.consent {
            let (label, name, old, new) = match c {
                Consent::Checks(review) => return self.check_panel(u, review),
                Consent::Delete(n, ids) => ("delete_list", n, ids.len(), None),
                Consent::Replace(n, ids, other) => ("sc_replace", n, ids.len(), Some(other.len())),
            };
            u.panel(350, 273, 1180, 494);
            u.left(408, 320, 1000, 59, 32, GOLD, t(label));
            u.left(408, 410, 1064, 58, 27, TEXT, name);
            let counts = new.map_or_else(|| old.to_string(), |n| format!("{old}  →  {n}"));
            u.left(
                408,
                482,
                1000,
                55,
                23,
                SOFT,
                format!("{}    {counts}", t("players")),
            );
            u.button(410, 618, 350, 62, t("cancel"), false, S(C::Cancel));
            u.primary(1080, 618, 390, 62, t(label), S(C::Confirm));
            return;
        }
        u.return_to(t("roster_source"), S(C::Home));
        u.heading(477, 10, 195, 54, 27, t("sc_title"));
        u.hit(465, 12, 201, 49, S(C::Pane(Pane::Filters)));
        let msg = if self.status_key == "error" {
            &self.status_message
        } else {
            t(self.status_key)
        };
        if self.status_key != "ready" && self.status_key != "no_results" {
            u.mid(
                682,
                14,
                364,
                50,
                20,
                if matches!(
                    self.status_key,
                    "loading" | "tag_saved" | "list_saved" | "list_deleted"
                ) {
                    MINT
                } else {
                    GOLD
                },
                msg,
            );
        } else if self.area == Area::Transfers {
            u.mid(
                682,
                17,
                364,
                43,
                20,
                MINT,
                t(if self.kind == Team {
                    "destination_team"
                } else if self.kind == Staff {
                    "staff"
                } else {
                    "source_player"
                }),
            )
        } else {
            u.button(
                682,
                17,
                364,
                43,
                t(match self.area {
                    Area::Search => "pl_search",
                    Area::Staff => "ws_staff",
                    Area::Teams => "ws_teams",
                    _ => "pl_separate",
                }),
                self.area != Area::Search,
                S(C::Directory),
            );
        }
        if self.area != Area::Transfers {
            u.button(1061, 17, 166, 43, t("economy"), false, S(C::Economy))
        }
        u.button(1244, 17, 141, 43, l.native_name(), false, S(C::Language));
        u.button(1398, 17, 126, 43, t("rv_refresh"), false, S(C::Refresh));
        u.button(
            1535,
            17,
            209,
            43,
            t(if self.area == Area::Transfers {
                "transfers"
            } else {
                "ws_title"
            }),
            false,
            S(C::Workspace),
        );
        u.button(1755, 17, 99, 43, t("close"), false, S(C::Close));
        u.block(0, 74, 381, 854, "#111925ff", 9);
        u.block(380, 77, 1, 841, LINE, 0);
        u.block(400, 94, 435, 60, PANEL, 8);
        for (i, (k, key)) in [(Athlete, "players"), (Staff, "staff"), (Team, "teams")]
            .into_iter()
            .enumerate()
        {
            if self.area == Area::Transfers && k != self.kind {
                continue;
            }
            u.scout_tab(
                405 + i as i32 * 143,
                99,
                141,
                50,
                t(key),
                self.kind == k,
                S(C::Kind(k)),
            );
        }
        self.search_box(u);
        u.primary(1489, 99, 160, 50, t("search"), S(C::Go));
        u.link(1662, 99, 192, 50, t("clear_query"), S(C::Clear));
        u.panel(400, 172, 1456, 756);
        let sort = format!("{}  ·  {}", t("sort"), t(sort_key(b.sort)));
        if self.kind != Team {
            u.button(1548, 191, 281, 46, sort, false, S(C::SortNext))
        } else {
            u.mid(1548, 191, 281, 46, 20, SOFT, sort)
        }
        u.block(22, 94, 338, 60, INK, 8);
        let tabs = if self.kind == Athlete {
            3
        } else if self.kind == Staff {
            2
        } else {
            1
        };
        let width = 332 / tabs;
        for (i, (key, pane)) in [
            ("filters", Pane::Filters),
            ("scout_columns", Pane::Columns),
            ("sc_lists", Pane::Lists),
        ]
        .into_iter()
        .take(tabs as usize)
        .enumerate()
        {
            u.scout_tab(
                25 + i as i32 * width,
                101,
                width - 1,
                46,
                t(key),
                sc.pane == pane,
                S(C::Pane(pane)),
            );
        }
        u.block(27, 173, 328, 1, LINE, 0);
        match sc.pane {
            Pane::Filters => self.filters_panel(u),
            Pane::Columns => self.columns_panel(u),
            Pane::Lists => self.lists_panel(u, writable),
            Pane::Card(k, id) => {
                if let Some(r) = b.visible(k, id) {
                    self.card_panel(u, r, writable)
                }
            }
        }
        let title = if b.loaded {
            format!("{}   {}", t("sc_results"), l.format_integer(b.total as i64))
        } else {
            t("sc_results").to_owned()
        };
        u.heading(424, 185, 430, 54, 27, title);
        u.mid(888, 191, 632, 46, 19, GOLD, t("input_save_hint"));
        let mut active = vec![];
        let filters = &b.filters;
        if !b.query.is_empty() {
            active.push(b.query.clone())
        }
        if let Some(name) = &b.active_saved_list {
            active.push(format!("{} · {name}", t("sc_lists")))
        }
        if let Some(team) = filters.team {
            active.push(format!("{} {team}", t("team_id")))
        }
        if let Some(region) = filters.region {
            active.push(region_label(l, region))
        }
        if let Some(p) = &filters.position {
            active.push(l.field_label(&format!("field.position.{p}")).into_owned())
        }
        if filters.free_agents {
            active.push(t("free_agents").to_owned())
        }
        for (key, min, max) in [
            ("comparison_age", filters.age_min, filters.age_max),
            (
                "sort_potential",
                filters.potential_min,
                filters.potential_max,
            ),
        ] {
            if min.is_some() || max.is_some() {
                let num = |v: Option<i64>| v.map_or("…".to_owned(), |x| x.to_string());
                active.push(format!("{} {}–{}", t(key), num(min), num(max)));
            }
        }
        if !active.is_empty() {
            u.left(426, 891, 987, 32, 18, MINT, active.join("   /   "));
        } else {
            u.left(
                426,
                891,
                987,
                32,
                18,
                SOFT,
                t(if self.kind == Athlete {
                    "tag_search_hint"
                } else {
                    "sc_hint"
                }),
            );
        }
        self.table(u);
        if self.area == Area::Transfers {
            u.panel(24, 943, 1832, 78);
            u.left(
                55,
                953,
                1752,
                55,
                22,
                MINT,
                t(if self.kind == Staff {
                    "ws_pick_staff"
                } else {
                    "ws_pick_row"
                }),
            );
        } else {
            self.selection_bar(u)
        }
    }
    fn table(&self, u: &mut Ui) {
        let l = self.locale;
        let b = &self.browse;
        let cols = columns(self.kind, &self.hidden_columns);
        u.block(413, 261, 1430, 46, "#223249ff", 7);
        for &(i, x, w) in &cols {
            let (key, sort) = heading(i);
            let active = sort == Some(b.sort);
            let suffix = if !active {
                ""
            } else if i == 0 {
                "  ↑"
            } else {
                "  ↓"
            };
            u.label(
                x + 6,
                261,
                w - 12,
                46,
                20,
                if active { MINT } else { SOFT },
                i >= 3,
                format!("{}{suffix}", l.text(key)),
            );
            if let Some(sort) = sort {
                u.hit(x, 261, w, 46, S(C::Order(sort)));
                if active {
                    u.block(x + 6, 304, w - 12, 3, MINT, 1)
                }
            }
        }
        if b.loaded && !b.records.is_empty() {
            for (n, r) in b.records.iter().enumerate() {
                let y = 312 + n as i32 * 45;
                let checked = b.selection.contains(&r.id);
                let focus = self.scout.pane == Pane::Card(r.kind, r.id);
                let bg = if focus {
                    "#244250ff"
                } else if checked {
                    "#183a40ff"
                } else {
                    PANEL
                };
                if focus || checked {
                    u.block(413, y, 1430, 43, bg, 6);
                } else {
                    u.block(421, y + 43, 1408, 1, LINE, 0);
                }
                if self.area != Area::Transfers {
                    u.button(
                        424,
                        y + 4,
                        38,
                        35,
                        if checked { "✓" } else { "+" },
                        checked,
                        S(C::Check(r.kind, r.id)),
                    );
                }
                u.hit(470, y, 1332, 43, S(C::Pane(Pane::Card(r.kind, r.id))));
                for &(i, x, w) in &cols {
                    if i == 0 {
                        let id = format!("#{}", r.id);
                        let gap = (id.len() as i32 * 13 + 12).min(112);
                        u.left(
                            x + 6,
                            y,
                            gap - 6,
                            43,
                            18,
                            if checked { MINT } else { SOFT },
                            id,
                        );
                        let tag = self
                            .workspace
                            .as_ref()
                            .and_then(|a| a.tags.get(&r.id))
                            .filter(|_| r.kind == Athlete);
                        let name =
                            tag.map_or_else(|| r.name.clone(), |t| format!("{} · {t}", r.name));
                        u.left(
                            x + gap + 6,
                            y,
                            w - gap - 12,
                            43,
                            20,
                            if tag.is_some() { VIOLET } else { TEXT },
                            name,
                        );
                    } else {
                        let color = match i {
                            4 => MINT,
                            5 => VIOLET,
                            1 if r.free_agent => GOLD,
                            3 | 6 | 7 => TEXT,
                            _ => SOFT,
                        };
                        // Keep the printed value even where the meter cannot fit.
                        if i == 5 && w >= 123 && r.potential.is_some_and(|p| (0..=100).contains(&p))
                        {
                            let value = r.potential.unwrap_or_default() as i32;
                            let width = (w - 74).min(94);
                            let start = x + (w - width - 53) / 2;
                            u.mid(start, y, 45, 43, 21, VIOLET, cell(r, l, i));
                            u.block(start + 53, y + 19, width, 6, "#33445bff", 3);
                            if value > 0 {
                                u.block(
                                    start + 53,
                                    y + 19,
                                    ((width * value + 50) / 100).max(1),
                                    6,
                                    VIOLET,
                                    3,
                                );
                            }
                            continue;
                        }
                        u.label(
                            x + 6,
                            y,
                            w - 12,
                            43,
                            if matches!(i, 4 | 5) { 22 } else { 20 },
                            color,
                            i >= 3,
                            if i == 2 { roles(r, l) } else { cell(r, l, i) },
                        );
                    }
                }
                if self.area == Area::Transfers && r.kind == Staff && r.team_id.is_none() {
                    u.mid(1805, y, 34, 43, 24, SOFT, "—");
                } else {
                    u.mid(1805, y, 34, 43, 24, MINT, ">");
                    u.hit(1803, y, 40, 43, S(C::Open(r.kind, r.id)));
                }
            }
        } else {
            let busy = self.pending.is_some();
            u.mid(
                505,
                463,
                1240,
                65,
                32,
                TEXT,
                l.text(if busy {
                    "loading"
                } else if b.loaded {
                    "no_results"
                } else {
                    "sc_retry"
                }),
            );
            if !busy && b.loaded {
                u.mid(
                    505,
                    535,
                    1240,
                    56,
                    21,
                    SOFT,
                    l.text(if b.query.is_empty() {
                        "empty_filter_hint"
                    } else {
                        "empty_query_hint"
                    }),
                );
                u.button(
                    977,
                    622,
                    303,
                    54,
                    l.text(if b.query.is_empty() {
                        "reset_filters"
                    } else {
                        "clear_query"
                    }),
                    true,
                    S(if b.query.is_empty() {
                        C::Reset
                    } else {
                        C::Clear
                    }),
                );
            }
        }
        u.block(420, 855, 1415, 1, LINE, 0);
        // The host can still handle shortcuts when no native input owns the caret.

        u.left(
            426,
            857,
            986,
            32,
            18,
            SOFT,
            l.text(if self.area == Area::Transfers {
                "ws_pick_row"
            } else if self.kind == Athlete {
                "sc_row"
            } else {
                "sc_tools"
            }),
        );
        if b.loaded {
            // One passive group above the ordinary footer. Neither it nor the
            // short accent below Search can intercept input or change slots.
            let _ = write!(
                u.src,
                "#search_draft:empty {{width:100%;height:100%;ignore_event:true;visible:{};",
                self.changed_search()
            );
            u.block(1491, 153, 156, 4, GOLD, 2);
            u.block(419, 857, 1000, 33, "#30291eff", 8);
            u.block(424, 861, 5, 24, GOLD, 2);
            let first = u.labels.len();
            u.left(448, 857, 940, 33, 20, GOLD, l.text("sc_unapplied"));
            for (label, _) in &mut u.labels[first..] {
                *label = format!("search_draft.{label}");
            }
            // A foreground transition can consume the click before the game
            // sends a button event. Explain the next action without adding a hit.
            u.src.push_str(
                "#refocus:empty {width:100%;height:100%;ignore_event:true;visible:false;",
            );
            u.block(849, 96, 624, 56, GOLD, 9);
            u.block(853, 100, 616, 48, "#141821ff", 6);
            u.block(419, 857, 1000, 33, "#30291eff", 8);
            u.block(424, 861, 5, 24, GOLD, 2);
            let first = u.labels.len();
            u.left(448, 857, 940, 33, 20, GOLD, l.text("sc_refocus"));
            for (label, _) in &mut u.labels[first..] {
                *label = format!("search_draft.refocus.{label}");
            }
            u.src.push_str("}}");
            if b.page > 0 {
                u.button(1443, 865, 60, 46, "<", false, S(C::Page(false)))
            } else {
                u.passive(1443, 865, 60, 46, "<")
            }
            u.mid(
                1510,
                865,
                258,
                46,
                20,
                TEXT,
                format!("{}   {} / {}", l.text("page"), b.page + 1, b.pages),
            );
            if b.page + 1 < b.pages {
                u.button(1775, 865, 60, 46, ">", false, S(C::Page(true)))
            } else {
                u.passive(1775, 865, 60, 46, ">")
            }
        }
    }
    fn selection_bar(&self, u: &mut Ui) {
        let l = self.locale;
        let b = &self.browse;
        let total = b.selection.len();
        u.panel(24, 943, 1832, 78);
        if b.loaded && !b.records.is_empty() {
            u.button(42, 959, 226, 46, l.text("select_page"), false, S(C::All))
        } else {
            u.passive(42, 959, 226, 46, l.text("select_page"))
        }
        if total > 0 && b.loaded {
            u.button(
                280,
                959,
                227,
                46,
                l.text("clear_selection"),
                false,
                S(C::None),
            )
        } else {
            u.passive(280, 959, 227, 46, l.text("clear_selection"))
        }
        if total > 0 && b.loaded {
            let review = format!("{}  ·  {total}", l.text("ck_review"));
            u.button(520, 959, 261, 46, &review, true, S(C::ReviewChecks));
        } else {
            u.mid(
                529,
                960,
                252,
                44,
                21,
                MINT,
                format!("{}   {total}", l.text("selected")),
            );
        }
        if b.loaded {
            let (here, other, hidden) = b.counts();
            for (x, w, key, n, color) in [
                (792, 196, "sc_here", here, SOFT),
                (992, 215, "sc_other", other, SOFT),
                (
                    1215,
                    314,
                    "hidden_selected",
                    hidden,
                    if hidden > 0 { GOLD } else { SOFT },
                ),
            ] {
                u.block(x, 967, 2, 29, LINE, 0);
                u.mid(
                    x + 9,
                    960,
                    w - 12,
                    44,
                    18,
                    color,
                    format!("{}   {n}", l.text(key)),
                );
            }
        }
        if self.kind == Athlete {
            let label = format!("{}  ·  {total}", l.text("bx_open"));
            if b.loaded && total > 0 {
                u.primary(1548, 957, 286, 50, &label, S(C::Bulk))
            } else {
                u.passive(1548, 957, 286, 50, &label)
            }
        }
    }
    fn filter_fields(&self, u: &mut Ui) {
        let l = self.locale;
        let t = |k| l.text(k);
        let s = &self.scout;
        u.left(46, 203, 314, 46, 24, TEXT, t("advanced_filters"));
        for (i, key) in [
            "team_id",
            "region_id",
            "age_min",
            "age_max",
            "sc_min",
            "sc_max",
        ]
        .into_iter()
        .enumerate()
        {
            if (self.kind == Team && i != 1) || (self.kind == Staff && i > 3) {
                continue;
            }
            let x = if i % 2 == 0 || self.kind == Team {
                47
            } else {
                214
            };
            let y = 276 + 110 * (i as i32 / 2);
            let w = if self.kind == Team { 313 } else { 146 };
            u.left(x, y, w, 32, 17, SOFT, t(key));
            u.scout_field(i + 1, x, y + 37, w, 43, &s.values[i + 1]);
        }
    }

    fn filters_panel(&self, u: &mut Ui) {
        self.filter_fields(u);
        let l = self.locale;
        let t = |k| l.text(k);
        let f = &self.scout.draft;
        if self.kind == Athlete {
            let position = f.position.as_ref().map_or_else(
                || t("all_positions").to_owned(),
                |p| l.field_label(&format!("field.position.{p}")).into_owned(),
            );
            u.button(
                45,
                648,
                317,
                47,
                format!("{}  ·  {position}", t("position")),
                f.position.is_some(),
                S(C::Position),
            );
            u.button(
                45,
                706,
                317,
                47,
                format!(
                    "{}  ·  {}",
                    t("free_agents"),
                    t(if f.free_agents { "enabled" } else { "disabled" })
                ),
                f.free_agents,
                S(C::Free),
            );
        }
        u.button(45, 790, 317, 51, t("apply_filters"), true, S(C::Go));
        u.link(45, 854, 317, 47, t("reset_filters"), S(C::Reset));
    }
    fn columns_panel(&self, u: &mut Ui) {
        let l = self.locale;
        u.left(46, 203, 314, 46, 24, TEXT, l.text("scout_columns"));
        let mut y = 290;
        for (i, (key, ..)) in COMPARISON_COLUMNS.iter().enumerate() {
            if self.kind == Staff && !matches!(i, 0 | 2 | 5 | 6) {
                continue;
            }
            let on = !self.hidden_columns.contains(*key);
            u.button(
                45,
                y,
                317,
                49,
                format!("{}   {}", if on { "✓" } else { "+" }, l.text(key)),
                on,
                S(C::Column(i)),
            );
            y += 63;
        }
        u.button(
            45,
            851,
            317,
            50,
            l.text("reset_columns"),
            false,
            S(C::Defaults),
        )
    }
    fn lists_panel(&self, u: &mut Ui, writable: bool) {
        let t = |k| self.locale.text(k);
        let lists = self.workspace.as_ref().map(|w| &w.lists);
        let selected = self
            .selected_list
            .as_ref()
            .and_then(|k| Some((k, lists?.get(k)?)));
        let len = lists.map_or(0, |ls| ls.len());
        u.left(
            46,
            282,
            314,
            46,
            24,
            TEXT,
            format!("{}   {len}", t("saved_lists")),
        );
        if len > 0 {
            let name = selected.map_or_else(
                || t("choose_list").to_owned(),
                |(k, v)| format!("{k}  ·  {}", v.len()),
            );
            u.button(45, 350, 317, 50, name, false, S(C::Cycle));
            if selected.is_some() {
                u.button(45, 413, 317, 49, t("load_list"), true, S(C::Use));
                if writable {
                    u.button(45, 475, 317, 49, t("delete_list"), false, S(C::Delete))
                }
            }
        }
        if let Some(name) = &self.browse.active_saved_list {
            u.left(46, 548, 314, 43, 19, MINT, name);
            u.button(
                45,
                597,
                317,
                47,
                t("clear_list_filter"),
                false,
                S(C::Unlink),
            );
        }
        u.block(44, 673, 317, 1, LINE, 0);
        if writable {
            u.left(46, 710, 314, 43, 18, SOFT, t("list_name"));
            u.scout_field(LIST, 47, 760, 313, 48, &self.scout.values[LIST]);
            u.primary(45, 848, 317, 53, t("save_list"), S(C::Save));
        } else {
            u.left(45, 729, 317, 51, 16, GOLD, t("list_unavailable"))
        }
    }
    fn card_panel(&self, u: &mut Ui, r: &RecordSummary, writable: bool) {
        let l = self.locale;
        let t = |k| l.text(k);
        u.left(
            46,
            284,
            311,
            45,
            21,
            MINT,
            format!(
                "#{}   /   {}",
                r.id,
                t(match r.kind {
                    Athlete => "players",
                    Staff => "staff",
                    Team => "teams",
                })
            ),
        );
        u.left(46, 335, 311, 49, 29, TEXT, &r.name);
        if r.kind != Team {
            let mut club = cell(r, l, 1);
            if let Some(k) = r.team_id {
                club = format!("#{k}   {club}")
            }
            u.left(46, 392, 314, 40, 20, SOFT, club);
        }
        u.left(46, 443, 314, 40, 19, SOFT, cell(r, l, 8));
        if r.kind == Athlete {
            u.left(46, 495, 314, 40, 20, TEXT, cell(r, l, 2));

            if self.area != Area::Transfers {
                u.left(46, 592, 314, 38, 19, VIOLET, t("player_tag"));
                if writable {
                    u.scout_field(TAG, 47, 635, 313, 47, &self.scout.values[TAG]);
                    u.button(
                        45,
                        704,
                        153,
                        49,
                        t("save_tag"),
                        true,
                        S(C::Tag(r.id, false)),
                    );
                    u.button(
                        208,
                        704,
                        154,
                        49,
                        t("clear_tag"),
                        false,
                        S(C::Tag(r.id, true)),
                    );
                } else {
                    u.left(46, 638, 314, 49, 18, SOFT, &self.scout.values[TAG]);
                }
            }
        }
        if self.area == Area::Transfers {
            if r.kind == Staff && r.team_id.is_none() {
                u.passive(45, 844, 317, 57, t("ws_staff_signed"));
                return;
            }
            u.primary(
                45,
                844,
                317,
                57,
                t(if r.kind == Team {
                    "destination_team"
                } else if r.kind == Staff {
                    "staff"
                } else {
                    "source_player"
                }),
                S(C::Open(r.kind, r.id)),
            );
            return;
        }
        u.button(
            45,
            if r.kind == Athlete { 549 } else { 700 },
            317,
            if r.kind == Athlete { 41 } else { 56 },
            t("ws_batch"),
            false,
            S(C::Batch(r.kind, r.id)),
        );
        if r.kind == Athlete {
            u.button(45, 768, 317, 55, t("pl_manage"), false, S(C::Manage(r.id)))
        }
        if r.kind != Athlete {
            if r.kind == Staff {
                u.button(45, 774, 317, 56, t("sf_open"), false, S(C::Coach(r.id)))
            } else {
                u.button(45, 774, 317, 56, t("cb_open"), false, S(C::Finance(r.id)))
            }
        }
        u.primary(
            45,
            844,
            317,
            57,
            t(if r.kind == Athlete {
                "nav_player"
            } else {
                "of_open"
            }),
            S(C::Open(r.kind, r.id)),
        );
    }
}

impl Ui {
    fn scout_tab(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        title: &str,
        active: bool,
        action: Input,
    ) {
        if active {
            self.block(x, y, w, h, "#193b3dff", 7);
        }
        self.mid(
            x + 3,
            y,
            w - 6,
            h,
            19,
            if active { MINT } else { SOFT },
            title,
        );
        self.hit(x, y, w, h, action);
    }
}
