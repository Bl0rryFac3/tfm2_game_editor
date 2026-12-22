use super::*;
use crate::club::{Accounts, KEYS};
fn fixture() -> Fixture {
    let mut f = Fixture::with_players();
    f.team = json!({"name":"Test A","total_balance":30000.25,"salary_budget":11000.0,"transfer_budget":8000.25,"sponsor_grade":"B","sponsor_grade_score":6859,"sponsor_score":18,"unrelated":{"x":1}});
    f.staff.insert(
        1,
        json!({"name":"Coach","contract":{"InContract":{"team_id":7,"weekly_salary":20.0}}}),
    );
    f.staff.insert(5, json!({"contract":{"FreeAgent":{}}}));
    f.staff.insert(
        6,
        json!({"contract":{"InContract":{"team_id":8,"weekly_salary":2000.0}}}),
    );
    f
}
fn run(f: &mut Fixture, s: &mut EditorState, r: Request) -> Result<Response, String> {
    f.with_context(|ctx| s.handle(ctx, r))
}
fn accounts(f: &mut Fixture, s: &mut EditorState) -> Box<Accounts> {
    let Response::Club(r) = run(f, s, Request::Club { team: 7 }).unwrap() else {
        panic!()
    };
    assert!(!r.info.contains_key("sponsor_score"));
    assert_eq!(r.info.get("sponsor_grade_score"), Some(&json!(6859)));
    Box::new(r.accounts)
}
fn preview(f: &mut Fixture, s: &mut EditorState) -> u64 {
    let baseline = accounts(f, s);
    let inputs = [34000.0, 12000.0];
    let (_, expected) = baseline.plan(inputs).unwrap();
    let Response::ClubReview { team, token, edits } =
        run(f, s, Request::ClubDraft { baseline, inputs }).unwrap()
    else {
        panic!()
    };
    assert_eq!(team, 7);
    assert_eq!(edits, expected);
    assert_eq!(edits.len(), 3);
    token
}
#[test]
fn exact_team_roundtrip_includes_staff_and_preserves_unrelated_keys() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let original = f.team.clone();
    let a = accounts(&mut f, &mut s);
    assert_eq!(a.payroll(0), Some(8320.));
    assert_eq!(a.payroll(1), Some(1040.));
    let token = preview(&mut f, &mut s);
    assert_eq!(f.write_attempts, 0);
    assert!(matches!(
        run(&mut f, &mut s, Request::Apply { token }),
        Ok(Response::Applied { count: 3 })
    ));
    assert_eq!(f.team["transfer_budget"], json!(10000.0));
    assert_eq!(f.team["salary_budget"], json!(12000.0));
    for r in [
        Request::ClubUndo { team: 8, token },
        Request::ClubUndo {
            team: 7,
            token: token + 1,
        },
        Request::RosterUndo { player: 7, token },
        Request::Apply { token },
    ] {
        assert!(run(&mut f, &mut s, r).is_err());
    }
    assert_eq!(f.write_attempts, 3);
    run(&mut f, &mut s, Request::ClubUndo { team: 7, token }).unwrap();
    assert_eq!(f.team, original);
    assert!(run(&mut f, &mut s, Request::Undo).is_err());
}
#[test]
fn equal_totals_different_people_expire_draft_and_apply() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let baseline = accounts(&mut f, &mut s);
    let person = f.staff.remove(&1).unwrap();
    f.staff.insert(10, person);
    assert!(run(
        &mut f,
        &mut s,
        Request::ClubDraft {
            baseline,
            inputs: [32000., 11000.]
        }
    )
    .is_err());
    let token = preview(&mut f, &mut s);
    for (id, wage) in [(1, 150.), (2, 10.)] {
        f.athletes.get_mut(&id).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(wage)
    }
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn club_rename_or_account_changes_block_apply_even_if_unchanged_in_plan() {
    for key in ["name", "total_balance", "salary_budget", "transfer_budget"] {
        let mut f = fixture();
        let mut s = EditorState::default();
        let baseline = accounts(&mut f, &mut s);
        let Response::ClubReview { token, .. } = run(
            &mut f,
            &mut s,
            Request::ClubDraft {
                baseline,
                inputs: [30000.25, 12000.],
            },
        )
        .unwrap() else {
            panic!()
        };
        f.team[key] = if key == "name" {
            json!("Other")
        } else {
            json!(11010.0)
        };
        assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn undo_rechecks_team_accounts_and_payroll_on_both_surfaces() {
    for request in [true, false] {
        let mut f = fixture();
        let mut s = EditorState::default();
        let token = preview(&mut f, &mut s);
        run(&mut f, &mut s, Request::Apply { token }).unwrap();
        if request {
            f.staff.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
        } else {
            f.team["transfer_budget"] = json!(0.0);
        }
        let r = if request {
            Request::ClubUndo { team: 7, token }
        } else {
            Request::Undo
        };
        assert!(run(&mut f, &mut s, r).is_err());
        assert_eq!(f.write_attempts, 3);
    }
}
#[test]
fn failed_middle_write_restores_the_entire_split() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let original = f.team.clone();
    let token = preview(&mut f, &mut s);
    f.block_restoring = Some((7, json!(12000.0)));
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    assert!(f.write_attempts >= 3);
    assert_eq!(f.team, original);
    assert!(s.undo.is_none())
}
#[test]
fn rejections_expire_an_older_review_and_cannot_replace_a_legacy_batch() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let token = preview(&mut f, &mut s);
    let baseline = accounts(&mut f, &mut s);
    assert!(run(
        &mut f,
        &mut s,
        Request::ClubDraft {
            baseline,
            inputs: [30000.25, 11000.0]
        }
    )
    .is_err());
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    let token = preview_token(
        run(
            &mut f,
            &mut s,
            Request::Preview {
                edits: vec![Edit {
                    kind: RecordKind::Team,
                    id: 7,
                    key: KEYS[1].into(),
                    before: json!(11000.0),
                    after: json!(12000.0),
                }],
            },
        )
        .unwrap(),
        1,
    );
    run(&mut f, &mut s, Request::Apply { token }).unwrap();
    assert!(run(&mut f, &mut s, Request::ClubUndo { team: 7, token }).is_err());
    assert_eq!(f.team["salary_budget"], json!(12000.0));
}
#[test]
fn missing_staff_wage_cannot_count_as_zero() {
    let mut f = fixture();
    let mut s = EditorState::default();
    f.staff.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = Value::Null;
    let baseline = accounts(&mut f, &mut s);
    assert_eq!(baseline.total(), None);
    assert!(run(
        &mut f,
        &mut s,
        Request::ClubDraft {
            baseline,
            inputs: [40000., 11000.]
        }
    )
    .is_err());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn club_rejected_after_write_restores_before_and_reports_uncertain_state() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let original = f.team.clone();
    let token = preview(&mut f, &mut s);
    f.reject_after_write = Some(7);
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    assert_eq!(f.team, original);
    let token = preview(&mut f, &mut s);
    f.block_restoring = Some((7, original["total_balance"].clone()));
    let error = run(&mut f, &mut s, Request::Apply { token }).unwrap_err();
    assert_eq!(error, "rollback_failed_restore_backup");
    assert!(s.undo.is_none() && s.preview.is_none());
}
#[test]
fn untrusted_inputs_cannot_supply_a_lower_payroll_or_fabricate_funds() {
    let mut f = fixture();
    let mut s = EditorState::default();
    for change in 0..4 {
        let mut baseline = accounts(&mut f, &mut s);
        match change {
            0 => baseline.wages[1] = Some(vec![]),
            1 => baseline.amounts[2] = json!(50000.0),
            2 => baseline.id = 8,
            _ => baseline.name = "Another club".into(),
        }
        assert!(run(
            &mut f,
            &mut s,
            Request::ClubDraft {
                baseline,
                inputs: [30000.25, 12000.]
            }
        )
        .is_err());
    }
    assert_eq!(f.write_attempts, 0);
    assert!(s.preview.is_none());
}
#[test]
fn failed_undo_retains_applied_values_and_can_be_retried() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let before = f.team.clone();
    let token = preview(&mut f, &mut s);
    run(&mut f, &mut s, Request::Apply { token }).unwrap();
    let after = f.team.clone();
    f.block_restoring = Some((7, before["salary_budget"].clone()));
    assert!(run(&mut f, &mut s, Request::ClubUndo { team: 7, token }).is_err());
    assert_eq!(f.team, after);
    f.block_restoring = None;
    assert!(run(&mut f, &mut s, Request::Undo).is_err());
    run(&mut f, &mut s, Request::ClubUndo { team: 7, token }).unwrap();
    assert_eq!(f.team, before);
}
