use super::*;
use crate::protocol::{OfficeLine, RecordSummary};
use serde_json::json;

fn desk(k: RecordKind) -> Desk {
    let mut fields = vec![];
    let section = if k == Staff {
        Section::Staff
    } else {
        Section::Team
    };
    let mut add = |key: &str, value: Value, min, max, editable| {
        fields.push(Field {
            key: key.into(),
            label: format!("field.{key}"),
            value,
            section,
            min,
            max,
            editable,
        })
    };
    add("name", json!("2026-01-01T00:00:00"), None, None, true);
    if k == Staff {
        add("age", json!(31), Some(16), Some(100), true);
        add("staff.role", json!("Scouter"), None, None, false);
        for key in crate::staff::SKILLS {
            add(&format!("staff.{key}"), json!(40), Some(1), Some(100), true);
        }
    } else {
        add("team.popularity", json!(0), Some(0), Some(100), true);
        add(
            "team.total_balance",
            json!(1000.375),
            Some(-1000000000000000),
            Some(1000000000000000),
            true,
        );
        add(
            "team.scout_budget",
            json!(100.0),
            Some(0),
            Some(1000000000000000),
            true,
        );
        add("team.merchandise_products", json!(1), None, None, false);
    }
    let summary = RecordSummary {
        kind: k,
        id: 5,
        name: "Sample".into(),
        subtitle: "Club".into(),
        age: None,
        team_id: (k == Staff).then_some(8),
        region_id: None,
        potential: None,
        rating: None,
        salary: None,
        contract_end: None,
        positions: vec![],
        free_agent: false,
    };
    Desk::new(
        3,
        Box::new(RecordDetail {
            summary,
            fields,
            communication: None,
            retirement_year: None,
        }),
        vec![4, 5],
    )
}
fn review(d: &Desk) -> OfficeReview {
    let OfficeTask::Fields(es) = d.plan().unwrap().task else {
        panic!()
    };
    let lines = es
        .iter()
        .take(OFFICE_ROWS)
        .map(|e| OfficeLine {
            floor: None,
            name: "Sample".into(),
            label: format!("field.{}", e.key),
            edit: e.clone(),
        })
        .collect();
    OfficeReview {
        subject: d.subject(),
        ticket: d.ticket,
        token: 9,
        page: 0,
        total: es.len(),
        affected: 1,
        scoped: 1,
        lines,
    }
}
#[test]
fn cancel_keeps_local_input_while_discard_clears_every_group() {
    let mut d = desk(Staff);
    assert_eq!(d.raw(0), "2026-01-01T00:00:00");
    d.visible = true;
    d.selected = Some(1);
    assert!(d.read("0".into()));
    assert!(d.plan().is_err());
    assert!(d.read("40".into()));
    d.tab = 1;
    d.select_page(1);
    assert_eq!(d.selected, Some(12));
    assert!(d.read("80".into()));
    let r = review(&d);
    assert!(d.valid(&r));
    d.review = Some(r);
    d.armed = true;
    assert!(!d.read("90".into()));
    d.cancel();
    assert!(!d.armed);
    assert_eq!(d.raw(1), "40");
    assert_eq!(d.raw(12), "80");
    d.scope = 1;
    assert_eq!(d.plan().unwrap_err(), "of_single");
    d.reset_all();
    assert_eq!(d.scope, 0);
    assert!(!d.changed());
    assert_eq!(d.raw(12), "40");
}
#[test]
fn rejects_duplicates_mixed_kinds_forged_values_and_wrong_tickets() {
    let mut d = desk(Staff);
    d.visible = true;
    d.read("New".into());
    d.selected = Some(1);
    d.read("30".into());
    let r = review(&d);
    assert!(d.valid(&r));
    for n in 0..10 {
        let mut t = r.clone();
        let e = &mut t.lines[0].edit;
        match n {
            0 => e.kind = Team,
            1 => e.id = 3,
            2 => e.before = json!("Other"),
            3 => e.after = json!("Else"),
            4 => t.lines[1] = t.lines[0].clone(),
            5 => t.lines[0].label.clear(),
            6 => t.ticket += 1,
            7 => t.token = 0,
            8 => t.lines.reverse(),
            _ => t.page = 1,
        }
        assert!(!d.valid(&t));
    }
}
#[test]
fn a_checked_review_can_only_name_explicit_staff_ids() {
    let mut d = desk(Staff);
    d.draft.insert(1, "40".into());
    let mut r = review(&d);
    d.scope = 1;
    r.scoped = 2;
    r.lines[0].edit.id = 4;
    assert!(d.valid(&r));
    assert!(r.needs_ack(&d.plan().unwrap()));
    r.lines[0].edit.id = 44;
    assert!(!d.valid(&r));
    r.lines[0].edit.id = 4;
    r.scoped = 1;
    assert!(!d.valid(&r));
}
#[test]
fn financial_precision_and_independent_budget_warning_survive_navigation() {
    let mut d = desk(Team);
    d.visible = true;
    d.tab = 1;
    d.select_page(0);
    assert!(d.read("-20.0625".into()));
    let r = review(&d);
    assert_eq!(r.lines[0].edit.after, json!(-20.0625));
    d.tab = 0;
    let s = State {
        office: Some(d),
        ..Default::default()
    };
    let mut u = Ui::new(1.);
    s.office_panel(&mut u);
    assert!(u
        .labels
        .iter()
        .any(|(_, text)| text == s.locale.text("of_independent")));
    let mut d = s.office.unwrap();
    d.tab = 1;
    assert!(d.read("1000.375".into()));
    assert!(!d.changed());
    for raw in ["NaN", "1e9", "-", "1000000000000001"] {
        d.read(raw.into());
        assert!(d.plan().is_err(), "{raw}")
    }
}
#[test]
fn staff_rules_and_team_budget_bounds_are_distinct() {
    for k in [Staff, Team] {
        let mut d = desk(k);
        d.tab = d.groups.len() - 1;
        d.arg = "0".into();
        assert_eq!(d.plan().is_ok(), k == Team);
        d.rule = 1;
        d.arg = "-100".into();
        assert_eq!(d.plan().is_ok(), k == Staff);
        d.arg = "-101".into();
        assert!(d.plan().is_err());
        d.rule = 2;
        assert_eq!(d.plan().is_ok(), k == Staff);
    }
}
#[test]
fn office_controls_fit_and_have_localized_labels() {
    for k in [Staff, Team, Athlete] {
        let mut s = State {
            office: Some(if k == Athlete { player_desk() } else { desk(k) }),
            ..Default::default()
        };
        for l in Locale::ALL {
            s.locale = l;
            for scale in [0.67, 0.71, 1.] {
                for mode in 0..7 {
                    for tab in 0..s.office.as_ref().unwrap().groups.len() {
                        let d = s.office.as_mut().unwrap();
                        d.reset_all();
                        d.tab = tab;
                        d.select_page(0);
                        match mode {
                            1 => d.scope = 1,
                            2 => d.modal = Some(Modal::Discard),
                            3 => d.modal = Some(Modal::Undo),
                            4 | 5 => {
                                d.tab = 0;
                                d.draft.insert(0, "가".repeat(80));
                                let mut r = review(d);
                                if mode == 5 {
                                    r.total = 10;
                                    r.lines.resize(9, r.lines[0].clone())
                                }
                                d.review = Some(r)
                            }
                            6 => {
                                d.scope = d.scopes.len() - 1;
                                d.rule = 2
                            }
                            _ => {}
                        }
                        let mut u = Ui::new(scale);
                        s.office_panel(&mut u);
                        assert!(u.buttons.len() <= SLOTS);
                        let rs: Vec<_> = u
                            .rects
                            .iter()
                            .copied()
                            .chain(u.fields.iter().map(|f| f.1))
                            .collect();
                        for (i, &[x, y, w, h]) in rs.iter().enumerate() {
                            assert!(x >= 0 && x + w <= 1880 && y >= 0 && y + h <= 1040);
                            for &[a, b, c, e] in &rs[i + 1..] {
                                assert!(x >= a + c || a >= x + w || y >= b + e || b >= y + h)
                            }
                        }
                        for (_, label) in &u.labels {
                            assert!(!label.starts_with("of_") && !label.starts_with("pl_"));
                            assert!(!label.ends_with('…'), "{l:?} {k:?} {mode} {tab} {label}");
                        }
                    }
                }
            }
        }
    }
}

fn player_desk() -> Desk {
    let mut data = desk(Staff).data;
    data.summary.kind = Athlete;
    data.fields.truncate(2);
    for f in &mut data.fields {
        f.section = Section::Stats;
    }
    let mut field = |section: Section, k: &str, v: Value, lo, hi| {
        data.fields.push(Field {
            key: k.into(),
            label: format!("field.{k}"),
            section,
            value: v,
            min: Some(lo),
            max: Some(hi),
            editable: true,
        });
    };
    field(
        Section::Traits,
        "trait.aggressive_play",
        json!(37),
        -100,
        100,
    );
    field(
        Section::Traits,
        "trait.defensive_play",
        json!(-37),
        -100,
        100,
    );
    field(Section::Languages, "language.1", json!(50), 0, 100);
    field(Section::Languages, "language.2", Value::Null, 0, 100);
    field(Section::Mastery, "mastery.monk", json!(791), 390, 1000);
    field(Section::Mastery, "mastery.other", json!(700), 600, 1000);
    for (k, n) in [
        ("top", 40),
        ("mid", 35),
        ("jungle", 30),
        ("bottom", 0),
        ("support", 0),
    ] {
        field(
            Section::Positions,
            &format!("position.{k}"),
            json!(n),
            0,
            100,
        );
    }
    field(
        Section::Hidden,
        "hidden.stamina_recovery_min",
        json!(10),
        1,
        100,
    );
    field(
        Section::Hidden,
        "hidden.stamina_recovery_max",
        json!(40),
        1,
        100,
    );
    for k in crate::records::PLAYER_STATS {
        field(Section::Stats, &format!("stat.{k}"), json!(30), 0, 100);
    }
    for i in 0..8 {
        field(
            Section::Mastery,
            &format!("mastery.c{i}"),
            json!(580),
            300,
            1000,
        );
    }
    let mut d = Desk::new(14, data, vec![4, 5]);
    d.visible = true;
    d
}
fn group(d: &mut Desk, g: Group) {
    d.tab = d.groups.iter().position(|&v| v == g).unwrap();
    d.select_page(0)
}
#[test]
fn player_language_blank_is_never_consent_to_remove() {
    let mut d = player_desk();
    group(&mut d, Group::Languages);
    assert!(d.read(String::new()));
    assert!(d.plan().is_err());
    d.player_action(ToggleRegion);
    assert_eq!(review(&d).lines[0].edit.after, Value::Null);
    assert!(!d.read(String::new()));
    d.player_action(ToggleRegion);
    assert!(!d.changed());
    d.selected = Some(5);
    assert!(d.read("0".into()));
    assert_eq!(review(&d).lines[0].edit.after, json!(0));
    d.player_action(ToggleRegion);
    assert!(!d.changed());
    assert!(!d.read(player_tools::REMOVE.into()));
}
#[test]
fn player_playstyle_mirrors_and_reverts_without_a_second_write() {
    let mut d = player_desk();
    group(&mut d, Group::Traits);
    d.player_action(ToggleTrait);
    assert_eq!((d.raw(2), d.raw(3)), ("50".into(), "-50".into()));
    d.player_action(ToggleTrait);
    assert!(!d.changed());
    d.selected = Some(3);
    assert!(d.read("70".into()));
    assert_eq!(d.raw(2), "-70");
    d.selected = Some(2);
    d.player_action(ClearTrait);
    let r = review(&d);
    assert!(d.valid(&r));
    assert_eq!(r.total, 1);
    assert_eq!(d.raw(3), "0");
}
#[test]
fn player_position_and_stamina_limits_use_the_entire_draft() {
    let mut d = player_desk();
    d.draft.insert(11, "30".into());
    assert_eq!(d.plan().unwrap_err(), "max_three_positions");
    d.draft.insert(8, "0".into());
    assert_eq!(review(&d).lines[0].edit.after, json!(0));
    d.draft.insert(13, "50".into());
    assert_eq!(d.plan().unwrap_err(), "invalid_stamina_range");
    d.draft.insert(14, "75".into());
    assert_eq!(review(&d).total, 4);
}
#[test]
fn mastery_checks_win_over_filters_and_loss_of_a_key_never_widens_scope() {
    let mut d = player_desk();
    group(&mut d, Group::Champions);
    d.player.active.insert("other".into());
    d.player_action(CheckChampion(6));
    d.player_action(CycleChampions);
    assert_eq!(d.indices(), vec![7]);
    assert_eq!(d.keys(), vec!["mastery.monk"]);
    group(&mut d, Group::MasteryRule);
    d.arg = "389".into();
    assert!(d.plan().is_err());
    d.arg = "390".into();
    assert!(d.plan().is_ok());
    let mut fresh = player_desk();
    fresh.data.fields.remove(6);
    fresh.player.restore(&d.player, &fresh.data.fields);
    assert!(fresh.keys().is_empty());
    group(&mut fresh, Group::MasteryRule);
    fresh.rule = 2;
    assert_eq!(fresh.plan().unwrap_err(), "no_batch_fields");
}
#[test]
fn mastery_review_recomputes_the_clamp_for_each_record() {
    let mut d = player_desk();
    d.draft.insert(6, "390".into());
    let mut r = review(&d);
    d.reset_all();
    group(&mut d, Group::MasteryRule);
    d.player.checked.insert("mastery.monk".into());
    d.rule = 1;
    d.arg = "-1000".into();
    assert!(!d.valid(&r));
    r.lines[0].floor = Some(390);
    assert!(d.valid(&r));
    r.lines[0].floor = Some(300);
    assert!(!d.valid(&r));
    d.scope = 1;
    r.scoped = 2;
    r.lines[0].edit.id = 4;
    assert!(!d.valid(&r));
    r.lines[0].edit.after = json!(300);
    assert!(d.valid(&r));
    r.lines[0].floor = Some(780);
    assert!(!d.valid(&r));
}
#[test]
fn player_rule_revisits_require_identical_rows_and_unique_records() {
    let mut d = player_desk();
    group(&mut d, Group::Tools);
    d.rule = 2;
    let mut lines: Vec<_> = d
        .data
        .fields
        .iter()
        .filter(|f| f.key.starts_with("stat."))
        .map(|f| OfficeLine {
            floor: None,
            name: "One".into(),
            label: f.label.clone(),
            edit: Edit {
                kind: Athlete,
                id: 5,
                key: f.key.clone(),
                before: json!(30),
                after: json!(100),
            },
        })
        .collect();
    let end = lines.split_off(OFFICE_ROWS);
    let a = OfficeReview {
        token: 8,
        ticket: 14,
        subject: d.subject(),
        page: 0,
        total: 12,
        affected: 1,
        scoped: 1,
        lines,
    };
    let mut b = OfficeReview {
        page: 1,
        lines: end,
        ..a.clone()
    };
    assert!(d.valid(&a));
    d.accept_page(a.clone());
    assert!(d.valid(&b));
    let mut bad = b.clone();
    bad.lines[0] = a.lines[2].clone();
    assert!(!d.valid(&bad));
    d.accept_page(b.clone());
    assert!(d.valid(&a));
    d.accept_page(a);
    b.lines[0].name = "Wrong".into();
    assert!(!d.valid(&b));
    d.cancel();
    assert!(d.reviewed.is_empty());
}
