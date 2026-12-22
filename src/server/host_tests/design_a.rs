use super::*;

fn fixture() -> Fixture {
    let mut f = Fixture::with_full_attributes();
    let p = f.athletes.get_mut(&1).unwrap();
    p["trait_values"] = json!({"0":37,"1":0,"4":99,"76":13});
    p["stat"]["mid"] = json!(52);
    p["stat"]["support"] = json!(0);
    p["stat"]["jungle"] = json!(60);
    p["stat"]["bottom"] = json!(0);
    p["hidden"] = json!({"potential":75,"condition_period":19,"stamina_recovery_min":10,"stamina_recovery_max":40});
    p["management"] = json!({"fan_count":190000,"stress":12});
    for i in 0..33 {
        p["champion_proficiency"][format!("c{i:02}")] =
            json!({"value":791,"floor":390,"unknown":12});
    }
    f
}
fn field(key: &str, b: i64, a: i64) -> Edit {
    Edit {
        kind: RecordKind::Athlete,
        id: 1,
        key: key.into(),
        before: json!(b),
        after: json!(a),
    }
}
fn draft(f: &Fixture, edits: Vec<Edit>) -> Request {
    let floors = edits
        .iter()
        .filter_map(|e| {
            e.key
                .strip_prefix("mastery.")
                .map(|k| (k.to_owned(), Some(390)))
        })
        .collect();
    Request::RosterDraft {
        player: 1,
        club: Some(7),
        agreement: f.athletes[&1]["contract"].clone(),
        edits,
        floors,
    }
}
fn start(st: &mut EditorState, f: &mut Fixture, edits: Vec<Edit>) -> (u64, Vec<Edit>) {
    let req = draft(f, edits);
    let Response::RosterReview {
        token,
        page: 0,
        edits,
        ..
    } = issue(st, f, req).unwrap()
    else {
        panic!()
    };
    (token, edits)
}
fn undo(st: &mut EditorState, f: &mut Fixture, token: u64) {
    assert!(issue(st, f, Request::RosterUndo { player: 2, token }).is_err());
    assert!(issue(
        st,
        f,
        Request::RosterUndo {
            player: 1,
            token: token + 1
        }
    )
    .is_err());
    issue(st, f, Request::RosterUndo { player: 1, token }).unwrap();
    assert!(issue(st, f, Request::RosterUndo { player: 1, token }).is_err());
}
#[test]
fn corrected_trait_inverse_preserves_absence_explicit_zero_and_unknowns() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let before = f.athletes.clone();
    let (token, _) = start(
        &mut st,
        &mut f,
        vec![
            field("trait.aggressive_play", 37, -50),
            field("trait.fight_join", 0, 50),
            field("trait.jungle_invade", 0, 51),
        ],
    );
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(
        f.athletes[&1]["trait_values"],
        json!({"0":-50,"1":50,"3":51,"4":99,"76":13})
    );
    undo(&mut st, &mut f, token);
    assert_eq!(before, f.athletes);
}
#[test]
fn legacy_failed_second_write_restores_explicit_zero() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let before = f.athletes.clone();
    let token = preview(
        &mut st,
        &mut f,
        vec![field("trait.fight_join", 0, 50), stat_edit(2, 60, 67)],
    );
    f.reject_writes_to = Some(2);
    assert_eq!(
        issue(&mut st, &mut f, Request::Apply { token }).unwrap_err(),
        "game_rejected_edit"
    );
    assert_eq!(before, f.athletes);
}
#[test]
fn only_one_verified_group_on_one_player_can_enter_roster_review() {
    let mut f = fixture();
    let mut st = EditorState::default();
    for edits in [
        vec![
            field("trait.aggressive_play", 37, 38),
            field("trait.defensive_play", -37, -38),
        ],
        vec![field("trait.lane_ambush", 99, 0)],
        vec![field("hidden.potential", 75, 0)],
        vec![field("age", 25, 26)],
        vec![stat_edit(2, 60, 61)],
        vec![field("position.support", 0, 50)],
        vec![field("hidden.stamina_recovery_min", 10, 50)],
        vec![field("management.fan_count", 190000, 2147483648)],
        vec![
            field("hidden.potential", 75, 76),
            field("position.mid", 52, 51),
        ],
        vec![field("mastery.c00", 791, 389)],
        vec![field("mastery.c00", 791, 1001)],
        vec![field("hidden.condition_period", 19, 0)],
    ] {
        let req = draft(&f, edits);
        assert!(issue(&mut st, &mut f, req).is_err());
        assert!(st.preview.is_none());
    }
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn agreement_changes_even_inside_the_same_club_reject_each_stage() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let wage = |f: &mut Fixture, n| {
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(n)
    };
    let edits = vec![field("management.fan_count", 190000, 1000000)];
    let req = draft(&f, edits.clone());
    wage(&mut f, 12);
    assert!(issue(&mut st, &mut f, req).is_err());
    let (token, _) = start(&mut st, &mut f, edits.clone());
    wage(&mut f, 13);
    assert!(issue(&mut st, &mut f, Request::Apply { token }).is_err());
    let (token, _) = start(&mut st, &mut f, edits);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    wage(&mut f, 14);
    assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
    assert_eq!(f.athletes[&1]["management"]["fan_count"], 1000000);
}
#[test]
fn range_expansion_precedes_tightening_and_removal_precedes_addition() {
    let mut f = fixture();
    let mut st = EditorState::default();
    for (edits, first) in [
        (
            vec![
                field("position.support", 0, 75),
                field("position.mid", 52, 0),
            ],
            "position.mid",
        ),
        (
            vec![
                field("hidden.stamina_recovery_min", 10, 50),
                field("hidden.stamina_recovery_max", 40, 60),
                field("management.fan_count", 190000, 2147483647),
            ],
            "hidden.stamina_recovery_max",
        ),
    ] {
        let before = f.athletes.clone();
        let (token, ordered) = start(&mut st, &mut f, edits);
        assert_eq!(ordered[0].key, first);
        issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        assert_ne!(before, f.athletes);
        undo(&mut st, &mut f, token);
        assert_eq!(before, f.athletes);
    }
}
#[test]
fn mastery_review_requires_matching_floors_and_exact_page_bounds() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let before = f.athletes.clone();
    let edits: Vec<_> = (0..17)
        .map(|i| field(&format!("mastery.c{i:02}"), 791, 799))
        .collect();
    let (token, first) = start(&mut st, &mut f, edits.clone());
    assert_eq!(first, edits[..16]);
    assert!(issue(
        &mut st,
        &mut f,
        Request::RosterPage {
            token: token + 1,
            page: 1
        }
    )
    .is_err());
    assert!(issue(&mut st, &mut f, Request::RosterPage { token, page: 2 }).is_err());
    let Response::RosterReview {
        edits: last,
        total: 17,
        page: 1,
        ..
    } = issue(&mut st, &mut f, Request::RosterPage { token, page: 1 }).unwrap()
    else {
        panic!()
    };
    assert_eq!(last, edits[16..]);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    let map = &f.athletes[&1]["champion_proficiency"];
    assert_eq!(map["c16"], json!({"value":799,"floor":390,"unknown":12}));
    assert_eq!(map["c17"], before[&1]["champion_proficiency"]["c17"]);
    undo(&mut st, &mut f, token);
    assert_eq!(before, f.athletes);
    let (token, _) = start(&mut st, &mut f, edits);
    issue(&mut st, &mut f, Request::RosterPage { token, page: 1 }).unwrap();
    f.athletes.get_mut(&1).unwrap()["champion_proficiency"]["c00"]["floor"] = json!(400);
    assert_eq!(
        issue(&mut st, &mut f, Request::Apply { token }).unwrap_err(),
        "stale_preview"
    );
}

#[test]
fn a_partial_or_skipped_roster_review_cannot_be_applied() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let (token, _) = start(
        &mut st,
        &mut f,
        (0..33)
            .map(|i| field(&format!("mastery.c{i:02}"), 791, 800))
            .collect(),
    );
    assert!(issue(&mut st, &mut f, Request::RosterPage { token, page: 2 }).is_err());
    assert!(issue(&mut st, &mut f, Request::RosterPage { token, page: 0 }).is_err());
    assert_eq!(
        issue(&mut st, &mut f, Request::Apply { token }).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.write_attempts, 0);
}

fn term(key: &str, before: Value, after: Value) -> Edit {
    Edit {
        key: format!("contract.{key}"),
        before,
        after,
        ..field("", 0, 1)
    }
}
#[test]
fn signed_wage_undo_requires_exact_post_write_contract_and_preserves_precision() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let salary = json!(3965105.305188762);
    let c = &mut f.athletes.get_mut(&1).unwrap()["contract"]["InContract"];
    c["weekly_salary"] = salary.clone();
    c["incentives"] = json!([{"Other":{"amount":5}}]);
    let original = f.athletes.clone();
    let (token, changes) = start(
        &mut st,
        &mut f,
        vec![term("weekly_salary", salary.clone(), json!(240.25))],
    );
    assert_eq!(changes[0].before, salary);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(f.wage(1), &json!(240.25));
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["transfer_fee"] = json!(875);
    assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
    assert_eq!(f.wage(1), &json!(240.25));
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["transfer_fee"] = json!(125);
    undo(&mut st, &mut f, token);
    assert_eq!(f.athletes, original);
}

fn contract_fixture() -> Fixture {
    let mut f = transfer_fixture();
    let c = &mut f.athletes.get_mut(&1).unwrap()["contract"]["InContract"];
    c["weekly_salary"] = json!(18710699.487178538);
    c["start_date"] = json!("2026-01-01T00:00:00");
    c["end_date"] = json!("2028-12-31T11:45:30");
    c["incentives"] = json!([{"Other":{"amount":25.37}}]);
    f
}
#[test]
fn grouped_terms_shift_a_date_range_reversibly_in_one_write() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let original = f.athletes.clone();
    let (token, e) = start(
        &mut st,
        &mut f,
        vec![
            term(
                "start_date",
                json!("2026-01-01T00:00:00"),
                json!("2029-03-20"),
            ),
            term(
                "end_date",
                json!("2028-12-31T11:45:30"),
                json!("2030-01-01"),
            ),
            term("weekly_salary", json!(18710699.487178538), json!(0.0)),
            term("transfer_fee", json!(125), json!(321)),
        ],
    );
    assert_eq!(e[1].after, "2030-01-01T11:45:30");
    assert_eq!(f.write_attempts, 0);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(f.write_attempts, 1);
    assert_eq!(*f.wage(1), json!(0.0));
    undo(&mut st, &mut f, token);
    assert_eq!(f.write_attempts, 2);
    assert_eq!(original, f.athletes);
    assert!(f.transfers.is_empty());
}
#[test]
fn reject_unavailable_terms_mixed_sections_invalid_ranges_and_duplicates() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let fee = term("transfer_fee", json!(125), json!(500));
    for edits in [
        vec![term("annual_salary", json!(173.0), json!(540.0))],
        vec![term("squad_status", json!("General"), json!("Core"))],
        vec![term("match_bonus", Value::Null, json!(500))],
        vec![term(
            "end_date",
            json!("2028-12-31T11:45:30"),
            json!("2025-01-01"),
        )],
        vec![term(
            "start_date",
            json!("2026-01-01T00:00:00"),
            json!("2026-02-29"),
        )],
        vec![fee.clone(), fee.clone()],
        vec![fee, field("stat.last_hit", 40, 70)],
    ] {
        let r = draft(&f, edits);
        assert!(issue(&mut st, &mut f, r).is_err());
    }
    assert_eq!(f.write_attempts, 0);
}
fn buy() -> MovePlan {
    MovePlan {
        player: 1,
        source: Some(7),
        destination: Some((8, "Buyer".into())),
        fee: 125.25,
    }
}
fn quote_move(
    f: &mut Fixture,
    st: &mut EditorState,
    plan: MovePlan,
) -> Result<(u64, Vec<Change>), String> {
    let agreement = f.athletes[&1]["contract"].clone();
    let Response::RosterQuote {
        plan: echo,
        token,
        changes,
        ..
    } = issue(
        st,
        f,
        Request::RosterMove {
            plan: plan.clone(),
            agreement,
        },
    )?
    else {
        panic!()
    };
    assert_eq!(plan, echo);
    Ok((token, changes))
}
#[test]
fn paid_review_requires_the_same_plan_and_specific_confirmation_exactly_once() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let (token, c) = quote_move(&mut f, &mut st, buy()).unwrap();
    assert_eq!(c.len(), 6);
    assert_eq!(c[1].label, "release_lineup");
    assert_eq!(c[2].after, json!(-125.25));
    assert!(issue(&mut st, &mut f, Request::Apply { token }).is_err());
    for plan in [
        MovePlan { fee: 0., ..buy() },
        MovePlan { player: 2, ..buy() },
        MovePlan {
            destination: None,
            ..buy()
        },
    ] {
        assert!(issue(&mut st, &mut f, Request::ConfirmMove { token, plan }).is_err());
    }
    assert_eq!(f.write_attempts, 0);
    let confirm = || Request::ConfirmMove { token, plan: buy() };
    issue(&mut st, &mut f, confirm()).unwrap();
    assert!(issue(&mut st, &mut f, confirm()).is_err());
    assert_eq!(f.transfers, vec![(1, 8, 125.25)]);
    assert_eq!(f.team["last_starting"], json!([null, 2, 9, 3, 0]));
    assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
}
#[test]
fn changes_to_club_wage_policy_contract_or_lineup_stop_a_reviewed_move() {
    for i in 0..4 {
        let mut f = contract_fixture();
        let mut st = EditorState::default();
        let (token, _) = quote_move(&mut f, &mut st, buy()).unwrap();
        match i {
            0 => f.destination.as_mut().unwrap()["name"] = json!("Renamed"),
            1 => {
                st.signing_policy = Some(SigningPolicy {
                    min: None,
                    max: Some(10),
                })
            }
            2 => {
                f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] =
                    json!(51.0)
            }
            _ => f.team["last_starting"][1] = json!(10),
        }
        assert!(issue(&mut st, &mut f, Request::ConfirmMove { token, plan: buy() }).is_err());
        assert_eq!(f.write_attempts, 0);
        assert!(f.transfers.is_empty());
    }
}
#[test]
fn new_move_flow_preserves_native_news_and_release_offer_gates() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let original = f.athletes[&1]["contract"].clone();
    for (state, error) in [
        ("Waiting", "offer_reply_in_news"),
        ("PendingFinalApproval", "offer_final_approval"),
    ] {
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["recruit_requests"] =
            json!([{"team_id":8,"phase":[{"is_ask":true,"is_draft":false,"state":state}]}]);
        assert_eq!(quote_move(&mut f, &mut st, buy()).unwrap_err(), error);
        assert_eq!(
            quote_move(
                &mut f,
                &mut st,
                MovePlan {
                    destination: None,
                    fee: 0.,
                    ..buy()
                }
            )
            .unwrap_err(),
            "release_pending_offers"
        );
        assert_eq!(
            issue(
                &mut st,
                &mut f,
                Request::RosterMove {
                    plan: buy(),
                    agreement: original.clone()
                }
            )
            .unwrap_err(),
            "stale_preview"
        );
    }
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn release_clears_previous_undo_and_free_agent_signing_forbids_fees() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let (old, _) = start(
        &mut st,
        &mut f,
        vec![term("transfer_fee", json!(125), json!(200))],
    );
    issue(&mut st, &mut f, Request::Apply { token: old }).unwrap();
    let release = MovePlan {
        destination: None,
        fee: 0.,
        ..buy()
    };
    let (token, c) = quote_move(&mut f, &mut st, release.clone()).unwrap();
    assert_eq!(c[0].after, "FreeAgent");
    issue(
        &mut st,
        &mut f,
        Request::ConfirmMove {
            token,
            plan: release,
        },
    )
    .unwrap();
    assert!(st.undo.is_none());
    assert!(quote_move(
        &mut f,
        &mut st,
        MovePlan {
            source: None,
            ..buy()
        }
    )
    .is_err());
    let plan = MovePlan {
        source: None,
        fee: 0.,
        ..buy()
    };
    let (token, c) = quote_move(&mut f, &mut st, plan.clone()).unwrap();
    assert_eq!(c[1].label, "transfer_fair_salary");
    issue(&mut st, &mut f, Request::ConfirmMove { token, plan }).unwrap();
    assert_eq!(f.transfers, vec![(1, 8, 0.)]);
}

fn clauses(f: &Fixture, edits: Vec<Edit>) -> Request {
    Request::RosterClauses {
        fixture: None,
        player: 1,
        club: 7,
        agreement: f.athletes[&1]["contract"].clone(),
        edits,
    }
}
#[test]
fn clause_removal_restores_order_and_rejects_later_changes() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] = json!([{"OnWin":{"bonus":971.625}},{"Other":{"x":42}},{"OnLeagueRank":{"rank":3,"bonus":8.0}}]);
    let original = f.athletes.clone();
    let req = clauses(
        &f,
        vec![
            term("win_bonus", json!(971.625), Value::Null),
            term("league_rank", json!(3), json!(9)),
            term("pog_bonus", Value::Null, json!(2.375)),
        ],
    );
    let Response::RosterReview { token, edits, .. } = issue(&mut st, &mut f, req).unwrap() else {
        panic!()
    };
    assert_eq!(edits.len(), 3);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(
        f.athletes[&1]["contract"]["InContract"]["incentives"],
        json!([{"Other":{"x":42}},{"OnLeagueRank":{"rank":9,"bonus":8.0}},{"OnPog":{"bonus":2.375}}])
    );
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"][0]["Other"]["x"] =
        json!(43);
    assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"][0]["Other"]["x"] =
        json!(42);
    undo(&mut st, &mut f, token);
    assert_eq!(f.athletes, original);
}
#[test]
fn squad_role_is_an_independent_reversible_change() {
    let mut f = contract_fixture();
    f.athletes.get_mut(&1).unwrap()["squad_status"] = json!("General");
    let mut st = EditorState::default();
    let original = f.athletes.clone();
    let status = term("squad_status", json!("General"), json!("Sub"));
    for edits in [
        vec![status.clone(), term("win_bonus", Value::Null, json!(1.0))],
        vec![term("squad_status", json!("General"), json!("Other"))],
        vec![term("league_rank", Value::Null, json!(8))],
        vec![term("transfer_fee", json!(125), json!(25))],
    ] {
        let req = clauses(&f, edits);
        assert!(issue(&mut st, &mut f, req).is_err());
    }
    let req = clauses(&f, vec![status]);
    let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else {
        panic!()
    };
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(f.athletes[&1]["squad_status"], "Sub");
    assert_eq!(f.athletes[&1]["contract"], original[&1]["contract"]);
    undo(&mut st, &mut f, token);
    assert_eq!(f.athletes, original);
}
#[test]
fn duplicate_and_nondefault_incentives_are_not_removed() {
    let mut st = EditorState::default();
    for list in [
        json!([{"OnWin":{"bonus":1.0}},{"OnWin":{"bonus":2.0}}]),
        json!([{"OnWin":{"bonus":1.0,"other":true}}]),
    ] {
        let mut f = contract_fixture();
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] = list;
        let req = clauses(&f, vec![term("win_bonus", json!(1.0), Value::Null)]);
        assert!(issue(&mut st, &mut f, req).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn wage_undo_cannot_reverse_a_roster_salary_change() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let v = f.wage(1).clone();
    let (token, _) = start(&mut st, &mut f, vec![term("weekly_salary", v, json!(25.0))]);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert!(issue(&mut st, &mut f, Request::WageUndo { token }).is_err());
    undo(&mut st, &mut f, token);
}
#[test]
fn scoped_wage_adjustment_matches_original_and_has_single_use_undo() {
    let mut f = Fixture::with_players();
    let mut st = EditorState::default();
    let original = f.athletes.clone();
    let req = Request::ScopedSalaryPreview {
        min: Some(100),
        max: None,
        scope: Some(EditScope::Ids(vec![1])),
    };
    let Response::Preview { token, changes, .. } = issue(&mut st, &mut f, req).unwrap() else {
        panic!()
    };
    assert!(changes[0].name.starts_with("#1 "));
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(f.wage(1), &json!(100.0));
    assert_eq!(f.athletes[&2], original[&2]);
    assert!(issue(&mut st, &mut f, Request::WageUndo { token: token + 1 }).is_err());
    issue(&mut st, &mut f, Request::WageUndo { token }).unwrap();
    assert_eq!(f.athletes, original);
    assert!(issue(&mut st, &mut f, Request::WageUndo { token }).is_err());
}
#[test]
fn policy_change_rejects_stale_baseline() {
    let mut f = Fixture::with_players();
    let mut st = EditorState::default();
    let p = SigningPolicy {
        min: Some(0),
        max: None,
    };
    st.signing_policy = Some(p);
    assert_eq!(
        issue(
            &mut st,
            &mut f,
            Request::ComparePolicy {
                expected: None,
                next: None
            }
        )
        .unwrap_err(),
        "stale_preview"
    );
    assert_eq!(st.signing_policy, Some(p));
}
#[test]
fn club_offer_binds_player_contract_owner_and_policy_before_review() {
    use crate::protocol::OfferAction;
    let mut f = Fixture::with_players();
    let mut st = EditorState::default();
    let agreement = manager_offer(false, "Waiting");
    f.athletes.get_mut(&1).unwrap()["contract"] = agreement.clone();
    let request = |club, agreement, policy| Request::ClubOffer {
        club,
        athlete: 1,
        agreement,
        policy,
        action: OfferAction::Accept,
    };
    f.with_context(|ctx| {
        for r in [
            request(0, agreement.clone(), None),
            request(7, manager_offer(true, "Waiting"), None),
            request(
                7,
                agreement.clone(),
                Some(SigningPolicy {
                    min: Some(0),
                    max: None,
                }),
            ),
        ] {
            assert_eq!(
                st.handle_owned(ctx, r, Some(7)).unwrap_err(),
                "stale_preview"
            );
        }
        let Response::Preview { token, .. } = st
            .handle_owned(ctx, request(7, agreement, None), Some(7))
            .unwrap()
        else {
            panic!()
        };
        assert!(st
            .handle_owned(ctx, Request::Apply { token }, Some(7))
            .is_err());
    });
    assert_eq!(f.write_attempts, 0);
}

fn checked_mastery(action: SectionBatchAction) -> Request {
    Request::MasteryPreview {
        scope: EditScope::Ids(vec![1]),
        keys: vec!["mastery.c00".into()],
        action,
    }
}
#[test]
fn workspace_adjust_stops_at_floor_and_undo_preserves_unknown_data() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let before = f.athletes.clone();
    let req = checked_mastery(SectionBatchAction::Adjust(-950));
    let token = preview_token(issue(&mut st, &mut f, req).unwrap(), 1);
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(
        f.athletes[&1]["champion_proficiency"]["c00"],
        json!({"value":390,"floor":390,"unknown":12})
    );
    issue(&mut st, &mut f, Request::Undo).unwrap();
    assert_eq!(f.athletes, before);
}
#[test]
fn workspace_refuses_partial_keys_invalid_floors_and_below_floor_values() {
    let mut f = fixture();
    let mut st = EditorState::default();
    for req in [
        checked_mastery(SectionBatchAction::Set(389)),
        Request::Preview {
            edits: vec![field("mastery.c00", 791, 389)],
        },
        Request::MasteryPreview {
            scope: EditScope::Ids(vec![1]),
            keys: vec!["mastery.c00".into(), "mastery.absent".into()],
            action: SectionBatchAction::Max,
        },
    ] {
        assert!(issue(&mut st, &mut f, req).is_err());
    }
    for floor in [json!(-1), json!(800), json!("390"), json!(null)] {
        f.athletes.get_mut(&1).unwrap()["champion_proficiency"]["c00"]["floor"] = floor;
        assert!(issue(&mut st, &mut f, checked_mastery(SectionBatchAction::Max)).is_err());
    }
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn workspace_floor_drift_stops_apply_and_undo_even_when_value_still_valid() {
    let mut f = fixture();
    let mut st = EditorState::default();
    for undoing in [false, true] {
        let token = preview_token(
            issue(&mut st, &mut f, checked_mastery(SectionBatchAction::Max)).unwrap(),
            1,
        );
        if undoing {
            issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        }
        f.athletes.get_mut(&1).unwrap()["champion_proficiency"]["c00"]["floor"] =
            json!(if undoing { 410 } else { 400 });
        let before = f.athletes.clone();
        assert!(issue(
            &mut st,
            &mut f,
            if undoing {
                Request::Undo
            } else {
                Request::Apply { token }
            }
        )
        .is_err());
        assert_eq!(f.athletes, before);
    }
}
#[test]
fn workspace_undo_cannot_take_a_profile_edit() {
    let mut f = fixture();
    let mut st = EditorState::default();
    let (token, _) = start(
        &mut st,
        &mut f,
        vec![field("trait.aggressive_play", 37, 62)],
    );
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    assert!(issue(&mut st, &mut f, Request::Undo).is_err());
    undo(&mut st, &mut f, token)
}

#[test]
fn workspace_transfer_revalidates_agreement_manager_and_policy() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let original = f.athletes.clone();
    f.with_context(|ctx| {
        let Response::OfferInfo(basis) = editor
            .handle_owned(ctx, Request::OfferRead { athlete: 1 }, Some(0))
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(basis.owner, Some(0));
        assert!(editor.preview.is_none());
        let req = |basis| Request::WorkspaceTransfer {
            basis,
            team: 8,
            fee: Some(120_000_000.0),
        };
        let mut wrong = basis.clone();
        wrong.agreement["InContract"]["term"] = json!(999);
        let mut policy = basis.clone();
        policy.policy = Some(SigningPolicy {
            min: Some(1),
            max: None,
        });
        for (b, owner) in [(basis.clone(), None), (wrong, Some(0)), (policy, Some(0))] {
            assert_eq!(
                editor.handle_owned(ctx, req(b), owner).unwrap_err(),
                "stale_preview"
            );
            assert!(editor.preview.is_none());
        }
        assert!(matches!(
            editor.handle_owned(ctx, req(basis), Some(0)),
            Ok(Response::Preview { .. })
        ));
    });
    assert_eq!(f.athletes, original);
}

#[test]
fn workspace_staff_preview_requires_the_displayed_employer() {
    let mut f = assigned_staff("Scouter");
    let prior = f.staff.clone();
    let mut editor = EditorState::default();
    f.with_context(|ctx| {
        let req = |employer| Request::WorkspaceStaff {
            staff: 1,
            employer,
            team: 8,
        };
        assert!(matches!(
            editor.handle(ctx, req(7)),
            Ok(Response::Preview { .. })
        ));
        assert_eq!(editor.handle(ctx, req(6)).unwrap_err(), "stale_preview");
        assert!(editor.preview.is_none());
    });
    assert_eq!(prior, f.staff);
}
fn scheduled(id: usize) -> Value {
    json!({"id":id,"team1":{"Normal":7},"team2":{"Normal":8},"date":"2026-02-08T16:30:00",
           "game_rule":"Game5V5","running_state":"Wait","is_practice":false,
           "is_room_practice":false,"replays":[],"need_win":2,"tutorial_progress":null})
}
fn upcoming(f: &mut Fixture, st: &mut EditorState) -> Vec<crate::fixtures::Game> {
    let Response::Fixtures { player: 1, games } =
        issue(st, f, Request::Fixtures { player: 1 }).unwrap()
    else {
        panic!()
    };
    games
}
fn specific(f: &Fixture, g: crate::fixtures::Game) -> Request {
    let edits = vec![
        term("match_bonus", Value::Null, json!(128.75)),
        term("match_id", Value::Null, json!(g.id)),
    ];
    Request::RosterClauses {
        player: 1,
        club: 7,
        agreement: f.athletes[&1]["contract"].clone(),
        edits,
        fixture: Some(g),
    }
}
#[test]
fn fixtures_filter_ended_ambiguous_practice_and_unrelated_games() {
    let mut f = contract_fixture();
    for id in 0..=14 {
        f.games.insert(id, scheduled(id));
    }
    for (i, (k, v)) in [
        ("date", json!("2025-12-31T23:59:59")),
        ("team2", json!({"Normal":7})),
        ("team1", json!({"Normal":9})),
        ("running_state", json!({"End":{}})),
        ("game_rule", json!("Unknown")),
        ("is_practice", json!(true)),
        ("replays", json!([1])),
        ("tutorial_progress", json!(0)),
        ("date", json!("bad")),
        ("is_room_practice", json!(true)),
        ("team2", json!({"Seed":8})),
        ("date", json!("2029-01-01T00:00:00")),
        ("id", json!(0)),
        ("need_win", json!(0)),
    ]
    .into_iter()
    .enumerate()
    {
        f.games.get_mut(&(i + 1)).unwrap()[k] = v;
    }
    let list = upcoming(&mut f, &mut EditorState::default());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, 0);
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn match_requires_explicit_review_and_exact_restore_even_for_zero() {
    for id in [0, 9] {
        let mut f = contract_fixture();
        f.games.insert(id, scheduled(id));
        let original = f.athletes.clone();
        let mut st = EditorState::default();
        let game = upcoming(&mut f, &mut st).pop().unwrap();
        let req = specific(&f, game.clone());
        let Response::RosterReview { token, edits, .. } = issue(&mut st, &mut f, req).unwrap()
        else {
            panic!()
        };
        assert_eq!(edits.len(), 2);
        assert_eq!(f.write_attempts, 0);
        issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        assert_eq!(
            f.athletes[&1]["contract"]["InContract"]["incentives"][1],
            json!({"OnMatch":{"bonus":128.75,"match_id":id}})
        );
        assert_eq!(f.write_attempts, 1);
        f.games.get_mut(&id).unwrap()["running_state"] = json!("Playing");
        assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
        f.games.insert(id, scheduled(id));
        undo(&mut st, &mut f, token);
        assert_eq!(f.athletes, original);
    }
}
#[test]
fn match_retarget_and_delete_restore_clause_order_and_precision() {
    for remove in [false, true] {
        let mut f = contract_fixture();
        f.games.insert(9, scheduled(9));
        let mut st = EditorState::default();
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] =
            json!([{"OnMatch":{"bonus":98.625,"match_id":0}},{"Other":{"example":0}}]);
        let original = f.athletes.clone();
        let mut req = clauses(
            &f,
            vec![
                term("match_bonus", json!(98.625), Value::Null),
                term("match_id", json!(0), Value::Null),
            ],
        );
        if !remove {
            let Request::RosterClauses { edits, fixture, .. } = &mut req else {
                panic!()
            };
            *edits = vec![term("match_id", json!(0), json!(9))];
            *fixture = upcoming(&mut f, &mut st).pop();
        }
        let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else {
            panic!()
        };
        issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        let terms = &f.athletes[&1]["contract"]["InContract"]["incentives"];
        if remove {
            assert_eq!(terms, &json!([{"Other":{"example":0}}]))
        } else {
            assert_eq!(terms[0], json!({"OnMatch":{"bonus":98.625,"match_id":9}}))
        }
        undo(&mut st, &mut f, token);
        assert_eq!(f.athletes, original);
    }
}
#[test]
fn fixture_rechecked_on_preview_and_apply_and_unscoped_writes_denied() {
    let mut f = contract_fixture();
    f.games.insert(9, scheduled(9));
    let mut st = EditorState::default();
    let g = upcoming(&mut f, &mut st).pop().unwrap();
    for edits in [
        vec![term("match_bonus", Value::Null, json!(3))],
        vec![term("match_id", Value::Null, json!(9))],
        vec![
            term("match_bonus", Value::Null, json!(2)),
            term("match_id", Value::Null, json!(9)),
        ],
    ] {
        let req = clauses(&f, edits.clone());
        assert!(issue(&mut st, &mut f, req).is_err());
        assert!(f.with_context(|ctx| st.preview_edits(ctx, edits)).is_err());
    }
    let req = specific(&f, g.clone());
    f.games.get_mut(&9).unwrap()["team2"] = json!({"Normal":12});
    assert!(issue(&mut st, &mut f, req).is_err());
    f.games.insert(9, scheduled(9));
    let req = specific(&f, g);
    let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else {
        panic!()
    };
    f.games.get_mut(&9).unwrap()["date"] = json!("2026-02-09T16:30:00");
    assert!(issue(&mut st, &mut f, Request::Apply { token }).is_err());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn cancelled_bonus_cannot_be_restored_after_the_series_begins() {
    let mut f = contract_fixture();
    f.games.insert(9, scheduled(9));
    let mut st = EditorState::default();
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] =
        json!([{"OnMatch":{"bonus":7.75,"match_id":9}}]);
    let req = clauses(
        &f,
        vec![
            term("match_bonus", json!(7.75), Value::Null),
            term("match_id", json!(9), Value::Null),
        ],
    );
    let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else {
        panic!()
    };
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    f.games.get_mut(&9).unwrap()["running_state"] = json!("Playing");
    assert!(issue(&mut st, &mut f, Request::RosterUndo { player: 1, token }).is_err());
    assert_eq!(f.write_attempts, 1);
}

#[test]
fn league_bonus_and_rank_are_reviewed_and_removed_as_one_obligation() {
    for rank in 1..=10 {
        let mut f = contract_fixture();
        let mut st = EditorState::default();
        let original = f.athletes.clone();
        let additions = vec![
            term("league_bonus", Value::Null, json!(100.375)),
            term("league_rank", Value::Null, json!(rank)),
            term("win_bonus", Value::Null, json!(11.25)),
            term("pog_bonus", Value::Null, json!(8.5)),
        ];
        let req = clauses(&f, additions);
        let Response::RosterReview { token, edits, .. } = issue(&mut st, &mut f, req).unwrap() else { panic!() };
        assert_eq!(edits.len(), 4);
        issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        let signed = f.athletes.clone();
        assert_eq!(signed[&1]["contract"]["InContract"]["incentives"][1],
            json!({"OnLeagueRank":{"rank":rank,"bonus":100.375}}));
        undo(&mut st, &mut f, token);
        assert_eq!(f.athletes, original);
        f.athletes = signed.clone();
        let clear = vec![term("league_bonus", json!(100.375), Value::Null),
                         term("league_rank", json!(rank), Value::Null)];
        let req = clauses(&f, clear);
        let Response::RosterReview { token, edits, .. } = issue(&mut st, &mut f, req).unwrap() else { panic!() };
        assert_eq!(edits.len(), 2);
        issue(&mut st, &mut f, Request::Apply { token }).unwrap();
        assert_eq!(f.athletes[&1]["contract"]["InContract"]["incentives"],
            json!([{"Other":{"amount":25.37}},{"OnWin":{"bonus":11.25}},{"OnPog":{"bonus":8.5}}]));
        undo(&mut st, &mut f, token);
        assert_eq!(f.athletes, signed);
    }
}

#[test]
fn malformed_rank_and_incomplete_or_unreviewed_removals_are_denied() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let b = term("league_bonus", json!(8.25), Value::Null);
    let r = term("league_rank", json!(4), Value::Null);
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] =
        json!([{"OnLeagueRank":{"rank":4,"bonus":8.25}}]);
    for edits in [vec![b.clone()], vec![r.clone()], vec![r.clone(), b.clone()],
                  vec![term("league_rank", json!(4), json!(0))],
                  vec![term("league_rank", json!(4), json!(11))],
                  vec![term("league_rank", json!(4), json!(1.5))]] {
        let req = clauses(&f, edits);
        assert!(issue(&mut st, &mut f, req).is_err());
    }
    assert!(issue(&mut st,&mut f, Request::Preview{edits:vec![b.clone(),r.clone()]}).is_err());
    for terms in [json!([{"OnLeagueRank":{"rank":4,"bonus":8.25,"opaque":9}}]),
                  json!([{"OnLeagueRank":{"rank":4,"bonus":8.25}},{"OnLeagueRank":{"rank":4,"bonus":5.0}}])] {
        f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["incentives"] = terms;
        let req = clauses(&f, vec![b.clone(), r.clone()]);
        assert!(issue(&mut st, &mut f, req).is_err());
    }
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn time_advance_revokes_confirmation_without_revoking_exact_undo() {
    let mut f = contract_fixture();
    let mut st = EditorState::default();
    let original = f.athletes.clone();
    let req = clauses(&f, vec![term("win_bonus", Value::Null, json!(99.0))]);
    let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else { panic!() };
    st.time_advanced();
    assert!(issue(&mut st,&mut f, Request::Apply { token }).is_err());
    assert_eq!(f.write_attempts, 0);
    let req = clauses(&f, vec![term("win_bonus", Value::Null, json!(99.0))]);
    let Response::RosterReview { token, .. } = issue(&mut st, &mut f, req).unwrap() else { panic!() };
    issue(&mut st, &mut f, Request::Apply { token }).unwrap();
    st.time_advanced();
    undo(&mut st, &mut f, token);
    assert_eq!(f.athletes, original);
}

#[test]
fn postponed_series_and_changed_format_block_even_same_id_bonuses() {
    for (key, value) in [("date",json!("2026-02-09T16:30:00")), ("need_win",json!(3)),
                         ("team2",json!({"Normal":12})), ("replays",json!([88]))] {
        let mut f = contract_fixture();
        let mut st = EditorState::default();
        f.games.insert(0, scheduled(0));
        let g = upcoming(&mut f, &mut st).remove(0);
        let req = specific(&f, g);
        let Response::RosterReview { token,.. } = issue(&mut st, &mut f, req).unwrap() else { panic!() };
        f.games.get_mut(&0).unwrap()[key] = value;
        assert!(issue(&mut st, &mut f, Request::Apply{token}).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
