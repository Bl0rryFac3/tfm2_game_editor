//! Read-only session comparisons by exact champion key. No progression writes.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Mark {
    pub(super) id: usize,
    team: Option<usize>,
    name: String,
    pub(super) day: Option<Date>,
    pub(super) rows: BTreeMap<String, Mastery>,
}

fn identity(d: &Snapshot) -> Option<&str> {
    let mut names = d.members.iter().filter(|m| m.id == d.id);
    let name = names.next()?.name.as_str();
    (names.next().is_none() && !name.trim().is_empty()).then_some(name)
}

impl Mark {
    pub(super) fn capture(d: &Snapshot, day: Option<Date>) -> Option<Self> {
        let name = identity(d)?.to_owned();
        let mut rows = BTreeMap::new();
        for row in &d.champs {
            if row.key.is_empty()
                || row.value > 1_000
                || row.floor.is_some_and(|n| n > 1_000)
                || rows.insert(row.key.clone(), row.clone()).is_some()
            {
                return None;
            }
        }
        (!rows.is_empty()).then_some(Self {
            id: d.id,
            team: d.team_id,
            name,
            day,
            rows,
        })
    }
    pub(super) fn matches(&self, d: &Snapshot, day: Option<Date>) -> bool {
        self.id == d.id
            && self.team == d.team_id
            && identity(d) == Some(self.name.as_str())
            && self
                .day
                .is_none_or(|start| day.is_some_and(|now| now >= start))
    }
}

// A reset, missing season statistics or a smaller total does not mean negative appearances.
fn sets(now: &Mastery, was: &Mastery) -> Option<u32> {
    now.sets?.checked_sub(was.sets?)
}
fn changed(now: &Mastery, was: &Mastery) -> bool {
    now.value != was.value || now.floor != was.floor || sets(now, was).is_some_and(|n| n > 0)
}
fn floor(v: Option<u16>) -> String {
    v.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
}

impl View {
    fn current_mark(&self, d: &Snapshot, day: Option<Date>) -> Option<&Mark> {
        self.mark.as_ref().filter(|m| m.matches(d, day))
    }
    pub(super) fn mastery_pages_at(&self, d: &Snapshot, day: Option<Date>) -> usize {
        let n = if let Some(m) = self.current_mark(d, day).filter(|_| self.changed_only) {
            d.champs
                .iter()
                .filter(|c| m.rows.get(&c.key).is_some_and(|p| changed(c, p)))
                .count()
        } else {
            d.champs.len()
        };
        n.div_ceil(10).max(1)
    }
    pub(super) fn mastery(&self, u: &mut Ui, l: Locale, d: &Snapshot) {
        u.panel(260, 328, 1596, 691);
        self.tracker_switch(u, l);
        let mark = self.current_mark(d, self.date);
        let since = match (mark, self.mark.as_ref()) {
            (Some(p), _) => format!("{} / {}", date(p.day), date(self.date)),
            (_, Some(p)) => format!("{}  #{}  ·  {}", l.text("tr_since"), p.id, date(p.day)),
            _ => l.text("rv_unsaved").to_owned(),
        };
        u.left(818, 344, 261, 44, 18, SOFT, since);
        let rows: Vec<_> = d
            .champs
            .iter()
            .map(|now| (now, mark.and_then(|p| p.rows.get(&now.key))))
            .collect();
        let total = rows
            .iter()
            .filter(|(c, p)| p.is_some_and(|p| changed(c, p)))
            .count();
        let filtered = mark.is_some() && self.changed_only;
        if !d.champs.is_empty() && identity(d).is_some() {
            let title = if self.mark.is_some() {
                "mp_replace"
            } else {
                "mp_pin"
            };
            u.button(1085, 345, 166, 42, l.text(title), true, Input::Pin);
        }
        if mark.is_some() {
            u.button(
                1261,
                345,
                104,
                42,
                l.text("tr_clear"),
                false,
                Input::ClearMastery,
            );
            let title = if filtered {
                l.text("mp_all").to_owned()
            } else {
                format!("{}  {total}", l.text("mp_changes"))
            };
            u.button(1375, 345, 192, 42, title, filtered, Input::FilterMastery);
        }
        let pages = self.mastery_pages_at(d, self.date);
        let page = self.page.min(pages - 1);
        if pages > 1 {
            u.button(1577, 345, 58, 42, "<", false, Input::TrackerPage(false));
            u.mid(
                1636,
                345,
                118,
                42,
                19,
                SOFT,
                format!("{} / {pages}", page + 1),
            );
            u.button(1759, 345, 60, 42, ">", false, Input::TrackerPage(true));
        }
        u.left(295, 403, 380, 34, 18, SOFT, l.text("rv_champ"));
        for (x, w, t) in [
            (683, 194, "rv_now"),
            (881, 175, "rv_raw"),
            (1060, 204, "mp_floor"),
            (1268, 180, "rv_start"),
            (1452, 175, "mp_delta"),
            (1631, 187, "mp_sets"),
        ] {
            u.mid(x, 403, w, 34, 18, SOFT, l.text(t));
        }
        if d.champs.is_empty() || (filtered && total == 0) {
            u.mid(
                295,
                605,
                1500,
                45,
                24,
                SOFT,
                l.text(if filtered { "mp_empty" } else { "no_results" }),
            );
        }
        for (i, (m, old)) in rows
            .into_iter()
            .filter(|(c, p)| !filtered || p.is_some_and(|p| changed(c, p)))
            .skip(page * 10)
            .take(10)
            .enumerate()
        {
            let y = 441 + i as i32 * 52;
            u.block(288, y, 1530, 1, LINE, 0);
            u.art(300, y + 2, 48, &m.key, false);
            u.left(360, y, 319, 51, 21, TEXT, metric(&m.key));
            u.mid(683, y, 194, 51, 22, MINT, score(m.value));
            u.mid(881, y, 175, 51, 21, TEXT, m.value.to_string());
            let (fc, fl) = match old {
                Some(p) if p.floor != m.floor => {
                    (GOLD, format!("{} → {}", floor(p.floor), floor(m.floor)))
                }
                _ => (SOFT, floor(m.floor)),
            };
            u.mid(1060, y, 204, 51, 19, fc, fl);
            u.mid(1268, y, 180, 51, 21, SOFT, floor(old.map(|p| p.value)));
            let delta = old.map(|p| i32::from(m.value) - i32::from(p.value));
            let color = match delta {
                Some(n) if n > 0 => MINT,
                Some(n) if n < 0 => GOLD,
                _ => SOFT,
            };
            u.mid(
                1452,
                y,
                175,
                51,
                21,
                color,
                delta
                    .map(|v| format!("{v:+}"))
                    .unwrap_or_else(|| "—".into()),
            );
            let n = old.and_then(|p| sets(m, p));
            u.mid(
                1631,
                y,
                187,
                51,
                21,
                if n.is_some_and(|n| n > 0) {
                    VIOLET
                } else {
                    SOFT
                },
                n.map(|n| format!("{n:+}")).unwrap_or_else(|| "—".into()),
            );
        }
        u.left(296, 965, 1515, 45, 18, SOFT, l.text("mp_hint"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const START: Option<Date> = Some((2026, 2, 4));
    fn sample(n: usize) -> Box<Snapshot> {
        let mut d = Snapshot {
            id: 10,
            team_id: Some(0),
            ..Snapshot::default()
        };
        d.members.push(Member {
            id: 10,
            name: "Test".into(),
            skills: [Some(16); 12],
            roles: [Some(80); 5],
        });
        d.champs = (0..n)
            .map(|i| Mastery {
                key: format!("champ_{i}"),
                value: 290,
                floor: Some(140),
                sets: Some(2),
            })
            .collect();
        Box::new(d)
    }
    fn view(n: usize) -> View {
        let mut v = View::default();
        v.load(sample(n), START);
        v.handle(Input::Tab(4));
        assert_eq!(v.handle(Input::Pin), None);
        v
    }
    fn ui(v: &View, l: Locale, scale: f32) -> Ui {
        let mut u = Ui::new(scale);
        let d = v.data.as_ref().unwrap();
        v.frame(&mut u, l, d, 0);
        v.mastery(&mut u, l, d);
        u
    }
    #[test]
    fn identity_requires_matching_club_name_id_and_monotone_date() {
        let mut d = sample(10);
        let m = Mark::capture(&d, START).unwrap();
        assert!(m.matches(&d, START));
        assert!(!m.matches(&d, None));
        assert!(!m.matches(&d, Some((2026, 2, 3))));
        d.team_id = None;
        assert!(!m.matches(&d, START));
        d.team_id = Some(0);
        d.id = 11;
        assert!(!m.matches(&d, START));
        d.id = 10;
        d.members[0].name = "Other".into();
        assert!(!m.matches(&d, START));
    }
    #[test]
    fn missing_or_duplicate_identity_and_keys_do_not_replace_a_mark() {
        let mut v = view(1);
        for mut d in [sample(0), sample(1), sample(2), sample(3)] {
            match d.champs.len() {
                1 => d.members.push(d.members[0].clone()),
                2 => d.champs[1].key = "champ_0".into(),
                3 => d.members[0].name.clear(),
                _ => (),
            }
            assert!(Mark::capture(&d, START).is_none());
            v.load(d, Some((2026, 2, 5)));
            v.handle(Input::Pin);
            assert_eq!(v.mark.as_ref().unwrap().day, START);
        }
    }
    #[test]
    fn a_changed_club_cannot_clear_or_filter_another_mark() {
        let mut v = view(2);
        v.handle(Input::FilterMastery);
        let mut d = sample(2);
        d.team_id = Some(1);
        v.load(d, START);
        assert!(!v.changed_only);
        v.handle(Input::FilterMastery);
        v.handle(Input::ClearMastery);
        assert!(v.mark.is_some() && !v.changed_only);
        let u = ui(&v, Locale::English, 1.);
        assert!(u.buttons.iter().all(|b| b.1 != Input::ClearMastery));
        v.handle(Input::Pin);
        assert_eq!(v.mark.unwrap().team, Some(1));
    }
    #[test]
    fn compare_by_key_at_new_rank_and_keep_raw_values_below_floor() {
        let mut v = view(12);
        let mut d = sample(12);
        d.champs.swap(0, 11);
        d.champs[0].value = 50;
        d.champs[0].floor = Some(80);
        d.champs[0].sets = Some(4);
        v.load(d, Some((2026, 2, 10)));
        v.handle(Input::FilterMastery);
        let u = ui(&v, Locale::English, 1.);
        for s in ["Champ 11", "-240", "+2", "140 → 80"] {
            assert!(u.labels.iter().any(|r| r.1 == s), "{s}");
        }
        assert!(!u.labels.iter().any(|r| r.1 == "Champ 0"));
    }
    #[test]
    fn changed_pages_wrap_clamp_and_recover_after_refresh() {
        let mut v = view(23);
        let mut d = sample(23);
        for c in d.champs.iter_mut().take(11) {
            c.value += 1;
        }
        v.load(d, START);
        v.handle(Input::FilterMastery);
        v.handle(Input::TrackerPage(false));
        assert_eq!(v.page, 1);
        v.handle(Input::Toggle);
        assert_eq!(v.page, 0);
        v.handle(Input::TrackerPage(true));
        assert_eq!(v.page, 1);
        v.load(sample(23), START);
        assert_eq!(v.page, 0);
        let u = ui(&v, Locale::English, 1.);
        assert!(u.labels.iter().any(|r| r.1 == "No comparable changes"));
        v.handle(Input::FilterMastery);
        v.handle(Input::TrackerPage(false));
        assert_eq!(v.page, 2);
    }
    #[test]
    fn floor_only_and_set_only_changes_count_even_at_cap() {
        let mut d = sample(2);
        d.champs[0].value = 1000;
        let p = d.champs[0].clone();
        d.champs[0].sets = Some(3);
        assert!(changed(&d.champs[0], &p));
        d.champs[0].sets = p.sets;
        d.champs[0].floor = None;
        assert!(changed(&d.champs[0], &p));
        assert_eq!(floor(None), "—");
    }
    #[test]
    fn missing_or_reset_appearance_counts_are_never_negative() {
        let row = sample(1).champs.remove(0);
        let mut newer = row.clone();
        for s in [None, Some(0), Some(1)] {
            newer.sets = s;
            assert_eq!(sets(&newer, &row), None);
            assert!(!changed(&newer, &row));
        }
        newer.sets = Some(u32::MAX);
        assert_eq!(sets(&newer, &row), Some(u32::MAX - 2));
    }
    #[test]
    fn training_and_nontracker_actions_cannot_clear_or_filter() {
        let mut v = view(2);
        for input in [Input::Progress(Track::Training), Input::Tab(0)] {
            v.handle(input);
            v.handle(Input::ClearMastery);
            v.handle(Input::FilterMastery);
            assert!(v.mark.is_some() && !v.changed_only);
        }
        v.handle(Input::Tab(4));
        v.handle(Input::ClearMastery);
        assert!(v.mark.is_none());
    }
    #[test]
    fn mark_survives_hide_but_not_new_session() {
        let mut v = view(1);
        v.handle(Input::FilterMastery);
        v.reset_workspace();
        assert!(!v.changed_only && v.mark.is_some());
        assert!(View::default().mark.is_none());
    }
    #[test]
    fn localized_tracker_stays_read_only_in_both_views() {
        let mut v = view(256);
        let mut d = sample(256);
        for m in &mut d.champs {
            m.value = 1000;
            m.sets = Some(6);
        }
        v.load(d, START);
        for _ in 0..2 {
            for l in Locale::ALL {
                for s in [0.53, 0.66, 0.73, 1.] {
                    let u = ui(&v, l, s);
                    assert!(u.buttons.len() < SLOTS && u.fields.is_empty());
                    assert!(!u.labels.iter().any(|r| r.1.starts_with("mp_")));
                    assert!(!u.buttons.iter().any(|b| matches!(
                        b.1,
                        Input::Apply | Input::Undo | Input::Confirm | Input::Preview
                    )));
                }
            }
            v.handle(Input::FilterMastery);
        }
    }
}
