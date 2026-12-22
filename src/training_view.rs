//! Session-local observations. No SDK calls, write commands, projected edits or rate inference.
use super::*;

#[derive(Debug, Clone)]
pub(super) struct Baseline {
    id: usize,
    club: Option<usize>,
    name: String,
    day: Option<Date>,
    skills: [Option<u8>; 8],
    xp: [Option<i32>; 8],
    tendencies: [Option<i16>; 4],
}

impl Baseline {
    fn available(d: &Snapshot) -> bool {
        d.training_xp.iter().any(Option::is_some) || d.tendencies.iter().any(Option::is_some)
    }

    pub(super) fn capture(d: &Snapshot, day: Option<Date>) -> Option<Self> {
        let m = d.members.iter().find(|m| m.id == d.id)?;
        if !Self::available(d) || m.name.is_empty() {
            return None;
        }
        Some(Self {
            id: d.id,
            club: d.team_id,
            name: m.name.clone(),
            day,
            skills: std::array::from_fn(|i| m.skills[i]),
            xp: d.training_xp,
            tendencies: d.tendencies,
        })
    }

    pub(super) fn matches(&self, d: &Snapshot, day: Option<Date>) -> bool {
        self.id == d.id
            && self.club == d.team_id
            && d.members
                .iter()
                .any(|m| m.id == self.id && m.name == self.name)
            && self
                .day
                .is_none_or(|start| day.is_some_and(|now| now >= start))
    }
}

fn delta<T: Into<i64>>(now: Option<T>, before: Option<T>) -> Option<i64> {
    Some(now?.into() - before?.into())
}

fn fmt(n: Option<impl ToString>) -> String {
    n.map(|n| n.to_string()).unwrap_or_else(|| "—".to_owned())
}

fn difference(u: &mut Ui, x: i32, y: i32, w: i32, value: Option<i64>, rating: bool) {
    // XP can reset as a rating rises. Its direction alone isn't good or bad.
    let color = match value {
        None | Some(0) => SOFT,
        Some(n) if rating && n > 0 => MINT,
        Some(_) if rating => GOLD,
        _ => VIOLET,
    };
    u.mid(x, y, w, 55, 21, color, fmt(value.map(|n| format!("{n:+}"))));
}

impl View {
    pub(super) fn tracker_switch(&self, u: &mut Ui, l: Locale) {
        u.button(
            285,
            345,
            162,
            42,
            l.text("tab_mastery"),
            self.track == Track::Mastery,
            Input::Progress(Track::Mastery),
        );
        u.button(
            455,
            345,
            184,
            42,
            l.text("tr_xp"),
            self.track == Track::Training,
            Input::Progress(Track::Training),
        );
        u.button(647, 345, 155, 42, l.text("ca_tab"), self.track == Track::Career,
            Input::Progress(Track::Career));
    }
    pub(super) fn training_view(&self, u: &mut Ui, l: Locale, d: &Snapshot, m: &Member) {
        u.panel(260, 328, 1596, 76);
        self.tracker_switch(u, l);
        let old = self
            .training_mark
            .as_ref()
            .filter(|p| p.matches(d, self.date));
        let label = if let Some(p) = old {
            format!("{}   /   {}", date(p.day), date(self.date))
        } else if let Some(p) = &self.training_mark {
            format!("{}  #{}   ·   {}", l.text("tr_since"), p.id, date(p.day))
        } else {
            l.text("rv_unsaved").to_owned()
        };
        u.left(826, 344, 395, 44, 20, SOFT, label);
        if Baseline::available(d) && !m.name.is_empty() {
            let label = if self.training_mark.is_some() {
                "tr_replace"
            } else {
                "rv_pin"
            };
            u.button(1236, 345, 372, 42, l.text(label), true, Input::PinTraining);
        } else {
            u.mid(1236, 345, 372, 42, 19, SOFT, l.text("tr_na"));
        }
        if old.is_some() {
            u.button(
                1620,
                345,
                209,
                42,
                l.text("tr_clear"),
                false,
                Input::ClearTraining,
            );
        }
        u.panel(260, 420, 1018, 599);
        u.heading(289, 432, 435, 50, 27, l.text("tr_xp"));
        u.left(289, 486, 245, 40, 18, SOFT, l.text("stats"));
        for (x, w, key) in [
            (540, 110, "tr_level"),
            (654, 110, "rv_delta"),
            (774, 158, "tr_old"),
            (936, 158, "tr_now"),
            (1099, 158, "tr_net"),
        ] {
            u.mid(x, 486, w, 40, 18, SOFT, l.text(key));
        }
        for i in 0..8 {
            let y = 532 + i as i32 * 58;
            u.block(287, y, 963, 1, LINE, 0);
            u.left(289, y, 248, 55, 21, TEXT, skill(l, i));
            u.mid(540, y, 110, 55, 23, TEXT, fmt(m.skills[i]));
            difference(
                u,
                654,
                y,
                110,
                delta(m.skills[i], old.and_then(|p| p.skills[i])),
                true,
            );
            let base = old.and_then(|p| p.xp[i]);
            u.mid(774, y, 158, 55, 20, SOFT, fmt(base));
            u.mid(936, y, 158, 55, 21, TEXT, fmt(d.training_xp[i]));
            difference(u, 1099, y, 158, delta(d.training_xp[i], base), false);
        }
        u.panel(1294, 420, 562, 393);
        u.heading(1321, 432, 500, 50, 27, l.text("traits"));
        for (x, w, k) in [
            (1542, 106, "rv_start"),
            (1651, 88, "rv_value"),
            (1741, 98, "rv_delta"),
        ] {
            u.mid(x, 486, w, 40, 17, SOFT, l.text(k));
        }
        for (i, key) in [
            "tr_style",
            "field.trait.fight_join",
            "field.trait.lane_intervention",
            "field.trait.jungle_invade",
        ]
        .iter()
        .enumerate()
        {
            let y = 532 + i as i32 * 56;
            let base = old.and_then(|p| p.tendencies[i]);
            let v = d.tendencies[i];
            u.block(1321, y, 507, 1, LINE, 0);
            u.left(1321, y, 217, 55, 20, TEXT, l.text(key));
            u.mid(1542, y, 106, 55, 20, SOFT, fmt(base));
            u.mid(1651, y, 88, 55, 22, TEXT, fmt(v));
            difference(u, 1741, y, 98, delta(v, base), false);
        }
        u.left(1321, 762, 512, 35, 17, SOFT, l.text("tr_signed"));
        u.panel(1294, 829, 562, 190);
        u.heading(1321, 841, 508, 43, 23, l.text("tr_read"));
        for (i, key) in ["tr_note1", "tr_note2", "tr_note3"].iter().enumerate() {
            u.left(
                1321,
                886 + i as i32 * 38,
                512,
                36,
                18,
                if i == 0 { GOLD } else { SOFT },
                l.text(key),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Option<Date> = Some((2026, 1, 1));
    fn data(id: usize) -> Box<Snapshot> {
        let m = Member {
            id,
            name: "Example".into(),
            skills: [Some(35); 12],
            roles: [Some(55); 5],
        };
        Box::new(Snapshot {
            id,
            team_id: Some(0),
            members: vec![m],
            champs: vec![Mastery {
                key: "archer".into(), value: 290, floor: Some(140), sets: Some(0),
            }],
            training_xp: [Some(1311); 8],
            tendencies: [Some(-50), Some(0), Some(13), Some(47)],
            ..Default::default()
        })
    }
    fn opened() -> View {
        let mut v = View::default();
        v.load(data(10), START);
        v.handle(Input::Tab(4));
        v.handle(Input::Progress(Track::Training));
        v
    }
    fn render(v: &View, l: Locale, scale: f32) -> Ui {
        let mut u = Ui::new(scale);
        let d = v.data.as_ref().unwrap();
        v.frame(&mut u, l, d, 0);
        v.training_view(&mut u, l, d, &d.members[0]);
        u
    }
    #[test]
    fn a_falling_counter_can_accompany_a_rising_rating() {
        let mut v = opened();
        v.handle(Input::PinTraining);
        let mut after = data(10);
        after.members[0].skills[0] = Some(36);
        after.training_xp[0] = Some(36);
        after.tendencies[0] = Some(45);
        v.load(after, Some((2026, 1, 2)));
        let u = render(&v, Locale::English, 1.);
        for expected in ["+1", "-1275", "+95", "-50", "2026-01-01   /   2026-01-02"] {
            assert!(u.labels.iter().any(|(_, v)| v == expected), "{expected}");
        }
        assert_eq!(v.training_mark.unwrap().xp[0], Some(1311));
    }
    #[test]
    fn signed_extremes_are_widened_before_subtraction() {
        assert_eq!(delta(Some(i32::MAX), Some(i32::MIN)), Some(4294967295));
        assert_eq!(delta(Some(i32::MIN), Some(i32::MAX)), Some(-4294967295));
        assert_eq!(delta(None, Some(0)), None);
        assert_eq!(delta(Some(0), None), None);
        assert_eq!(delta(Some(0), Some(0)), Some(0));
    }
    #[test]
    fn refuses_wrong_id_changed_club_name_and_older_date() {
        let b = Baseline::capture(&data(10), START).unwrap();
        assert!(!b.matches(&data(11), START));
        assert!(!b.matches(&data(10), None));
        assert!(!b.matches(&data(10), Some((2025, 12, 31))));
        let mut d = data(10);
        d.team_id = Some(3);
        assert!(!b.matches(&d, START));
        d.team_id = Some(0);
        d.members[0].name.push('!');
        assert!(!b.matches(&d, START));
        d.members.clear();
        assert!(Baseline::capture(&d, START).is_none());
    }
    #[test]
    fn changing_player_never_retargets_the_baseline() {
        let mut v = opened();
        v.handle(Input::PinTraining);
        v.load(data(11), START);
        let u = render(&v, Locale::English, 1.);
        assert!(!u.buttons.iter().any(|(_, x)| *x == Input::ClearTraining));
        v.handle(Input::ClearTraining);
        assert_eq!(v.training_mark.as_ref().unwrap().id, 10);
        v.handle(Input::PinTraining);
        assert_eq!(v.training_mark.as_ref().unwrap().id, 11);
        v.handle(Input::ClearTraining);
        assert!(v.training_mark.is_none());
    }
    #[test]
    fn no_snapshot_or_no_samples_cannot_destroy_an_existing_mark() {
        let mut v = opened();
        v.handle(Input::PinTraining);
        let mut d = data(11);
        d.training_xp = [None; 8];
        d.tendencies = [None; 4];
        v.load(d, START);
        v.handle(Input::PinTraining);
        let u = render(&v, Locale::English, 1.);
        assert!(!u.buttons.iter().any(|(_, x)| *x == Input::PinTraining));
        v.reset_workspace();
        v.handle(Input::ClearTraining);
        assert_eq!(v.training_mark.as_ref().unwrap().id, 10);
        assert!(View::default().training_mark.is_none());
    }
    #[test]
    fn champions_and_training_never_share_pins_or_page_actions() {
        let mut v = opened();
        v.page = 3;
        v.handle(Input::TrackerPage(true));
        v.handle(Input::Pin);
        assert_eq!(v.page, 3);
        assert!(v.mark.is_none());
        v.handle(Input::PinTraining);
        v.handle(Input::Progress(Track::Mastery));
        v.handle(Input::ClearTraining);
        v.handle(Input::Pin);
        assert!(v.mark.is_some() && v.training_mark.is_some());
        v.handle(Input::Tab(0));
        v.handle(Input::Progress(Track::Training));
        assert_eq!(v.track, Track::Mastery);
        v.handle(Input::Tab(4));
        assert_eq!(v.track, Track::Mastery);
    }
    #[test]
    fn progress_has_no_writers_and_fits_every_language_and_scale() {
        let mut v = opened();
        v.handle(Input::PinTraining);
        for l in Locale::ALL {
            for scale in [0.52, 0.66, 0.70, 1.] {
                let u = render(&v, l, scale);
                assert!(u.buttons.len() < SLOTS);
                assert!(u.fields.is_empty());
                assert!(u.buttons.iter().any(|(_, x)| *x == Input::Progress(Track::Mastery)));
                assert!(u.buttons.iter().any(|(_, x)| *x == Input::ClearTraining));
                assert!(!u
                    .buttons
                    .iter()
                    .any(|(_, x)| matches!(x, Input::Apply | Input::Preview | Input::Confirm)));
                assert!(u.labels.iter().all(|(_, s)| !s.starts_with("tr_")));
            }
        }
    }
}
