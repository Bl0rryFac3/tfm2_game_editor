//! Session-only check marks. Keep the list of candidates fixed while the
//! user changes their mind. Only the result page has authoritative names.
use super::*;
use Command as C;
use Input::Scout as S;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Origin {
    generation: Option<u64>,
    area: Area,
    kind: RecordKind,
    query: String,
    filters: BrowseFilters,
    sort: BrowseSort,
    page: usize,
    total: usize,
    hidden: usize,
    rows: Vec<(usize, String)>,
    checked: BTreeSet<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CheckReview {
    from: Origin,
    // Checked records on the current results page first, in their original
    // order. Remaining IDs are sorted, without inferring which ones match.
    order: Vec<usize>,
    here: usize,
    page: usize,
    keep: BTreeSet<usize>,
}

impl CheckReview {
    fn new(from: Origin, clear: bool) -> Self {
        let mut order = from
            .rows
            .iter()
            .map(|r| r.0)
            .filter(|id| from.checked.contains(id))
            .collect::<Vec<_>>();
        let here = order.len();
        order.extend(
            from.checked
                .iter()
                .filter(|id| !from.rows.iter().any(|r| r.0 == **id))
                .copied(),
        );
        let keep = if clear {
            BTreeSet::new()
        } else {
            from.checked.clone()
        };
        Self {
            from,
            order,
            here,
            page: 0,
            keep,
        }
    }

    fn pages(&self) -> usize {
        self.order.len().div_ceil(ROWS)
    }
    fn visible(&self) -> &[usize] {
        let start = self.page * ROWS;
        &self.order[start..self.order.len().min(start + ROWS)]
    }

    // The response supplies an aggregate outside-results count. Removing
    // some (but not all) unseen IDs from a mixed set requires a new read.
    fn hidden_after(&self) -> Option<usize> {
        let off_page = self.order.len() - self.here;
        let remaining = self.order[self.here..]
            .iter()
            .filter(|id| self.keep.contains(id))
            .count();
        if self.from.hidden == 0 || remaining == 0 {
            Some(0)
        } else if remaining == off_page {
            Some(self.from.hidden)
        } else if self.from.hidden == off_page {
            Some(remaining)
        } else {
            None
        }
    }
}

impl State {
    fn check_origin(&self) -> Option<Origin> {
        let b = &self.browse;
        if !self.open
            || !self.scouting()
            || self.nav.suspended
            || self.pending.is_some()
            || self.area == Area::Transfers
            || !b.loaded
            || b.selection.is_empty()
            || self.scout.kind != Some(self.kind)
            || !matches!(
                (self.area, self.kind),
                (Area::Search, _)
                    | (Area::Players, Athlete)
                    | (Area::Staff, Staff)
                    | (Area::Teams, Team)
            )
        {
            return None;
        }
        let mut seen = BTreeSet::new();
        if !b
            .records
            .iter()
            .all(|r| r.kind == self.kind && seen.insert(r.id))
            || b.hidden_selected > b.selection.difference(&seen).count()
        {
            return None;
        }
        Some(Origin {
            generation: self.workspace_generation,
            area: self.area,
            kind: self.kind,
            query: b.query.clone(),
            filters: b.filters.clone(),
            sort: b.sort,
            page: b.page,
            total: b.total,
            hidden: b.hidden_selected,
            rows: b.records.iter().map(|r| (r.id, r.name.clone())).collect(),
            checked: b.selection.clone(),
        })
    }

    pub(super) fn start_check_review(&mut self, clear: bool) {
        if self.scout.consent.is_some() {
            return;
        }
        if let Some(origin) = self.check_origin() {
            self.scout.consent = Some(Consent::Checks(Box::new(CheckReview::new(origin, clear))));
        }
    }

    /// The caller has taken the modal. Return true only to refresh counts
    /// with the original submitted search, never the unsubmitted field text.
    pub(super) fn review_checks(&mut self, mut r: Box<CheckReview>, cmd: Command) -> bool {
        if cmd == C::Cancel {
            return false;
        }
        if self.check_origin().as_ref() != Some(&r.from) || !r.keep.is_subset(&r.from.checked) {
            self.status("stale_preview");
            return false;
        }
        match cmd {
            C::ToggleKeep(kind, id) if kind == r.from.kind && r.visible().contains(&id) => {
                if !r.keep.remove(&id) {
                    r.keep.insert(id);
                }
            }
            C::ReviewPage(true) if r.page + 1 < r.pages() => r.page += 1,
            C::ReviewPage(false) if r.page > 0 => r.page -= 1,
            C::KeepPage if r.here > 0 => r.keep = r.order[..r.here].iter().copied().collect(),
            C::ResetChecks => r.keep.clone_from(&r.from.checked),
            C::DropChecks => r.keep.clear(),
            C::UpdateChecks if r.keep != r.from.checked => {
                let hidden = r.hidden_after();
                self.browse.selection = r.keep;
                if let Some(n) = hidden {
                    self.browse.hidden_selected = n;
                } else {
                    self.browse.loaded = false;
                    self.browse.hidden_selected = 0;
                }
                return hidden.is_none();
            }
            _ => {}
        }
        self.scout.consent = Some(Consent::Checks(r));
        false
    }
}

impl State {
    pub(super) fn check_panel(&self, u: &mut Ui, r: &CheckReview) {
        let t = |key| self.locale.text(key);
        let source = if r.from.area == Area::Search {
            "search"
        } else {
            "sc_title"
        };
        let kind = match r.from.kind {
            Athlete => "players",
            Staff => "staff",
            Team => "teams",
        };
        u.left(260, 13, 710, 52, 28, TEXT, t("ck_title"));
        u.mid(
            1210,
            16,
            607,
            46,
            21,
            MINT,
            format!("{}   /   {}", t(source), t(kind)),
        );

        u.panel(24, 84, 1832, 138);
        let total = r.order.len();
        for (i, (key, n, color)) in [
            ("selected", total, MINT),
            ("sc_here", r.here, TEXT),
            ("sc_other", total - r.here - r.from.hidden, SOFT),
            (
                "hidden_selected",
                r.from.hidden,
                if r.from.hidden > 0 { GOLD } else { SOFT },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 48 + 450 * i as i32;
            if i > 0 {
                u.block(x - 17, 109, 2, 85, LINE, 0);
            }
            u.left(x, 97, 415, 42, 20, SOFT, t(key));
            u.left(x, 138, 415, 66, 34, color, n.to_string());
        }
        u.left(42, 235, 1050, 53, 20, SOFT, t("ck_by_id"));
        u.mid(
            1122,
            235,
            302,
            53,
            19,
            VIOLET,
            format!("{}  {}", t("ck_page"), r.from.page + 1),
        );
        let page = format!("{}   {} / {}", t("page"), r.page + 1, r.pages());
        u.mid(1516, 235, 242, 53, 21, TEXT, page);
        for (x, next, label, enabled) in [
            (1442, false, "<", r.page > 0),
            (1774, true, ">", r.page + 1 < r.pages()),
        ] {
            if enabled {
                u.button(x, 237, 66, 50, label, false, S(C::ReviewPage(next)))
            } else {
                u.passive(x, 237, 66, 50, label)
            }
        }
        for (i, &id) in r.visible().iter().enumerate() {
            let x = 24 + 924 * (i as i32 / 6);
            let y = 305 + 72 * (i as i32 % 6);
            let keep = r.keep.contains(&id);
            let (bg, accent, action) = if keep {
                ("#172937ff", MINT, "ck_remove")
            } else {
                ("#32291fff", GOLD, "ck_restore")
            };
            u.block(x, y, 908, 64, bg, 9);
            u.left(x + 21, y + 5, 170, 54, 22, accent, format!("#{id}"));
            if let Some((_, name)) = r.from.rows.iter().find(|row| row.0 == id) {
                u.left(x + 194, y + 5, 474, 54, 23, TEXT, name);
            } else {
                u.left(x + 194, y + 5, 474, 54, 20, SOFT, t("ck_away"));
            }
            u.button(
                x + 680,
                y + 8,
                212,
                48,
                t(action),
                false,
                S(C::ToggleKeep(r.from.kind, id)),
            );
        }
        u.panel(24, 751, 1832, 256);
        let changed = r.keep != r.from.checked;
        let page_only = r.here > 0
            && r.here < total
            && (r.keep.len() != r.here || r.order[..r.here].iter().any(|id| !r.keep.contains(id)));
        for (x, w, label, command, enabled) in [
            (49, 640, "ck_only", C::KeepPage, page_only),
            (707, 460, "ck_reset", C::ResetChecks, changed),
            (1185, 398, "ck_clear", C::DropChecks, !r.keep.is_empty()),
        ] {
            let title = if command == C::KeepPage {
                format!("{}   {}", t(label), r.from.page + 1)
            } else {
                t(label).to_owned()
            };
            if enabled {
                u.button(x, 776, w, 54, &title, false, S(command))
            } else {
                u.passive(x, 776, w, 54, &title)
            }
        }
        u.left(50, 846, 1230, 48, 21, SOFT, t("ck_note"));
        u.block(50, 902, 1778, 1, LINE, 0);
        u.left(
            52,
            921,
            434,
            62,
            26,
            MINT,
            format!("{}   {}", t("ck_keep"), r.keep.len()),
        );
        u.left(
            502,
            921,
            480,
            62,
            26,
            if changed { GOLD } else { SOFT },
            format!("{}   {}", t("ck_remove"), total - r.keep.len()),
        );
        u.button(1026, 923, 315, 56, t("cancel"), false, S(C::Cancel));
        if changed {
            let label = if r.keep.is_empty() {
                "ck_confirm"
            } else {
                "ck_update"
            };
            let title = format!(
                "{}   ·   {}",
                t(label),
                if r.keep.is_empty() {
                    total
                } else {
                    r.keep.len()
                }
            );
            u.primary(1360, 923, 469, 56, &title, S(C::UpdateChecks));
        } else {
            u.passive(1360, 923, 469, 56, t("ck_update"))
        }
    }
}
