use super::*;
use crate::support::{Command, Options, Panel};
fn setup() -> Fixture {
    let mut f = Fixture::with_players();
    f.team = json!({"id":7});
    f.athletes.insert(1,json!({
 "name":"Same","id":1,"age":27,"academy_of":null,"became_staff_id":null,"retirement":"Active","past_contracts":[],
 "contract":{"InContract":{"team_id":7,"start_date":"2026-01-01T09:00:00","end_date":"2028-12-31T23:59:59","weekly_salary":11.25,"transfer_fee":0.0,"transfer_requests":[],"recruit_requests":[],"incentives":[]}},
 "season_statistics":[],"stat":{"last_hit":72,"mental":80,"ego":55},"training_exp":{"last_hit":95,"mental":-12},
 "trait_values":{"0":-32,"1":40,"2":0,"3":40,"4":89},
 "champion_proficiency":{"one":{"value":987,"floor":560,"sentinel":[1,2]},"two":{"value":327,"floor":300},"three":{"value":51,"floor":77}}
 }));
    f
}
fn send(f: &mut Fixture, e: &mut EditorState, c: Command) -> Result<Box<Panel>, String> {
    f.with_context(
        |ctx| match e.handle_owned(ctx, Request::Support(1, c), Some(7))? {
            Response::Support(p) => Ok(p),
            _ => panic!(),
        },
    )
}
fn begin(f: &mut Fixture, e: &mut EditorState, o: Options) -> Box<Panel> {
    let r = send(f, e, Command::Read).unwrap();
    let x = send(f, e, Command::Review(r.ticket, o)).unwrap();
    assert_eq!(x.reviewed, Some(o));
    send(f, e, Command::Start(x.ticket)).unwrap()
}
fn step(
    f: &mut Fixture,
    e: &mut EditorState,
    edit: impl FnOnce(&mut Value),
) -> Result<bool, String> {
    f.with_context(|c| e.assist.before(c));
    edit(f.athletes.get_mut(&1).unwrap());
    f.with_context(|c| e.assist.after(c))
}
fn all() -> Options {
    Options {
        training: true,
        trait_gain: true,
        mastery: true,
        decay: true,
        protect: true,
        ..Options::default()
    }
}
#[test]
fn review_only_no_automatic_write_and_fresh_ticket_required() {
    let mut f = setup();
    let mut e = EditorState::default();
    let read = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(send(&mut f, &mut e, Command::Start(read.ticket)).is_err());
    let r = send(&mut f, &mut e, Command::Read).unwrap();
    let p = send(&mut f, &mut e, Command::Review(r.ticket, all())).unwrap();
    f.athletes.get_mut(&1).unwrap()["name"] = json!("Changed");
    assert!(send(&mut f, &mut e, Command::Start(p.ticket)).is_err());
    assert!(!e.assist.running());
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn exact_same_tick_increments_are_reversible_without_rewinding_the_game() {
    let mut f = setup();
    let mut e = EditorState::default();
    let other = f.athletes[&2].clone();
    let mut host = Value::Null;
    begin(&mut f, &mut e, all());
    assert!(step(&mut f, &mut e, |v| {
        v["training_exp"]["last_hit"] = json!(123);
        v["training_exp"]["mental"] = json!(5);
        v["stat"]["mental"] = json!(78);
        v["stat"]["ego"] = json!(54);
        v["trait_values"]["0"] = json!(-41);
        v["trait_values"]["1"] = json!(45);
        v["trait_values"]["4"] = json!(95);
        v["champion_proficiency"]["one"]["value"] = json!(994);
        v["champion_proficiency"]["two"]["value"] = json!(301);
        v["champion_proficiency"]["three"]["value"] = json!(50);
        host = v.clone()
    })
    .unwrap());
    let a = &f.athletes[&1];
    assert_eq!(a["training_exp"], json!({"last_hit":151,"mental":5}));
    assert_eq!(a["stat"]["mental"], 80);
    assert_eq!(a["stat"]["ego"], 54);
    assert_eq!(
        a["trait_values"],
        json!({"0":-50,"1":50,"2":0,"3":40,"4":95})
    );
    assert_eq!(
        a["champion_proficiency"]["one"],
        json!({"value":1000,"floor":560,"sentinel":[1,2]})
    );
    assert_eq!(a["champion_proficiency"]["two"]["value"], 327);
    assert_eq!(a["champion_proficiency"]["three"]["value"], 50);
    assert!(!f.with_context(|ctx| e.assist.after(ctx)).unwrap());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert_eq!(p.counts, [1, 2, 1, 1, 1, 0, 0]);
    let p = send(&mut f, &mut e, Command::Stop(p.ticket)).unwrap();
    assert!(p.undo);
    let done = send(&mut f, &mut e, Command::Undo(p.ticket)).unwrap();
    assert!(!done.undo);
    assert_eq!(f.athletes[&1], host);
    assert_eq!(f.athletes[&2], other)
}
#[test]
fn stale_player_and_contract_stop_without_changing_a_new_signing() {
    for key in [
        "name",
        "contract",
        "past_contracts",
        "retirement",
        "id",
        "became_staff_id",
        "academy_of",
        "age",
    ] {
        let mut f = setup();
        let mut e = EditorState::default();
        begin(&mut f, &mut e, all());
        let changed = step(&mut f, &mut e, |v| {
            v["training_exp"]["last_hit"] = json!(120);
            v[key] = json!(12)
        })
        .unwrap();
        assert!(!changed && !e.assist.running());
        assert_eq!(f.write_attempts, 0, "{key}")
    }
}
#[test]
fn skip_set_changes_debt_caps_unknown_traits_and_unrelated_fields() {
    let mut f = setup();
    let mut e = EditorState::default();
    begin(&mut f, &mut e, all());
    assert!(!step(&mut f, &mut e, |v| {
        v["season_statistics"] = json!([1]);
        v["training_exp"]["last_hit"] = json!(130);
        v["training_exp"]["mental"] = json!(30);
        v["trait_values"]["0"] = json!(55);
        v["trait_values"]["4"] = json!(100);
        v["trait_values"]["7"] = json!(7);
        v["champion_proficiency"]["one"]["floor"] = json!(400);
        v["champion_proficiency"]["one"]["value"] = json!(990);
        v["champion_proficiency"]["two"]["value"] = json!(299)
    })
    .unwrap());
    assert_eq!(f.write_attempts, 0);
    assert!(!step(&mut f, &mut e, |v| {
        v["training_exp"]["last_hit"] = json!(160);
        v["stat"]["last_hit"] = json!(73)
    })
    .unwrap());
}
#[test]
fn ordinary_end_rolls_exactly_once_per_year_and_manual_undo_is_bound() {
    let mut f = setup();
    let mut e = EditorState::default();
    let o = Options {
        extend: true,
        ..Options::default()
    };
    let p = begin(&mut f, &mut e, o);
    assert!(p.running.is_some());
    assert_eq!(p.until.as_deref(), Some("2029-12-31T23:59:59"));
    assert!(!step(&mut f, &mut e, |_| {}).unwrap());
    assert!(step(&mut f, &mut e, |v| v["age"] = json!(28)).unwrap());
    assert!(!step(&mut f, &mut e, |_| {}).unwrap());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert_eq!(p.until.as_deref(), Some("2030-12-31T23:59:59"));
    assert_eq!(p.counts[5], 2);
    let p = send(&mut f, &mut e, Command::Stop(p.ticket)).unwrap();
    let a = f.athletes.get_mut(&1).unwrap();
    a["contract"]["InContract"]["weekly_salary"] = json!(99);
    assert!(send(&mut f, &mut e, Command::Undo(p.ticket)).is_err());
    assert_eq!(f.write_attempts, 2)
}
#[test]
fn reject_unclear_loans_offers_incentives_and_expiring_decisions() {
    for key in [
        "loan",
        "academy",
        "incentives",
        "transfer_requests",
        "recruit_requests",
        "end_date",
        "weekly_salary",
    ] {
        let mut f = setup();
        let mut e = EditorState::default();
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"][key] = json!([12]);
        let p = send(&mut f, &mut e, Command::Read).unwrap();
        assert!(p.later.is_none());
        assert!(send(
            &mut f,
            &mut e,
            Command::Review(
                p.ticket,
                Options {
                    extend: true,
                    ..Options::default()
                }
            )
        )
        .is_err());
        assert_eq!(f.write_attempts, 0)
    }
}
#[test]
fn announced_year_postponement_is_once_and_does_not_reactivate_retirees() {
    let mut f = setup();
    let mut e = EditorState::default();
    let o = Options {
        delay: true,
        ..Options::default()
    };
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(send(&mut f, &mut e, Command::Review(p.ticket, o)).is_err());
    f.athletes.get_mut(&1).unwrap()["retirement"] = json!({"Decided":{"retire_after_year":2028}});
    let original = f.athletes[&1].clone();
    let p = begin(&mut f, &mut e, o);
    assert_eq!(p.decision, Some(2029));
    assert!(p.running.is_none() && p.undo);
    send(&mut f, &mut e, Command::Undo(p.ticket)).unwrap();
    assert_eq!(f.athletes[&1], original);
    f.athletes.get_mut(&1).unwrap()["retirement"] = json!("Retired");
    assert!(send(&mut f, &mut e, Command::Read).is_err());
}
#[test]
fn host_rejection_even_after_mutation_restores_input_and_pauses() {
    for after in [true, false] {
        let mut f = setup();
        let mut e = EditorState::default();
        begin(&mut f, &mut e, all());
        if after {
            f.reject_after_write = Some(1)
        } else {
            f.reject_writes_to = Some(1)
        }
        let r = step(&mut f, &mut e, |v| {
            v["training_exp"]["last_hit"] = json!(110)
        });
        assert!(r.is_err() && !e.assist.running());
        assert_eq!(f.athletes[&1]["training_exp"]["last_hit"], 110)
    }
}
#[test]
fn alumni_require_reciprocal_retired_ids_even_for_identical_names() {
    let mut f = setup();
    let mut e = EditorState::default();
    f.athletes.insert(
        12,
        json!({"id":12,"name":"Same","retirement":"Retired","became_staff_id":2}),
    );
    f.staff
        .insert(2, json!({"id":2,"name":"Same","former_athlete_id":12}));
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert_eq!(p.alumni.len(), 1);
    assert_eq!(p.alumni[0].player, 12);
    f.staff.get_mut(&2).unwrap()["former_athlete_id"] = json!(1);
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(p.alumni.is_empty())
}

#[test]
fn owner_and_lockout_are_rechecked_even_on_the_same_player() {
    let mut f = setup();
    let mut e = EditorState::default();
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    let review = send(&mut f, &mut e, Command::Review(p.ticket, all())).unwrap();
    assert!(f
        .with_context(|ctx| e.handle_owned(
            ctx,
            Request::Support(1, Command::Start(review.ticket)),
            Some(8)
        ))
        .is_err());
    begin(&mut f, &mut e, all());
    e.assist.lock_after_failure();
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(p.blocked && p.alert && !p.available && !p.undo && p.running.is_none());
    assert!(send(&mut f, &mut e, Command::Review(p.ticket, all())).is_err());
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn negative_traits_and_contract_undo_show_actual_inputs_and_outputs() {
    let mut f = setup();
    let mut e = EditorState::default();
    let p = begin(
        &mut f,
        &mut e,
        Options {
            extend: true,
            trait_gain: true,
            ..Options::default()
        },
    );
    assert_eq!(p.last[0].1, "2028-12-31");
    assert_eq!(p.last[0].2, "2029-12-31");
    step(&mut f, &mut e, |d| d["trait_values"]["0"] = json!(-40)).unwrap();
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert_eq!(p.last[0].1, "-40");
    assert_eq!(p.last[0].2, "-48");
}

#[test]
fn support_same_age_restart_cannot_stack_a_grant_and_undo_releases_it() {
    for extend in [true, false] {
        let mut f = setup();
        if !extend {
            f.athletes.get_mut(&1).unwrap()["retirement"] =
                json!({"Decided":{"retire_after_year":2027}});
        }
        let mut e = EditorState::default();
        let opt = Options {
            extend,
            delay: !extend,
            ..Default::default()
        };
        let start = begin(&mut f, &mut e, opt);
        let after = if extend {
            send(&mut f, &mut e, Command::Stop(start.ticket)).unwrap()
        } else {
            start
        };
        assert!(after.undo && after.later.is_none() && !after.delay_available);
        assert!(send(&mut f, &mut e, Command::Review(after.ticket, opt)).is_err());
        assert_eq!(f.write_attempts, 1);
        let check = send(&mut f, &mut e, Command::Read).unwrap();
        send(&mut f, &mut e, Command::Undo(check.ticket)).unwrap();
        begin(&mut f, &mut e, opt);
        assert_eq!(f.write_attempts, 3);
    }
}
#[test]
fn support_cross_career_same_document_and_duplicate_start_are_not_authorized() {
    let mut f = setup();
    let mut old = EditorState::default();
    let mut e = EditorState::default();
    let opt = Options {
        extend: true,
        ..Default::default()
    };
    let p = send(&mut f, &mut old, Command::Read).unwrap();
    let first = send(&mut f, &mut old, Command::Review(p.ticket, opt)).unwrap();
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    let fresh = send(&mut f, &mut e, Command::Review(p.ticket, opt)).unwrap();
    assert_ne!(first.ticket, fresh.ticket);
    assert!(send(&mut f, &mut e, Command::Start(first.ticket)).is_err());
    assert_eq!(f.write_attempts, 0);
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    let ticket = send(&mut f, &mut e, Command::Review(p.ticket, opt))
        .unwrap()
        .ticket;
    send(&mut f, &mut e, Command::Start(ticket)).unwrap();
    assert!(send(&mut f, &mut e, Command::Start(ticket)).is_err());
    assert_eq!(f.write_attempts, 1);
}
#[test]
fn support_rollback_refusal_blocks_later_writes_and_preserves_unrelated_drift() {
    let mut f = setup();
    let mut e = EditorState::default();
    let opt = Options {
        extend: true,
        ..Default::default()
    };
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    let t = send(&mut f, &mut e, Command::Review(p.ticket, opt))
        .unwrap()
        .ticket;
    f.block_restoring = Some((1, json!("2028-12-31T23:59:59")));
    f.drift_on_write = Some((1, 1, json!(903)));
    assert_eq!(
        send(&mut f, &mut e, Command::Start(t)).unwrap_err(),
        "rollback_failed_restore_backup"
    );
    assert_eq!(
        f.athletes[&1]["contract"]["InContract"]["transfer_fee"],
        903
    );
    let panel = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(panel.blocked && panel.alert && !panel.available && !panel.undo);
    assert!(send(&mut f, &mut e, Command::Review(panel.ticket, opt)).is_err());
}
#[test]
fn support_xp_bonus_must_stay_below_the_band_boundary() {
    for (rating, new, expected) in [
        (0, 110, 110),
        (4, 109, 123),
        (5, 153, 153),
        (17, 318, 318),
        (17, 317, 539),
        (99, 109, 123),
        (100, 109, 109),
    ] {
        let mut f = setup();
        let mut e = EditorState::default();
        f.athletes.get_mut(&1).unwrap()["stat"]["last_hit"] = json!(rating);
        begin(&mut f, &mut e, all());
        step(&mut f, &mut e, |a| {
            a["training_exp"]["last_hit"] = json!(new)
        })
        .unwrap();
        assert_eq!(
            f.athletes[&1]["training_exp"]["last_hit"], expected,
            "rating {rating}"
        );
    }
}
#[test]
fn support_loans_unknown_status_offers_and_bad_dates_block_lifecycle_actions() {
    for i in 0..8 {
        let mut f = setup();
        let mut e = EditorState::default();
        let a = f.athletes.get_mut(&1).unwrap();
        a["retirement"] = json!({"Decided":{"retire_after_year":2028}});
        match i {
            0 => a["on_loan"] = json!(true),
            1 => a["past_contracts"] = json!([{"loan":true}]),
            2 => a["contract"]["InContract"]["recruit_requests"] = json!([{"kind":"Resign"}]),
            3 => a["retirement"]["Decided"]["unknown"] = json!(42),
            4 => a["contract"]["InContract"]["end_date"] = json!("2022-02-29"),
            5 => a["contract"]["InContract"]["transfer_requests"] = json!([1]),
            6 => a["contract"]["InContract"]["incentives"] = json!([1]),
            _ => a["contract"]["InContract"]["end_date"] = json!("2025-12-31"),
        }
        let p = send(&mut f, &mut e, Command::Read).unwrap();
        assert!(!p.delay_available);
        assert!(send(
            &mut f,
            &mut e,
            Command::Review(
                p.ticket,
                Options {
                    delay: true,
                    ..Default::default()
                }
            )
        )
        .is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn support_stops_on_mid_tick_offer_even_with_positive_xp() {
    let mut f = setup();
    let mut e = EditorState::default();
    begin(&mut f, &mut e, all());
    assert!(!step(&mut f, &mut e, |d| {
        d["contract"]["InContract"]["transfer_requests"] =
            json!([{"last_date":"2026-01-01T13:40:00"}]);
        d["training_exp"]["last_hit"] = json!(126);
    })
    .unwrap());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(p.alert && p.running.is_none() && !p.undo);
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn support_rechecks_club_identity_and_skips_a_mismatched_employer() {
    let mut f = setup();
    let mut e = EditorState::default();
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    let t = send(&mut f, &mut e, Command::Review(p.ticket, all()))
        .unwrap()
        .ticket;
    f.team["id"] = json!(99);
    assert!(send(&mut f, &mut e, Command::Start(t)).is_err());
    assert!(!send(&mut f, &mut e, Command::Read).unwrap().available);
    f.team["id"] = json!(7);
    begin(&mut f, &mut e, all());
    f.team["id"] = Value::Null;
    assert!(!step(&mut f, &mut e, |a| a["training_exp"]["last_hit"] =
        json!(100))
    .unwrap());
    assert!(!e.assist.running());
    assert_eq!(f.write_attempts, 0);
}

fn one_year() -> Options {
    Options {
        one_year: true,
        ..Options::default()
    }
}
#[test]
fn p57b_once_is_finite_and_reversible_without_a_background_watch() {
    let (mut f, mut e) = (setup(), EditorState::default());
    let was = f.athletes[&1].clone();
    let p = begin(&mut f, &mut e, one_year());
    assert!(p.running.is_none() && p.undo && p.later.is_none());
    assert_eq!(p.counts, [0, 0, 0, 0, 0, 1, 0]);
    assert_eq!(p.until.as_deref(), Some("2029-12-31T23:59:59"));
    assert!(send(
        &mut f,
        &mut e,
        Command::Review(
            p.ticket,
            Options {
                extend: true,
                ..Default::default()
            }
        )
    )
    .is_err());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(send(&mut f, &mut e, Command::Undo(p.ticket))
        .unwrap()
        .later
        .is_some());
    assert_eq!(was, f.athletes[&1]);
    begin(&mut f, &mut e, one_year());
    assert!(!step(&mut f, &mut e, |x| x["age"] = json!(28)).unwrap());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert!(!p.undo);
    assert_eq!(p.until.as_deref(), Some("2029-12-31T23:59:59"));
}
#[test]
fn p57b_one_year_with_skills_cannot_recur_at_rollover() {
    let (mut f, mut e) = (setup(), EditorState::default());
    let p = begin(
        &mut f,
        &mut e,
        Options {
            trait_gain: true,
            ..one_year()
        },
    );
    assert!(p.running.is_some());
    assert!(step(&mut f, &mut e, |x| {
        x["age"] = json!(28);
        x["trait_values"]["1"] = json!(43)
    })
    .unwrap());
    let p = send(&mut f, &mut e, Command::Read).unwrap();
    assert_eq!(p.counts, [0, 1, 0, 0, 0, 1, 0]);
    assert_eq!(f.athletes[&1]["trait_values"]["1"], 46);
    let p = send(&mut f, &mut e, Command::Stop(p.ticket)).unwrap();
    let p = send(&mut f, &mut e, Command::Undo(p.ticket)).unwrap();
    assert_eq!(p.until.as_deref(), Some("2029-12-31T23:59:59"));
    assert_eq!(f.athletes[&1]["trait_values"]["1"], 43);
    assert!(p.later.is_none());
}
#[test]
fn p57b_modes_are_exclusive_and_legacy_requests_cannot_be_misread() {
    let mut o = Options::default();
    o.toggle(5);
    assert_eq!(o, one_year());
    o.toggle(7);
    assert!(o.extend && !o.one_year);
    o.toggle(5);
    assert_eq!(o, one_year());
    o.toggle(5);
    assert!(!o.enabled());
    o.toggle(7);
    o.toggle(7);
    assert!(!o.enabled());
    let mut old = json!(Options {
        extend: true,
        ..Default::default()
    });
    old.as_object_mut().unwrap().remove("one_year");
    assert!(serde_json::from_value::<Options>(old).unwrap().extend);
    let (mut f, mut e) = (setup(), EditorState::default());
    for invalid in [
        Options {
            extend: true,
            ..one_year()
        },
        Options {
            delay: true,
            ..one_year()
        },
    ] {
        let r = send(&mut f, &mut e, Command::Read).unwrap();
        assert!(send(&mut f, &mut e, Command::Review(r.ticket, invalid)).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
fn possible_loan(f: &mut Fixture) {
    let r = f.athletes.get_mut(&1).unwrap();
    r["contract"]["InContract"]["start_date"] = json!("2026-06-25T14:40:00");
    r["past_contracts"] = json!([{"team_id":3,"academy":false,"loan":false,"start_date":"2026-01-01T00:00:00","end_date":"2026-06-25T14:40:00","weekly_salary":11.25,"transfer_fee":75.0}]);
}
#[test]
fn p57b_an_ordinary_looking_loan_is_not_a_date_edit_target() {
    for case in 0..6 {
        let (mut f, mut e) = (setup(), EditorState::default());
        possible_loan(&mut f);
        let v = f.athletes.get_mut(&1).unwrap();
        match case {
            0 => {}
            1 => v["contract"]["InContract"]["weekly_salary"] = json!(42.5),
            2 => v["contract"]["InContract"]["transfer_fee"] = json!(300000000.0),
            3 => v["past_contracts"][0]["end_date"] = json!("2026-07-01T00:00:00"),
            4 => v["past_contracts"][0]["loan"] = json!(true),
            _ => v["retirement"] = json!({"Decided":{"retire_after_year":2028}}),
        }
        let was = v.clone();
        for o in [
            one_year(),
            Options {
                extend: true,
                ..Default::default()
            },
            Options {
                delay: true,
                ..Default::default()
            },
        ] {
            let r = send(&mut f, &mut e, Command::Read).unwrap();
            assert!(r.available && r.uncertain_dates && r.later.is_none() && !r.delay_available);
            assert!(send(&mut f, &mut e, Command::Review(r.ticket, o)).is_err());
        }
        assert_eq!(f.write_attempts, 0);
        assert_eq!(was, f.athletes[&1]);
    }
}
#[test]
fn p57b_genuine_gap_or_paid_move_with_a_changed_salary_is_distinct() {
    for case in 0..3 {
        let (mut f, mut e) = (setup(), EditorState::default());
        possible_loan(&mut f);
        let r = f.athletes.get_mut(&1).unwrap();
        match case {
            0 => r["past_contracts"][0]["team_id"] = json!(7),
            1 => r["past_contracts"][0]["end_date"] = json!("2026-06-23T14:40:00"),
            _ => {
                r["contract"]["InContract"]["transfer_fee"] = json!(32.0);
                r["contract"]["InContract"]["weekly_salary"] = json!(45.0);
            }
        }
        assert!(begin(&mut f, &mut e, one_year()).undo);
    }
}
#[test]
fn p57b_review_rechecks_date_conflicts_and_does_not_consume_the_grant() {
    for event in 0..5 {
        let (mut f, mut e) = (setup(), EditorState::default());
        let before = f.athletes[&1].clone();
        let r = send(&mut f, &mut e, Command::Read).unwrap();
        let check = send(&mut f, &mut e, Command::Review(r.ticket, one_year())).unwrap();
        let c = &mut f.athletes.get_mut(&1).unwrap()["contract"]["InContract"];
        match event {
            0 => c["recruit_requests"] = json!([{"kind":"Resign"}]),
            1 => c["transfer_requests"] = json!([{}]),
            2 => c["incentives"] = json!([{"due":1}]),
            3 => c["weekly_salary"] = json!(13.0),
            _ => possible_loan(&mut f),
        }
        assert!(send(&mut f, &mut e, Command::Start(check.ticket)).is_err());
        assert_eq!(f.write_attempts, 0);
        f.athletes.insert(1, before);
        assert!(begin(&mut f, &mut e, one_year()).undo);
    }
}

#[test]
fn advance_expires_an_armed_start_and_preserves_stop() {
    let mut f = setup();
    let mut e = EditorState::default();
    let r = send(&mut f, &mut e, Command::Read).unwrap();
    let p = send(&mut f, &mut e, Command::Review(r.ticket, all())).unwrap();
    e.time_advanced();
    assert!(send(&mut f, &mut e, Command::Start(p.ticket)).is_err());
    assert_eq!(f.write_attempts, 0);
    begin(&mut f, &mut e, all());
    let r = send(&mut f, &mut e, Command::Read).unwrap();
    e.time_advanced();
    send(&mut f, &mut e, Command::Stop(r.ticket)).unwrap();
    assert!(!e.assist.running());
}
