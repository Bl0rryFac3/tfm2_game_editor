use super::*;

fn issue(f: &mut Fixture, s: &mut EditorState, r: Request) -> Result<Response, String> {
    f.with_context(|ctx| s.handle(ctx, r))
}

fn start(f: &mut Fixture, s: &mut EditorState, renew: bool) -> u64 {
    let scope = Some(EditScope::Ids(vec![2, 1, 2]));
    let request = if renew {
        renewal_request(scope)
    } else {
        Request::ScopedSalaryPreview {
            min: Some(25),
            max: Some(100),
            scope,
        }
    };
    preview_token(issue(f, s, request).unwrap(), 2)
}

#[test]
fn p51_name_change_after_pay_review_or_apply_is_stale() {
    for renew in [false, true] {
        for applied in [false, true] {
            let (mut f, mut s) = (renewal_fixture(), EditorState::default());
            let token = start(&mut f, &mut s, renew);
            if applied {
                issue(&mut f, &mut s, Request::Apply { token }).unwrap();
            }
            f.athletes.get_mut(&1).unwrap()["name"] = json!("Different player");
            let expected = f.athletes.clone();
            let writes = f.write_attempts;
            let req = if applied {
                Request::WageUndo { token }
            } else {
                Request::Apply { token }
            };
            assert_eq!(issue(&mut f, &mut s, req).unwrap_err(), "stale_preview");
            assert_eq!(f.athletes, expected);
            assert_eq!(f.write_attempts, writes);
        }
    }
}

#[test]
fn p51_later_write_changes_an_earlier_contract_no_false_receipt_or_undo() {
    for renew in [false, true] {
        for applied in [false, true] {
            let (mut f, mut s) = (renewal_fixture(), EditorState::default());
            let token = start(&mut f, &mut s, renew);
            if applied {
                issue(&mut f, &mut s, Request::Apply { token }).unwrap();
            }
            let (first, last) = if applied { (2, 1) } else { (1, 2) };
            let safe = f.athletes[&last].clone();
            f.drift_on_write = Some((f.write_attempts + 2, first, json!(12345)));
            let req = if applied {
                Request::WageUndo { token }
            } else {
                Request::Apply { token }
            };
            let reply = f.with_context(|ctx| s.reply(ctx, req, None, 70));
            assert!(
                matches!(reply.response, Response::Error(ref r) if r=="rollback_failed_restore_backup")
            );
            assert!(reply.report.is_none());
            assert!(s.undo.is_none() && s.preview.is_none());
            assert_eq!(
                f.athletes[&first]["contract"]["InContract"]["transfer_fee"],
                12345
            );
            assert_eq!(f.athletes[&last], safe);
        }
    }
}

#[test]
fn p51_changed_future_contract_stops_the_next_wage_write() {
    let (mut f, mut s) = (renewal_fixture(), EditorState::default());
    let token = start(&mut f, &mut s, false);
    let mut expected = f.athletes.clone();
    expected.get_mut(&2).unwrap()["contract"]["InContract"]["transfer_fee"] = json!(809);
    f.drift_on_write = Some((1, 2, json!(809)));
    assert_eq!(
        issue(&mut f, &mut s, Request::Apply { token }).unwrap_err(),
        "rollback_failed_restore_backup"
    );
    assert_eq!(f.athletes, expected);
    assert_eq!(f.write_attempts, 2);
}

#[test]
fn p51_refused_undo_recovers_paid_state_then_retry_restores_exact_terms() {
    for renew in [false, true] {
        for after in [false, true] {
            let (mut f, mut s) = (renewal_fixture(), EditorState::default());
            let original = f.athletes.clone();
            let token = start(&mut f, &mut s, renew);
            issue(&mut f, &mut s, Request::Apply { token }).unwrap();
            let paid = f.athletes.clone();
            if after {
                f.reject_after_write = Some(1);
            } else {
                f.reject_writes_to = Some(1);
            }
            assert!(issue(&mut f, &mut s, Request::WageUndo { token }).is_err());
            assert_eq!(f.athletes, paid);
            f.reject_writes_to = None;
            f.reject_after_write = None;
            issue(&mut f, &mut s, Request::WageUndo { token }).unwrap();
            assert_eq!(f.athletes, original);
            assert!(issue(&mut f, &mut s, Request::WageUndo { token }).is_err());
        }
    }
}

#[test]
fn p51_filtered_thirty_seven_player_wages_and_renewals_preserve_outsiders() {
    for renew in [false, true] {
        let (mut f, mut s) = (renewal_fixture(), EditorState::default());
        for id in 3..=41 {
            f.athletes.insert(id, f.athletes[&(1 + id % 2)].clone());
        }
        let original = f.athletes.clone();
        let scope = Some(EditScope::Ids((2..=38).rev().chain([37, 2]).collect()));
        let req = if renew {
            renewal_request(scope)
        } else {
            Request::ScopedSalaryPreview {
                min: Some(25),
                max: Some(100),
                scope,
            }
        };
        let token = preview_token(issue(&mut f, &mut s, req).unwrap(), 37);
        for page in [1, 2, 1, 2] {
            let r = issue(&mut f, &mut s, Request::PreviewPage { token, page }).unwrap();
            assert!(matches!(
                r,
                Response::Preview {
                    total: 37,
                    pages: 3,
                    ..
                }
            ));
        }
        assert_eq!(f.athletes, original);
        issue(&mut f, &mut s, Request::ConfirmReview { token }).unwrap();
        let mut paid = original.clone();
        for id in 2..=38 {
            let clipped = if id == 2 || id % 2 == 1 { 100.0 } else { 25.0 };
            paid.get_mut(&id).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(clipped);
        }
        assert_eq!(paid, f.athletes);
        f.athletes.get_mut(&41).unwrap()["name"] = json!("Outside selection");
        issue(&mut f, &mut s, Request::WageUndo { token }).unwrap();
        let mut expected = original;
        expected.get_mut(&41).unwrap()["name"] = json!("Outside selection");
        assert_eq!(f.athletes, expected);
    }
}

#[test]
fn p51_late_rejection_recovers_every_reviewed_wage_and_preserves_older_undo() {
    for renew in [false, true] {
        let (mut f, mut s) = (renewal_fixture(), EditorState::default());
        for id in 3..=37 {
            f.athletes.insert(id, f.athletes[&1].clone());
        }
        let original = f.athletes.clone();
        let prior = start(&mut f, &mut s, false);
        issue(&mut f, &mut s, Request::Apply { token: prior }).unwrap();
        let paid = f.athletes.clone();
        let req = if renew {
            renewal_request(None)
        } else {
            Request::ScopedSalaryPreview {
                min: Some(25),
                max: Some(100),
                scope: None,
            }
        };
        let token = preview_token(issue(&mut f, &mut s, req).unwrap(), 35);
        for page in [1, 2] {
            issue(&mut f, &mut s, Request::PreviewPage { token, page }).unwrap();
        }
        f.reject_after_write = Some(37);
        let err = issue(&mut f, &mut s, Request::ConfirmReview { token }).unwrap_err();
        assert_eq!(err, "readback_mismatch_restored");
        assert_eq!(paid, f.athletes);
        assert!(issue(&mut f, &mut s, Request::ConfirmReview { token }).is_err());
        f.reject_after_write = None;
        issue(&mut f, &mut s, Request::WageUndo { token: prior }).unwrap();
        assert_eq!(f.athletes, original);
    }
}

#[test]
fn p51_unrecoverable_wage_refusal_invalidates_undo() {
    let (mut f, mut s) = (renewal_fixture(), EditorState::default());
    let token = start(&mut f, &mut s, true);
    f.block_restoring = Some((1, f.wage(1).clone()));
    f.reject_writes_to = Some(2);
    assert_eq!(
        issue(&mut f, &mut s, Request::Apply { token }).unwrap_err(),
        "rollback_failed_restore_backup"
    );
    assert!(s.undo.is_none() && s.preview.is_none());
    assert!(issue(&mut f, &mut s, Request::WageUndo { token }).is_err());
}

#[test]
fn p51_renewal_history_change_after_apply_preserves_every_paid_wage() {
    let (mut f, mut s) = (renewal_fixture(), EditorState::default());
    let token = start(&mut f, &mut s, true);
    issue(&mut f, &mut s, Request::Apply { token }).unwrap();
    f.athletes.get_mut(&1).unwrap()["past_contracts"][0]["loan"] = json!(true);
    let paid = f.athletes.clone();
    assert_eq!(
        issue(&mut f, &mut s, Request::WageUndo { token }).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.athletes, paid);
    assert_eq!(f.write_attempts, 2);
}

#[test]
fn rc2_repeated_wages_and_renewals_cannot_drift_or_accept_old_receipts() {
    let (mut f, mut s) = (renewal_fixture(), EditorState::default());
    let original = f.athletes.clone();
    let mut prior = None;
    for i in 0..64 {
        let token = start(&mut f, &mut s, i % 2 == 0);
        issue(&mut f, &mut s, Request::Apply { token }).unwrap();
        let paid = f.athletes.clone();
        if let Some(old) = prior {
            assert_ne!(token, old);
            assert!(issue(&mut f, &mut s, Request::WageUndo { token: old }).is_err());
        }
        if i % 4 == 0 {
            f.reject_after_write = Some(1);
            assert!(issue(&mut f, &mut s, Request::WageUndo { token }).is_err());
            f.reject_after_write = None;
        }
        assert_eq!(paid, f.athletes);
        issue(&mut f, &mut s, Request::WageUndo { token }).unwrap();
        assert_eq!(original, f.athletes);
        prior = Some(token);
    }
}
