use super::*;

fn signed() -> Fixture {
    let mut f = transfer_fixture();
    let p = f.athletes.get_mut(&1).unwrap();
    p["contract"]["InContract"]["start_date"] = json!("2026-06-25T14:40:00");
    p["contract"]["InContract"]["end_date"] = json!("2026-12-31T23:59:59");
    p["contract"]["InContract"]["transfer_fee"] = json!(0.);
    p["squad_status"] = json!("General");
    p["past_contracts"] = json!([{
        "team_id":0,"academy":false,"loan":false,"weekly_salary":10.,
        "start_date":"2026-01-01T00:00:00","end_date":"2026-06-25T14:40:00"
    }]);
    f
}
fn issue(f: &mut Fixture, e: &mut EditorState, req: Request) -> Result<Response, String> {
    f.with_context(|c| e.handle(c, req))
}
fn wage() -> Edit {
    Edit {
        kind: RecordKind::Athlete,
        id: 1,
        key: records::WAGE_KEY.into(),
        before: json!(10.),
        after: json!(19),
    }
}

#[test]
fn manual_terms_status_and_mixed_review_are_atomic() {
    let mut f = signed();
    let mut e = EditorState::default();
    let old = f.athletes.clone();
    for (key, before, after) in [
        (records::WAGE_KEY, json!(10.), json!(20)),
        ("contract.transfer_fee", json!(0.), json!(50)),
        (
            "contract.end_date",
            json!("2026-12-31T23:59:59"),
            json!("2027-12-31"),
        ),
        (
            "contract.start_date",
            json!("2026-06-25T14:40:00"),
            json!("2026-05-01"),
        ),
        ("contract.squad_status", json!("General"), json!("Sub")),
    ] {
        let edit = Edit {
            key: key.into(),
            before,
            after,
            ..wage()
        };
        assert_eq!(
            issue(
                &mut f,
                &mut e,
                Request::Preview {
                    edits: vec![stat_edit(2, 60, 75), edit]
                }
            )
            .unwrap_err(),
            "agreement_unclear",
            "{key}"
        );
        assert!(e.preview.is_none());
    }
    assert_eq!(f.athletes, old);
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn ambiguous_deal_cannot_release_move_or_charge_clubs() {
    for req in [
        Request::ReleasePreview {
            kind: RecordKind::Athlete,
            id: 1,
        },
        Request::TransferPreview {
            athlete: 1,
            team: 8,
        },
        Request::PaidTransferPreview {
            athlete: 1,
            team: 8,
            fee: 55000.,
        },
    ] {
        let mut f = signed();
        let club = f.team.clone();
        let mut e = EditorState::default();
        assert_eq!(issue(&mut f, &mut e, req).unwrap_err(), "agreement_unclear");
        assert!(e.preview.is_none());
        assert_eq!(f.team, club);
        assert!(f.transfers.is_empty());
        assert_eq!(f.write_attempts, 0);
    }
}

#[test]
fn history_and_new_loan_flags_invalidate_review_before_lineup_change() {
    for i in 0..4 {
        let mut f = transfer_fixture();
        let mut e = EditorState::default();
        let token = if i % 2 == 0 {
            preview_starter(&mut f, &mut e)
        } else {
            let Response::Preview { token, .. } = paid_preview(&mut f, &mut e) else {
                panic!()
            };
            token
        };
        let p = f.athletes.get_mut(&1).unwrap();
        if i < 2 {
            p["past_contracts"] = json!([{"team_id": 9}])
        } else {
            p["loan_team_id"] = json!(0)
        }
        assert_eq!(
            issue(&mut f, &mut e, Request::ConfirmReview { token }).unwrap_err(),
            "stale_preview"
        );
        assert_eq!(f.write_attempts, 0);
        assert!(f.transfers.is_empty());
    }
}

#[test]
fn compensation_preview_skips_risky_agreements_and_keeps_exact_undo() {
    let mut f = signed();
    let mut e = EditorState::default();
    let before = f.athletes.clone();
    let req = Request::SalaryPreview {
        min: Some(25),
        max: Some(100),
    };
    let token = preview_token(issue(&mut f, &mut e, req).unwrap(), 1);
    issue(&mut f, &mut e, Request::Apply { token }).unwrap();
    assert_eq!(f.wage(2), &json!(100.0));
    assert_eq!(f.athletes[&1], before[&1]);
    issue(&mut f, &mut e, Request::Undo).unwrap();
    assert_eq!(before, f.athletes);
}

#[test]
fn wage_scope_is_recomputed_when_a_lock_changes() {
    let mut f = signed();
    let mut e = EditorState::default();
    let token = preview_token(
        issue(
            &mut f,
            &mut e,
            Request::SalaryPreview {
                min: Some(25),
                max: Some(100),
            },
        )
        .unwrap(),
        1,
    );
    f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([]);
    assert_eq!(
        issue(&mut f, &mut e, Request::Apply { token }).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.write_attempts, 0)
}

#[test]
fn automatic_wages_skip_risky_spells_and_renewals_skip_new_loan_markers() {
    let mut f = signed();
    let policy = SigningPolicy {
        min: Some(25),
        max: None,
    };
    assert!(f
        .with_context(|c| policy.checked_adjustment(c, 1, 7))
        .unwrap()
        .is_none());
    let mut f = renewal_fixture();
    f.athletes.get_mut(&1).unwrap()["is_loan"] = json!(true);
    let mut e = EditorState::default();
    let token = preview_token(issue(&mut f, &mut e, renewal_request(None)).unwrap(), 1);
    issue(&mut f, &mut e, Request::Apply { token }).unwrap();
    assert_eq!(f.wage(1), &json!(10.0));
    assert_eq!(f.wage(2), &json!(100.0));
}

#[test]
fn manual_review_and_undo_pin_separate_history() {
    for undo in [false, true] {
        let mut f = Fixture::with_players();
        let mut e = EditorState::default();
        let token = preview_token(
            issue(
                &mut f,
                &mut e,
                Request::Preview {
                    edits: vec![wage()],
                },
            )
            .unwrap(),
            1,
        );
        if undo {
            issue(&mut f, &mut e, Request::Apply { token }).unwrap();
        }
        let n = f.write_attempts;
        f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([{"team_id":2}]);
        assert_eq!(
            issue(
                &mut f,
                &mut e,
                if undo {
                    Request::Undo
                } else {
                    Request::Apply { token }
                }
            )
            .unwrap_err(),
            "stale_preview"
        );
        assert_eq!(n, f.write_attempts);
    }
}

#[test]
fn stat_only_and_staff_edits_remain_independent() {
    let mut f = signed();
    let mut e = EditorState::default();
    let before = f.athletes.clone();
    let token = preview_token(
        issue(
            &mut f,
            &mut e,
            Request::Preview {
                edits: vec![stat_edit(1, 40, 61)],
            },
        )
        .unwrap(),
        1,
    );
    issue(&mut f, &mut e, Request::Apply { token }).unwrap();
    issue(&mut f, &mut e, Request::Undo).unwrap();
    assert_eq!(before, f.athletes);
    assert!(issue(
        &mut f,
        &mut e,
        Request::ReleasePreview {
            kind: RecordKind::Staff,
            id: 1
        }
    )
    .is_ok());
}

#[test]
fn offer_rechecks_identity_on_a_free_agent() {
    let mut f = Fixture::with_players();
    f.athletes.get_mut(&1).unwrap()["contract"] = manager_offer(false, "Waiting");
    let mut e = EditorState::default();
    let token = f.with_context(|c| {
        preview_token(
            e.handle_owned(
                c,
                Request::OfferPreview {
                    athlete: 1,
                    action: crate::protocol::OfferAction::Accept,
                },
                Some(7),
            )
            .unwrap(),
            1,
        )
    });
    f.athletes.get_mut(&1).unwrap()["name"] = json!("Another player");
    let err = f
        .with_context(|c| e.handle_owned(c, Request::ConfirmReview { token }, Some(7)))
        .unwrap_err();
    assert_eq!(err, "stale_preview");
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn mixed_order_and_unrecognized_history_fail_closed() {
    let mut d = signed().athletes[&1].clone();
    let risk = super::super::employment::risk;
    d["past_contracts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"team_id":7,"end_date":"2025-12-31"}));
    assert!(risk(&d));
    d["contract"]["InContract"]["weekly_salary"] = json!(12.);
    assert!(risk(&d));
    d["contract"]["InContract"]["transfer_fee"] = json!(34.);
    assert!(!risk(&d));
    d["past_contracts"][0]["end_date"] = json!("2026-07-01");
    assert!(risk(&d));
    d["past_contracts"] = Value::Null;
    assert!(risk(&d));
    d["past_contracts"] = json!([]);
    assert!(!risk(&d));
    d["contract"]["InContract"]["activeLoan"] = json!({});
    assert!(risk(&d));
}
#[test]
fn contract_notice_uses_the_latest_boundary_even_after_a_renewal() {
    let mut f = signed();
    let p = f.athletes.get_mut(&1).unwrap();
    let notice = super::super::employment::notice;
    assert_eq!(notice(p).unwrap().previous, Some((0, false)));
    p["past_contracts"][0]["loan"] = json!(true);
    let mut extra = p["past_contracts"][0].clone();
    extra["team_id"] = json!(7);
    extra["loan"] = json!(false);
    p["past_contracts"].as_array_mut().unwrap().push(extra);
    assert_eq!(notice(p).unwrap().previous, Some((0, true)));
    p["past_contracts"][1]["team_id"] = json!(9);
    assert_eq!(notice(p).unwrap().previous, None);
    p["contract"] = json!({"FreeAgent":{"requests":[]}});
    assert!(notice(p).is_none());
}

#[test]
fn protected_notice_never_invents_a_prior_employer() {
    for value in [
        json!(null),
        json!([{"team_id":9}]),
        json!([{"team_id":9,"end_date":"2026-06-25","loan":null}]),
    ] {
        let mut f = signed();
        let p = f.athletes.get_mut(&1).unwrap();
        p["past_contracts"] = value;
        assert_eq!(super::super::employment::notice(p).unwrap().previous, None);
    }
}

fn event(f: &mut Fixture, v: Value) -> Option<Edit> {
    use mod_api_stable::{ManagementEventKindV1, StableManagementEvent};
    let e = StableManagementEvent {
        seq: 1,
        kind: Some(ManagementEventKindV1::TransferCompleted),
        payload_json: v.to_string(),
    };
    let policy = SigningPolicy {
        min: Some(100),
        max: None,
    };
    f.with_context(|ctx| policy.edit_for_event(ctx, &e))
}

#[test]
fn signing_events_reject_missing_forged_and_contradictory_sources() {
    for raw in [
        json!({"athlete_id":1,"to_team_id":7}),
        json!({"athlete_id":1,"to_team_id":7,"from_team_id":3}),
        json!({"athlete_id":1,"to_team_id":7,"from_team_id":7}),
        json!({"athlete_id":1,"to_team_id":7,"from_team_id":"0"}),
        json!({"athlete_id":1,"to_team_id":7,"from_team_id":null,"loan":true}),
    ] {
        let mut f = Fixture::with_players();
        assert!(event(&mut f, raw).is_none());
        assert_eq!(f.write_attempts, 0)
    }
}
#[test]
fn legitimate_transfers_require_same_player_clubs_and_time() {
    let mut f = signed();
    let t = &mut f.athletes.get_mut(&1).unwrap()["contract"]["InContract"];
    t["weekly_salary"] = json!(15.);
    t["transfer_fee"] = json!(23.);
    let raw = json!({"athlete_id":1,"to_team_id":7,"from_team_id":0});
    assert_eq!(event(&mut f, raw.clone()).unwrap().id, 1);
    for origin in [json!(null), json!(7), json!(9)] {
        let mut r = raw.clone();
        r["from_team_id"] = origin;
        assert!(event(&mut f, r).is_none());
    }
    f.athletes.get_mut(&1).unwrap()["past_contracts"][0]["end_date"] = json!("2026-06-25T12:10:00");
    assert!(event(&mut f, raw).is_none());
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn automatic_adjustments_skip_loan_returns_even_with_changed_fee_and_salary() {
    let mut f = signed();
    let p = f.athletes.get_mut(&1).unwrap();
    p["contract"]["InContract"]["weekly_salary"] = json!(11.);
    p["contract"]["InContract"]["transfer_fee"] = json!(25.);
    p["past_contracts"][0]["loan"] = json!(true);
    let raw = json!({"athlete_id":1,"to_team_id":7,"from_team_id":0});
    assert!(event(&mut f, raw.clone()).is_none());
    let p = f.athletes.get_mut(&1).unwrap();
    let mut extra = p["past_contracts"][0].clone();
    extra["team_id"] = json!(7);
    extra["loan"] = json!(false);
    p["past_contracts"].as_array_mut().unwrap().push(extra);
    assert!(event(&mut f, raw).is_none());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn historical_loans_do_not_disqualify_unrelated_free_signings() {
    let mut f = signed();
    let r = &mut f.athletes.get_mut(&1).unwrap()["past_contracts"][0];
    r["end_date"] = json!("2025-12-31T23:59:59");
    r["loan"] = json!(true);
    let raw = json!({"athlete_id":1,"to_team_id":7,"from_team_id":null});
    assert!(event(&mut f, raw).is_some());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn conflicting_same_day_history_cannot_authorize_an_automatic_wage() {
    let mut f = signed();
    let d = f.athletes.get_mut(&1).unwrap();
    let t = &mut d["contract"]["InContract"];
    t["transfer_fee"] = json!(25.);
    t["weekly_salary"] = json!(11.);
    let raw = json!({"athlete_id":1, "from_team_id":0, "to_team_id":7});
    let row = d["past_contracts"][0].clone();
    let mut other = row.clone();
    other["loan"] = json!(true);
    other["team_id"] = json!(9);
    for prior in [other.clone(), row.clone()] {
        f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([prior,row]);
        assert!(event(&mut f, raw.clone()).is_none());
    }
    other["end_date"] = json!("2026-06-25T12:00:00");
    f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([other,row]);
    assert!(event(&mut f, raw.clone()).is_none());
    other["end_date"] = json!("2026-06-24T12:00:00");
    f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([other,row]);
    assert!(event(&mut f, raw).is_some());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn malformed_contract_variants_and_explicit_option_data_are_not_clear_deals() {
    let mut d = signed().athletes[&1].clone();
    let risk = super::super::employment::risk;
    d["past_contracts"] = json!([]);
    let signed = d["contract"].clone();
    assert!(!risk(&d));
    for c in [
        json!({"InContract":false}),
        json!({"FreeAgent":null}),
        json!({"FreeAgent":{},"InContract":signed["InContract"]}),
        json!({"FreeAgent":{"loan":true}}),
        json!({"FreeAgent":{"option_fee":1000.0}}),
    ] {
        d["contract"] = c;
        assert!(risk(&d));
    }
    d["contract"] = signed;
    d["contract"]["InContract"]["option_fee"] = json!(0.);
    assert!(risk(&d));
    d["contract"]["InContract"]["option_fee"] = Value::Null;
    assert!(!risk(&d));
    d["contract"] = json!({"FreeAgent":{"requests":[]}});
    assert!(!risk(&d));
}

#[test]
fn option_marker_arriving_after_review_stops_confirmation_without_writes() {
    let mut f = signed();
    let mut e = EditorState::default();
    f.athletes.get_mut(&1).unwrap()["past_contracts"] = json!([]);
    let token = preview_token(
        issue(&mut f, &mut e, Request::Preview { edits: vec![wage()] }).unwrap(),
        1,
    );
    f.athletes.get_mut(&1).unwrap()["option_fee"] = json!(45000.);
    let err = issue(&mut f, &mut e, Request::Apply { token }).unwrap_err();
    assert!(matches!(err.as_str(), "stale_preview" | "agreement_unclear"));
    assert_eq!(f.write_attempts, 0);
}
