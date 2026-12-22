use super::*;
use crate::staff::{self, Plan, Profile, Selection, Task};

fn fixture() -> Fixture {
    let mut f = assigned_staff("HeadCoach");
    let p = f.staff.get_mut(&1).unwrap();
    for key in staff::SKILLS {
        p["stat"][key] = json!(50);
    }
    p["contract"]["InContract"]["start_date"] = json!("2026-01-01T09:00:00");
    p["stat"]["unknown"] = json!(313);
    let mut b = p.clone();
    b["role"] = json!("Scouter");
    b["name"] = json!("Scout");
    f.staff.insert(2, b);
    f
}
fn run(f: &mut Fixture, s: &mut EditorState, r: Request) -> Result<Response, String> {
    f.with_context(|ctx| s.handle(ctx, r))
}
fn card(f: &mut Fixture, s: &mut EditorState) -> Profile {
    let Response::StaffCard(data) = run(f, s, Request::StaffCard(Selection::Person(1))).unwrap()
    else {
        panic!()
    };
    data.profile
}
fn edit(i: usize, b: Value, a: Value) -> Edit {
    Edit {
        kind: RecordKind::Staff,
        id: 1,
        key: staff::key(i),
        before: b,
        after: a,
    }
}
fn skills() -> Task {
    Task::Edit((0..10).map(|i| edit(i, json!(50), json!(i + 1))).collect())
}
fn terms() -> Task {
    Task::Edit(vec![
        edit(10, json!(88.5), json!(0.0)),
        edit(
            11,
            json!("2026-01-01T09:00:00"),
            json!("2029-02-01T09:00:00"),
        ),
        edit(12, json!("2028-12-31"), json!("2030-02-01")),
    ])
}
fn review(f: &mut Fixture, s: &mut EditorState, task: Task) -> Result<(u64, Box<Plan>), String> {
    let plan = Box::new(Plan {
        base: card(f, s),
        task,
    });
    let Response::StaffReview {
        token,
        plan: checked,
    } = run(f, s, Request::StaffPreview(plan.clone()))?
    else {
        panic!()
    };
    assert_eq!(checked, plan);
    Ok((token, checked))
}
fn apply(f: &mut Fixture, s: &mut EditorState, task: Task) -> u64 {
    let (token, plan) = review(f, s, task).unwrap();
    run(f, s, Request::StaffConfirm { token, plan }).unwrap();
    token
}
#[test]
fn ten_skills_roundtrip_never_touch_a_player_or_an_assignment() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let all = (f.team.clone(), f.athletes.clone(), f.staff.clone());
    let Response::StaffCard(first) =
        run(&mut f, &mut s, Request::StaffCard(Selection::Team(7))).unwrap()
    else {
        panic!()
    };
    assert_eq!(first.profile.id, 1);
    assert_eq!(first.profile.payroll(), Some(9204.));
    let token = apply(&mut f, &mut s, skills());
    for (i, k) in staff::SKILLS.iter().enumerate() {
        assert_eq!(f.staff[&1]["stat"][k], json!(i + 1));
    }
    assert_eq!(f.staff[&1]["stat"]["unknown"], json!(313));
    assert_eq!(f.team, all.0);
    assert_eq!(f.athletes, all.1);
    for r in [
        Request::ClubUndo { team: 7, token },
        Request::RosterUndo { player: 1, token },
        Request::StaffUndo { staff: 2, token },
        Request::StaffUndo {
            staff: 1,
            token: token + 1,
        },
    ] {
        assert!(run(&mut f, &mut s, r).is_err())
    }
    run(&mut f, &mut s, Request::StaffUndo { staff: 1, token }).unwrap();
    assert_eq!(f.staff, all.2);
    assert!(run(&mut f, &mut s, Request::StaffUndo { staff: 1, token }).is_err())
}
#[test]
fn signed_dates_advance_together_with_zero_wage_and_preserve_incentives() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let before = f.staff.clone();
    let token = apply(&mut f, &mut s, terms());
    assert_eq!(f.write_attempts, 1);
    let p = card(&mut f, &mut s);
    assert_eq!(p.payroll(), Some(4602.));
    assert_eq!(p.annual(), Some(0.));
    assert_eq!(p.contract["InContract"]["incentives"], json!([{"win":125}]));
    run(&mut f, &mut s, Request::StaffUndo { staff: 1, token }).unwrap();
    assert_eq!(f.staff, before);
}
#[test]
fn reject_unrelated_fields_mixed_groups_duplicates_and_unsafe_dates() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let e = edit(0, json!(50), json!(25));
    let mut wrong = e.clone();
    wrong.kind = RecordKind::Athlete;
    let mut role = e.clone();
    role.key = "staff.role".into();
    let mut other = e.clone();
    other.id = 2;
    for edits in [
        vec![],
        vec![wrong],
        vec![other],
        vec![role],
        vec![e.clone(), e.clone()],
        vec![edit(0, json!(50), json!(0))],
        vec![edit(2, json!(50), json!(101))],
        vec![edit(12, json!("2028-12-31"), json!("2020-01-01"))],
        vec![edit(
            11,
            json!("2026-01-01T09:00:00"),
            json!("2026-01-02T06:00:00"),
        )],
        vec![edit(10, json!(88.5), json!(-1.0))],
        vec![e, edit(10, json!(88.5), json!(1.0))],
    ] {
        assert!(review(&mut f, &mut s, Task::Edit(edits)).is_err())
    }
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn different_member_same_total_or_changed_role_and_contract_expire_review() {
    for event in 0..6 {
        let mut f = fixture();
        let mut s = EditorState::default();
        let (token, plan) = review(&mut f, &mut s, skills()).unwrap();
        match event {
            0 => f.staff.get_mut(&1).unwrap()["role"] = json!("Analyst"),
            1 => {
                f.staff.get_mut(&1).unwrap()["contract"]["InContract"]["recruit_requests"] =
                    json!([2])
            }
            2 => {
                let old = f.staff.remove(&2).unwrap();
                f.staff.insert(7, old);
            }
            3 => {
                f.staff.get_mut(&2).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(90.)
            }
            4 => f.team["name"] = json!("Renamed"),
            _ => f.staff.get_mut(&1).unwrap()["name"] = json!("Someone else"),
        }
        assert!(run(&mut f, &mut s, Request::StaffConfirm { token, plan }).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn later_duty_change_blocks_staff_and_global_undo() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let token = apply(&mut f, &mut s, terms());
    f.staff.get_mut(&1).unwrap()["role"] = json!("Analyst");
    assert!(run(&mut f, &mut s, Request::StaffUndo { staff: 1, token }).is_err());
    assert!(run(&mut f, &mut s, Request::Undo).is_err());
    assert_eq!(f.write_attempts, 1);
}
#[test]
fn failed_skill_writes_reverse_completed_fields() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let before = f.staff.clone();
    let (token, plan) = review(&mut f, &mut s, skills()).unwrap();
    f.block_restoring = Some((1, json!(7)));
    assert!(run(&mut f, &mut s, Request::StaffConfirm { token, plan }).is_err());
    assert_eq!(f.staff, before);
    assert_eq!(f.write_attempts, 13);
    assert!(s.undo.is_none())
}

fn movement() -> Task {
    Task::Move((8, "Buyer".into()))
}
#[test]
fn staff_move_requires_reviewed_action_destination_and_exclusive_confirm() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let (token, plan) = review(&mut f, &mut s, movement()).unwrap();
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    let mut changed = plan.clone();
    changed.task = Task::Release;
    assert!(run(
        &mut f,
        &mut s,
        Request::StaffConfirm {
            token,
            plan: changed
        }
    )
    .is_err());
    f.destination.as_mut().unwrap()["name"] = json!("Other");
    assert!(run(&mut f, &mut s, Request::StaffConfirm { token, plan }).is_err());
    assert_eq!(f.write_attempts, 0);
    assert!(s.preview.is_none());
}
#[test]
fn head_coach_vacancy_rechecked_after_selection_and_review() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let (token, plan) = review(&mut f, &mut s, movement()).unwrap();
    let mut coach = f.staff[&1].clone();
    coach["contract"]["InContract"]["team_id"] = json!(8);
    f.staff.insert(3, coach);
    assert_eq!(
        run(&mut f, &mut s, Request::StaffConfirm { token, plan }).unwrap_err(),
        "head_coach_occupied"
    );
    assert_eq!(
        review(&mut f, &mut s, movement()).unwrap_err(),
        "head_coach_occupied"
    );
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn direct_move_preserves_terms_and_club_duties_and_consumes_old_undo() {
    for role in ["Scouter", "TrainingCoach", "HeadCoach", "Analyst"] {
        let mut f = fixture();
        let mut s = EditorState::default();
        f.staff.get_mut(&1).unwrap()["role"] = json!(role);
        let old = apply(&mut f, &mut s, skills());
        let mut expected = f.staff.clone();
        expected.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
        let unchanged = (f.team.clone(), f.destination.clone(), f.athletes.clone());
        apply(&mut f, &mut s, movement());
        assert_eq!(expected, f.staff);
        assert_eq!(
            unchanged,
            (f.team.clone(), f.destination.clone(), f.athletes.clone())
        );
        assert!(run(
            &mut f,
            &mut s,
            Request::StaffUndo {
                staff: 1,
                token: old
            }
        )
        .is_err());
        assert!(s.undo.is_none())
    }
}
#[test]
fn pending_offers_block_terms_move_and_release() {
    for key in ["transfer_requests", "recruit_requests"] {
        let mut f = fixture();
        let mut s = EditorState::default();
        f.staff.get_mut(&1).unwrap()["contract"]["InContract"][key] = json!([1]);
        for task in [terms(), movement(), Task::Release] {
            assert!(review(&mut f, &mut s, task).is_err())
        }
        assert_eq!(f.write_attempts, 0)
    }
}
#[test]
fn release_does_not_clear_athlete_lineup_and_free_staff_keep_ability_editing() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let before = f.team.clone();
    apply(&mut f, &mut s, Task::Release);
    let free = card(&mut f, &mut s);
    assert_eq!(f.team, before);
    assert_eq!(free.club, None);
    assert!(free.members.is_empty());
    assert!(s.undo.is_none());
    assert!(!free.available(10));
    assert!(review(&mut f, &mut s, movement()).is_err());
    assert!(review(&mut f, &mut s, Task::Release).is_err());
    let token = apply(&mut f, &mut s, skills());
    run(&mut f, &mut s, Request::StaffUndo { staff: 1, token }).unwrap();
    assert_eq!(card(&mut f, &mut s), free)
}
#[test]
fn stale_staff_profile_cannot_overwrite_a_newer_statistic() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let base = card(&mut f, &mut s);
    f.staff.get_mut(&1).unwrap()["stat"]["feedback"] = json!(49);
    let task = Task::Edit(vec![edit(0, json!(50), json!(1))]);
    assert!(run(
        &mut f,
        &mut s,
        Request::StaffPreview(Box::new(Plan { base, task }))
    )
    .is_err());
    assert_eq!(f.write_attempts, 0)
}
