//! The four reference snapshots belong to the game. Never derive age effects or retirement
//! from the contract, a rating difference or a missing status.
use super::*;

fn reading(now: Option<u8>, saved: Option<u8>, raw: bool) -> (String, &'static str) {
    if raw {
        return (optional(saved), if saved.is_some() { TEXT } else { SOFT });
    }
    match now.zip(saved).map(|(a, b)| i16::from(a) - i16::from(b)) {
        None => ("—".into(), SOFT),
        Some(0) => ("0".into(), SOFT),
        Some(n) => (format!("{n:+}"), if n > 0 { MINT } else { GOLD }),
    }
}

fn retirement(d: &Snapshot, l: Locale) -> (String, &'static str, &'static str) {
    match (d.retiring, d.active) {
        (Some(year @ 1000..=9999), false) => {
            let ends_later = crate::economy::contract_date_only(&d.end)
                .and_then(|day| day.get(..4)?.parse::<u16>().ok())
                .is_some_and(|end| end > year);
            (
                l.text("retiring_year").replace("{year}", &year.to_string()),
                GOLD,
                if ends_later {
                    "ca_later"
                } else {
                    "ca_separate"
                },
            )
        }
        (None, true) => (l.text("ca_active").into(), TEXT, "ca_separate"),
        _ => (l.text("ca_missing").into(), SOFT, "ca_separate"),
    }
}

impl View {
    pub(super) fn career_view(&self, u: &mut Ui, l: Locale, d: &Snapshot, m: &Member) {
        u.panel(260, 328, 1596, 76);
        self.tracker_switch(u, l);
        u.left(833, 344, 339, 44, 21, SOFT, date(self.date));
        u.button(
            1296,
            345,
            242,
            42,
            l.text("ca_deltas"),
            !self.career_values,
            Input::CareerValues(false),
        );
        u.button(
            1548,
            345,
            282,
            42,
            l.text("ca_values"),
            self.career_values,
            Input::CareerValues(true),
        );

        u.panel(260, 420, 1046, 599);
        u.heading(288, 431, 288, 52, 24, l.text("stats"));
        u.mid(575, 431, 120, 52, 20, MINT, l.text("ca_current"));
        for (i, k) in ["ca_week", "ca_month", "ca_year", "ca_start"]
            .iter()
            .enumerate()
        {
            u.mid(703 + 145 * i as i32, 431, 142, 52, 20, SOFT, l.text(k));
        }
        for (i, now) in m.skills.iter().copied().enumerate() {
            let y = 487 + 43 * i as i32;
            u.block(287, y, 990, 1, LINE, 0);
            u.left(288, y, 284, 42, 20, TEXT, skill(l, i));
            u.mid(575, y, 120, 42, 22, MINT, optional(now));
            for (j, row) in d.history.iter().enumerate() {
                let (s, c) = reading(now, row[i], self.career_values);
                u.mid(703 + 145 * j as i32, y, 142, 42, 20, c, s);
            }
        }

        u.panel(1322, 420, 534, 306);
        u.heading(1349, 431, 475, 52, 24, l.text("ca_ret"));
        let (status, c, hint) = retirement(d, l);
        u.left(1349, 489, 480, 45, 25, c, status);
        u.left(1349, 536, 480, 40, 18, SOFT, l.text(hint));
        u.block(1349, 588, 480, 1, LINE, 0);
        for (i, (k, s)) in [
            ("comparison_age", optional(d.age)),
            (
                "sort_contract_end",
                if d.end.is_empty() {
                    "—".into()
                } else {
                    d.end.clone()
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 600 + i as i32 * 55;
            u.left(1349, y, 255, 48, 20, SOFT, l.text(k));
            u.mid(1609, y, 213, 48, 21, TEXT, s);
        }
        u.panel(1322, 742, 534, 277);
        u.heading(1349, 753, 474, 49, 23, l.text("ca_reference"));
        for (j, k) in [
            "ca_note",
            if self.career_values {
                "ca_raw"
            } else {
                "ca_net"
            },
            "ca_cause",
            "ca_none",
        ]
        .iter()
        .enumerate()
        {
            u.left(
                1349,
                807 + 47 * j as i32,
                480,
                43,
                19,
                if j == 1 { TEXT } else { SOFT },
                l.text(k),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(id: usize) -> Box<Snapshot> {
        Box::new(Snapshot {
            id,
            age: Some(31),
            retiring: Some(2027),
            end: "2028-12-31".into(),
            members: vec![Member {
                id,
                name: "Impact".into(),
                skills: [Some(70); 12],
                ..Default::default()
            }],
            history: [[Some(69); 12], [Some(75); 12], [Some(68); 12], [None; 12]],
            training_xp: [Some(11); 8],
            champs: vec![Mastery {
                key: "archer".into(),
                value: 224,
                floor: Some(80),
                sets: Some(4),
            }],
            ..Default::default()
        })
    }
    fn open() -> View {
        let mut v = View::default();
        v.load(sample(193), Some((2027, 12, 31)));
        v.handle(Input::Tab(4));
        v.handle(Input::Progress(Track::Career));
        v
    }
    fn render(v: &View, l: Locale, scale: f32) -> Ui {
        let mut u = Ui::new(scale);
        let d = v.data.as_ref().unwrap();
        v.frame(&mut u, l, d, 0);
        v.career_view(&mut u, l, d, &d.members[0]);
        u
    }
    #[test]
    fn signed_extremes_and_unavailable_values() {
        assert_eq!(reading(Some(0), Some(100), false), ("-100".into(), GOLD));
        assert_eq!(reading(Some(100), Some(0), false), ("+100".into(), MINT));
        assert_eq!(reading(Some(42), Some(42), false).0, "0");
        assert_eq!(reading(None, Some(0), false).0, "—");
        assert_eq!(reading(None, Some(0), true).0, "0");
        assert_eq!(reading(Some(88), None, true).0, "—");
    }
    #[test]
    fn later_term_only_when_both_dates_are_known() {
        let mut d = sample(193);
        assert_eq!(retirement(&d, Locale::English).2, "ca_later");
        for date in ["2027-12-31", "2026-12-31", "2028-02-30", "2029-", ""] {
            d.end = date.into();
            let (s, _, hint) = retirement(&d, Locale::English);
            assert!(s.contains("2027"));
            assert_eq!(hint, "ca_separate");
        }
    }
    #[test]
    fn missing_and_conflicting_status_do_not_imply_active() {
        let mut d = sample(193);
        d.active = true;
        let l = Locale::English;
        assert_eq!(retirement(&d, l).0, l.text("ca_missing"));
        d.retiring = None;
        assert_eq!(retirement(&d, l).0, l.text("ca_active"));
        d.active = false;
        assert_eq!(retirement(&d, l).0, l.text("ca_missing"));
    }
    #[test]
    fn changing_raw_mode_preserves_both_unrelated_baselines() {
        let mut v = open();
        v.handle(Input::Progress(Track::Mastery));
        v.handle(Input::Pin);
        v.handle(Input::Progress(Track::Training));
        v.handle(Input::PinTraining);
        v.handle(Input::Progress(Track::Career));
        v.handle(Input::CareerValues(true));
        for k in [
            Input::ClearMastery,
            Input::ClearTraining,
            Input::FilterMastery,
            Input::TrackerPage(true),
        ] {
            v.handle(k);
        }
        assert!(v.career_values && v.mark.is_some() && v.training_mark.is_some());
        assert!(!v.changed_only);
        assert_eq!(v.page, 0);
        v.handle(Input::Tab(0));
        v.handle(Input::CareerValues(true));
        assert!(!v.career_values);
        assert_eq!(v.track, Track::Mastery);
    }
    #[test]
    fn player_refresh_uses_current_snapshot_even_if_a_panel_stays_open() {
        let mut v = open();
        let mut other = sample(400);
        other.active = true;
        other.retiring = None;
        other.history = [[None; 12]; 4];
        v.load(other, Some((2028, 1, 1)));
        let u = render(&v, Locale::English, 1.);
        assert!(u.labels.iter().any(|(_, s)| s == "No decision recorded"));
        assert!(!u
            .labels
            .iter()
            .any(|(_, s)| s.contains("Retiring in") || s == "+1"));
    }
    #[test]
    fn stored_values_and_differences_use_the_same_skill() {
        let mut v = open();
        for (raw, terms) in [(false, ["+1", "-5", "+2"]), (true, ["69", "75", "68"])] {
            v.handle(Input::CareerValues(raw));
            let u = render(&v, Locale::English, 1.);
            for term in terms {
                assert!(u.labels.iter().filter(|(_, s)| s == term).count() >= 12);
            }
        }
    }
    #[test]
    fn all_locales_scales_and_modes_are_read_only() {
        for l in Locale::ALL {
            for scale in [0.52, 0.66, 0.70, 1.] {
                for raw in [false, true] {
                    let mut v = open();
                    v.handle(Input::CareerValues(raw));
                    let u = render(&v, l, scale);
                    assert!(u.buttons.len() < SLOTS && u.fields.is_empty());
                    assert_eq!(
                        u.buttons
                            .iter()
                            .filter(|(_, e)| matches!(e, Input::Progress(_)))
                            .count(),
                        3
                    );
                    assert_eq!(
                        u.buttons
                            .iter()
                            .filter(|(_, e)| matches!(e, Input::CareerValues(_)))
                            .count(),
                        2
                    );
                    assert!(!u.buttons.iter().any(|(_, e)| matches!(
                        e,
                        Input::Apply
                            | Input::Confirm
                            | Input::Preview
                            | Input::Pin
                            | Input::PinTraining
                    )));
                    assert!(u
                        .labels
                        .iter()
                        .all(|(_, s)| !s.starts_with("ca_") && !s.contains("{year}")));
                }
            }
        }
    }
}
