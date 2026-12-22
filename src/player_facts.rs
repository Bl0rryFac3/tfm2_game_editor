//! Identity, language and rating details for the selected player. Read only.
//! Player IDs are scoped to this career. No player document is cached here.
use super::*;

pub(super) fn club_name(d: &Snapshot, l: Locale) -> String {
    match (d.team.trim(), d.team_id) {
        ("", Some(id)) => format!("#{id}"),
        ("", None) if d.agreement.get("InContract").is_some() => "—".into(),
        ("", None) => l.text("rv_free").into(),
        (name, _) => name.into(),
    }
}

fn number(n: Option<u32>, l: Locale) -> String {
    n.map(|x| l.format_integer(x.into()))
        .unwrap_or_else(|| "—".into())
}

fn switch(l: Locale, value: Option<bool>) -> &'static str {
    match value {
        None => "—",
        Some(true) => l.text("pf_yes"),
        Some(false) => l.text("pf_no"),
    }
}

// Count the whole current team once. Missing skills must not dilute the
// denominator. An unattached athlete has no team mean.
fn benchmark(d: &Snapshot, core: bool) -> Option<(usize, f64)> {
    d.team_id?;
    let mut count = 0;
    let mut total = 0.;
    for p in &d.members {
        let score = if core {
            p.core_ovr().map(f64::from)
        } else {
            p.average()
        };
        if let Some(v) = score {
            count += 1;
            total += v;
        }
    }
    (count != 0).then(|| (count, total / count as f64))
}

impl View {
    pub(super) fn facts_view(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member) {
        if let Some(page)=self.journal.as_ref().filter(|j|j.matches(d)){page.draw(u,l);return}
        let info = &d.facts;
        let t = |key| l.text(key);
        let region = |id: usize| super::super::region_label(l, id);
        let missing = || "—".to_string();
        u.panel(260, 328, 505, 478);
        u.heading(285, 345, 451, 42, 25, t("pf_identity"));
        u.left(
            285,
            394,
            453,
            48,
            26,
            MINT,
            format!("#{}   {}", p.id, p.name),
        );
        for (i, (key, val)) in [
            (
                "team_id",
                d.team_id.map(|id| format!("#{id}")).unwrap_or_else(missing),
            ),
            (
                "pf_club_region",
                d.region.map(region).unwrap_or_else(missing),
            ),
            (
                "communication_native",
                info.origin.map(region).unwrap_or_else(missing),
            ),
            ("pf_lock", switch(l, info.transfer_locked).to_string()),
            ("pf_fa", number(info.years_as_fa, l)),
            ("pf_image", switch(l, info.custom_portrait).to_string()),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 453 + 55 * i as i32;
            u.block(285, y, 455, 1, LINE, 0);
            u.left(285, y, 254, 53, 19, SOFT, t(key));
            u.mid(540, y, 197, 53, 20, TEXT, val);
        }

        u.panel(780, 328, 561, 478);
        u.heading(805, 345, 508, 42, 25, t("communication_languages"));
        u.left(806, 396, 232, 42, 18, SOFT, t("region"));
        u.mid(1045, 396, 126, 42, 18, MINT, t("pf_level"));
        u.mid(1176, 396, 145, 42, 18, VIOLET, t("pf_xp"));
        for i in 0..6 {
            let y = 453 + 55 * i as i32;
            let val = info.language[i];
            let xp = info.language_xp[i];
            u.block(805, y, 510, 1, LINE, 0);
            u.left(806, y, 230, 53, 20, TEXT, region(i));
            u.mid(
                1045,
                y,
                126,
                53,
                22,
                if val.is_some() { MINT } else { SOFT },
                optional(val),
            );
            u.mid(
                1176,
                y,
                145,
                53,
                20,
                if xp.is_some() { VIOLET } else { SOFT },
                xp.map(|x| l.format_integer(x.into()))
                    .unwrap_or_else(missing),
            );
        }

        u.panel(1356, 328, 500, 478);
        u.left(1382, 345, 205, 42, 21, TEXT,t("pf_stream"));
        u.button(1591,343,242,46,t("br_tools"),true,Input::Support(journal::Cmd::Open));
        u.left(1382, 396, 442, 42, 18, SOFT, t("pf_stored"));
        for (i, key) in ["ca_current", "ca_week", "ca_month", "ca_year"]
            .iter()
            .enumerate()
        {
            let y = 453 + 60 * i as i32;
            u.block(1382, y, 445, 1, LINE, 0);
            u.left(1382, y, 224, 58, 20, TEXT, t(key));
            u.mid(
                1608,
                y,
                217,
                58,
                22,
                if i == 0 { MINT } else { TEXT },
                number(info.streaming_minutes[i], l),
            );
        }
        u.block(1382, 702, 446, 80, "#121e30ff", 9);
        u.left(1397, 706, 415, 33, 17, SOFT, t("pf_dash"));
        u.left(1397, 740, 415, 33, 17, SOFT, t("pf_zero"));

        for (i, (label, formula, own)) in [
            ("pf_ovr", "pf_eight", p.core_ovr().map(f64::from)),
            ("rv_avg", "pf_twelve", p.average()),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 260 + 806 * i as i32;
            u.panel(x, 822, 790, 197);
            u.heading(x + 26, 834, 322, 40, 23, t(label));
            u.left(x + 26, 877, 730, 35, 18, SOFT, t(formula));
            let own_text = own
                .map(|n| {
                    if i == 0 {
                        format!("{n:.0}")
                    } else {
                        format!("{n:.2}")
                    }
                })
                .unwrap_or_else(missing);
            let mean = benchmark(d, i == 0);
            let group = mean
                .map(|(count, v)| format!("{v:.2}  ({count})"))
                .unwrap_or_else(missing);
            let delta = own
                .zip(mean)
                .map(|(v, (_, avg))| format!("{:+.2}", v - avg))
                .unwrap_or_else(missing);
            for (j, (caption, value, color)) in [
                ("ca_current", own_text, MINT),
                ("rv_mean", group, TEXT),
                ("pf_gap", delta, VIOLET),
            ]
            .into_iter()
            .enumerate()
            {
                let left = x + 12 + 255 * j as i32;
                u.mid(left, 919, 249, 35, 18, SOFT, t(caption));
                u.mid(left, 952, 249, 49, 25, color, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster() -> Snapshot {
        let mut d = Snapshot {
            id: 7,
            team_id: Some(0),
            team: "Rapid Storm".into(),
            ..Snapshot::default()
        };
        for id in [7, 8, 9] {
            let mut m = Member {
                id,
                name: "유저名".into(),
                skills: [Some(if id == 7 { 50 } else { 80 }); 12],
                ..Member::default()
            };
            if id == 8 {
                m.skills[11] = None;
            }
            if id == 9 {
                m.skills[0] = None;
            }
            d.members.push(m);
        }
        d
    }

    #[test]
    fn squad_baselines_count_valid_members_even_with_duplicate_names() {
        let mut d = roster();
        assert_eq!(benchmark(&d, true), Some((2, 65.)));
        assert_eq!(benchmark(&d, false), Some((1, 50.)));
        d.team_id = None;
        assert_eq!(benchmark(&d, true), None);
        d.team_id = Some(42);
        d.members.clear();
        assert_eq!(benchmark(&d, true), None);
    }

    #[test]
    fn details_are_localized_and_read_only_at_four_sizes() {
        let mut v = View::default();
        let mut d = roster();
        d.facts.language = [Some(0), None, Some(100), None, Some(1), Some(17)];
        d.facts.language_xp[1] = Some(123);
        d.facts.origin = Some(4);
        d.facts.streaming_minutes[0] = Some(660);
        v.load(Box::new(d), None);
        v.handle(Input::Tab(6));
        for l in Locale::ALL {
            for (w, h) in [(1024., 600.), (1280., 720.), (1366., 768.), (1920., 1080.)] {
                let d = v.data.as_ref().unwrap();
                let mut u = Ui::new(View::scaling(w, h));
                v.frame(&mut u, l, d, 0);
                v.facts_view(&mut u, l, d, &d.members[0]);
                assert!(u.fields.is_empty() && u.buttons.len() <= SLOTS);
                assert!(!u.labels.iter().any(|s| s.1.starts_with("pf_")));
                assert!(u.buttons.iter().any(|x| x.1 == Input::Tab(6)));
                assert!(!u.buttons.iter().any(|x| matches!(
                    x.1,
                    Input::Edit | Input::Apply | Input::Confirm | Input::Preview
                )));
                for want in ["#0", "660", "65.00  (2)", "-15.00", "123", "0", "—"] {
                    assert!(u.labels.iter().any(|s| s.1 == want), "{want} {l:?} {w}");
                }
            }
        }
        assert!(v.preview().is_none());
        assert_eq!(v.handle(Input::Player(8)), Some(8));
    }

    #[test]
    fn staged_rating_uses_the_draft_but_cannot_enter_details() {
        let mut v = View::default();
        v.load(Box::new(roster()), None);
        v.handle(Input::Edit);
        for _ in 0..4 {
            v.handle(Input::Step(1, true));
        }
        v.handle(Input::Tab(6));
        assert_eq!(v.tab, 0);
        let d = v.data.as_ref().unwrap();
        let p = v.draft.as_ref().unwrap().project(d, 0);
        assert_eq!(d.members[0].core_ovr(), Some(50));
        assert_eq!(p.members[0].core_ovr(), Some(51));
        assert_eq!(p.members[0].skills[1], Some(54));
        let mut u = Ui::new(1.);
        v.frame(&mut u, Locale::English, &p, 0);
        for wanted in ["Draft OVR", "51", "50.33"] {
            assert!(u.labels.iter().any(|s| s.1 == wanted), "{wanted}");
        }
        assert!(!u.buttons.iter().any(|x| x.1 == Input::Tab(6)));
    }
}
