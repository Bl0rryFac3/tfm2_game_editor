use super::*;

fn pay(f: &mut Fixture, s: &mut EditorState, scope: Option<EditScope>) -> u64 {
    f.with_context(|ctx| {
        let req = Request::ScopedSalaryPreview {
            min: Some(100),
            max: None,
            scope,
        };
        preview_token(s.handle(ctx, req).unwrap(), 1)
    })
}

fn stale_pay(f: &mut Fixture, s: &mut EditorState, token: u64) {
    let before = f.athletes.clone();
    f.with_context(|ctx| {
        assert_eq!(
            s.handle(ctx, Request::Apply { token }).unwrap_err(),
            "stale_preview"
        );
        assert_eq!(
            s.handle(ctx, Request::Apply { token }).unwrap_err(),
            "preview_expired"
        );
    });
    assert_eq!(f.athletes, before);
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn p44_new_signing_changes_the_roster_floor() {
    let mut f = starter_fixture();
    let mut s = EditorState::default();
    let token = pay(&mut f, &mut s, Some(EditScope::Roster(7)));
    f.athletes.insert(4, f.athletes[&1].clone());
    stale_pay(&mut f, &mut s, token);
}

#[test]
fn p44_previously_exempt_wage_crossed_the_threshold() {
    for scope in [
        None,
        Some(EditScope::Roster(7)),
        Some(EditScope::Ids(vec![2, 1])),
    ] {
        let mut f = starter_fixture();
        let mut s = EditorState::default();
        let token = pay(&mut f, &mut s, scope);
        f.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(99.95);
        stale_pay(&mut f, &mut s, token);
    }
}

fn stale_deal(mutate: impl FnOnce(&mut Fixture)) {
    let mut f = transfer_fixture();
    f.team["total_balance"] = json!(1000.0);
    f.destination.as_mut().unwrap()["transfer_budget"] = json!(250_000_000.0);
    let mut s = EditorState::default();
    let token = preview_token(paid_preview(&mut f, &mut s), 5);
    mutate(&mut f);
    let unchanged = (f.athletes.clone(), f.team.clone(), f.destination.clone());
    f.with_context(|ctx| {
        assert_eq!(
            s.handle(ctx, Request::ConfirmReview { token }).unwrap_err(),
            "stale_preview"
        );
        assert_eq!(
            s.handle(ctx, Request::ConfirmReview { token }).unwrap_err(),
            "preview_expired"
        );
    });
    assert!(f.transfers.is_empty());
    assert_eq!(f.write_attempts, 0);
    assert_eq!((f.athletes, f.team, f.destination), unchanged);
}

#[test]
fn p44_withdrawn_destination_invalidates_paid_move_before_lineup_write() {
    stale_deal(|f| f.destination = None);
}

#[test]
fn p44_paid_move_requires_current_club_identities_and_accounts() {
    stale_deal(|f| f.destination.as_mut().unwrap()["transfer_budget"] = json!(0.0));
    stale_deal(|f| f.team["total_balance"] = json!(1000.01));
    stale_deal(|f| f.team["name"] = json!("Other seller"));
    stale_deal(|f| f.destination.as_mut().unwrap()["name"] = json!("Other buyer"));
    stale_deal(|f| f.athletes.get_mut(&1).unwrap()["name"] = json!("New signing"));
}

#[test]
fn p44_a_new_matching_renewal_invalidates_the_review() {
    let mut f = renewal_fixture();
    let mut s = EditorState::default();
    let token =
        f.with_context(|ctx| preview_token(s.handle(ctx, renewal_request(None)).unwrap(), 2));
    f.athletes.insert(3, f.athletes[&1].clone());
    stale_pay(&mut f, &mut s, token);
}

#[test]
fn p44_unselected_arrival_does_not_expand_a_checked_batch_or_undo() {
    let mut f = starter_fixture();
    let mut s = EditorState::default();
    let token = pay(&mut f, &mut s, Some(EditScope::Ids(vec![1, 1])));
    f.athletes.insert(9, f.athletes[&1].clone());
    let original = f.athletes.clone();
    f.with_context(|ctx| s.handle(ctx, Request::Apply { token }))
        .unwrap();
    assert_eq!(f.wage(1), &json!(100.));
    assert_eq!(f.athletes[&9], original[&9]);
    f.with_context(|ctx| s.handle(ctx, Request::WageUndo { token }))
        .unwrap();
    assert_eq!(f.athletes, original);
}

#[test]
fn p44_wage_undo_remains_exact_when_the_roster_later_grows() {
    let mut f = starter_fixture();
    let mut s = EditorState::default();
    let original = f.athletes.clone();
    let token = pay(&mut f, &mut s, Some(EditScope::Roster(7)));
    f.with_context(|ctx| s.handle(ctx, Request::Apply { token }))
        .unwrap();
    f.athletes.insert(5, original[&1].clone());
    f.with_context(|ctx| s.handle(ctx, Request::WageUndo { token }))
        .unwrap();
    assert_eq!(f.athletes[&1], original[&1]);
    assert_eq!(f.athletes[&5], original[&1]);
    assert_eq!(f.write_attempts, 2);
}

#[test]
fn p44_news_only_changes_do_not_stop_a_reviewed_transfer() {
    let mut f = transfer_fixture();
    let mut s = EditorState::default();
    let token = preview_token(paid_preview(&mut f, &mut s), 5);
    f.team["fan_count"] = json!(12345);
    f.destination.as_mut().unwrap()["sponsor_grade_score"] = json!(42);
    f.with_context(|ctx| s.handle(ctx, Request::ConfirmReview { token }))
        .unwrap();
    assert_eq!(f.transfers, vec![(1, 8, 120_000_000.0)]);
    assert_eq!(f.athletes[&1]["contract"]["InContract"]["team_id"], 8);
}

#[test]
fn p44_repeated_budget_changes_preserve_gap_and_reverse_every_week() {
    let mut f = starter_fixture();
    let mut s = EditorState::default();
    f.team["total_balance"] = json!(36_000_000_000.5);
    f.team["salary_budget"] = json!(9_000_000_000.0);
    f.team["transfer_budget"] = json!(17_999_999_988.75);
    for week in 0..52 {
        let balance = 36_000_000_000.5 - 160.0 * week as f64;
        f.team["total_balance"] = json!(balance);
        let original = f.team.clone();
        f.with_context(|ctx| {
            let Response::Club(r) = s.handle(ctx, Request::Club { team: 7 }).unwrap() else {
                panic!()
            };
            let inputs = [balance + 400., 9_000_000_000.25];
            let Response::ClubReview { token, .. } = s
                .handle(
                    ctx,
                    Request::ClubDraft {
                        baseline: Box::new(r.accounts),
                        inputs,
                    },
                )
                .unwrap()
            else {
                panic!()
            };
            s.handle(ctx, Request::Apply { token }).unwrap();
            assert_eq!(
                records::read_document(ctx, RecordKind::Team, 7).unwrap()["transfer_budget"]
                    .as_f64(),
                Some(18_000_000_388.25)
            );
            s.handle(ctx, Request::ClubUndo { team: 7, token }).unwrap();
        });
        assert_eq!(f.team, original);
    }
}
