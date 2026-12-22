use super::*;
use crate::protocol::{OfficePlan, OfficeReview, OfficeScope, OfficeTask, Subject};
use RecordKind::{Athlete, Staff, Team};
const A: Subject = Subject(Staff, 1);
const B: Subject = Subject(Team, 7);
fn fixture() -> Fixture {
    let mut f = assigned_staff("HeadCoach");
    let p = f.staff.get_mut(&1).unwrap();
    p["age"] = json!(36);
    for k in crate::staff::SKILLS {
        p["stat"][k] = json!(50)
    }
    p["contract"]["InContract"]["transfer_fee"] = json!(120.5);
    p["contract"]["InContract"]["start_date"] = json!("2026-01-01");
    let mut q = p.clone();
    q["role"] = json!("Scouter");
    f.staff.insert(2, q);
    f.team = json!({"name":"A","total_balance":15000.5,"salary_budget":5000.0,"transfer_budget":5000.5,"fan_count":123,"popularity":42,"fan_momentum":0,"fan_satisfaction":"Normal","sponsor_grade_score":74,"merchandise_products":[{"athlete_id":4,"product_type":"Kit","stock":20,"yearly_sales":1}],"extra":4});
    f
}
fn run(f: &mut Fixture, s: &mut EditorState, r: Request) -> Result<Response, String> {
    f.with_context(|ctx| s.handle_owned(ctx, r, Some(7)))
}
fn open(f: &mut Fixture, s: &mut EditorState, subject: Subject) -> OfficePlan {
    let Response::OfficeCard { ticket, .. } = run(f, s, Request::OfficeRead(subject)).unwrap()
    else {
        panic!()
    };
    OfficePlan {
        ticket,
        subject,
        scope: OfficeScope::One,
        task: OfficeTask::Fields(vec![]),
    }
}
fn fields(p: &mut OfficePlan, list: Vec<(&str, Value, Value)>) {
    p.task = OfficeTask::Fields(
        list.into_iter()
            .map(|(k, b, a)| Edit {
                kind: p.subject.0,
                id: p.subject.1,
                key: k.into(),
                before: b,
                after: a,
            })
            .collect(),
    )
}
fn preview(f: &mut Fixture, s: &mut EditorState, p: &OfficePlan) -> Box<OfficeReview> {
    let Response::OfficeReview(r) = run(f, s, Request::OfficePreview(Box::new(p.clone()))).unwrap()
    else {
        panic!()
    };
    r
}
fn apply(t: u64, p: &OfficePlan, acknowledged: bool) -> Request {
    Request::OfficeConfirm {
        token: t,
        plan: Box::new(p.clone()),
        acknowledged,
    }
}
fn undo(token: u64, subject: Subject, count: usize) -> Request {
    Request::OfficeUndo {
        token,
        subject,
        count,
    }
}
#[test]
fn staff_identity_and_previous_fee_roundtrip_leaves_player_and_assignments_intact() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let old = f.staff.clone();
    let a = f.athletes.clone();
    let mut p = open(&mut f, &mut s, A);
    fields(
        &mut p,
        vec![
            ("name", json!("Coach"), json!("새 코치")),
            ("age", json!(36), json!(40)),
            ("contract.transfer_fee", json!(120.5), json!(0.25)),
        ],
    );
    let r = preview(&mut f, &mut s, &p);
    assert_eq!(r.total, 3);
    assert!(run(&mut f, &mut s, Request::Apply { token: r.token }).is_err());
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    assert_eq!(f.staff[&1]["name"], "새 코치");
    assert_eq!(f.staff[&1]["age"], 40);
    assert_eq!(f.staff[&1]["contract"]["InContract"]["transfer_fee"], 0.25);
    for (who, n) in [(Subject(Team, 1), 3), (Subject(Staff, 2), 3), (A, 2)] {
        assert!(run(&mut f, &mut s, undo(r.token, who, n)).is_err())
    }
    run(&mut f, &mut s, undo(r.token, A, 3)).unwrap();
    assert_eq!(f.staff, old);
    assert_eq!(a, f.athletes);
    assert!(run(&mut f, &mut s, undo(r.token, A, 3)).is_err());
}
#[test]
fn owner_policy_and_derived_fields_are_preserved() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let Response::OfficeCard { detail, .. } = f
        .with_context(|ctx| s.handle_owned(ctx, Request::OfficeRead(B), Some(8)))
        .unwrap()
    else {
        panic!()
    };
    assert!(detail
        .fields
        .iter()
        .any(|v| v.key.ends_with(".stock") && !v.editable));
    assert!(detail
        .fields
        .iter()
        .any(|v| v.key == "team.combined_payroll" && !v.editable));
    let mut p = open(&mut f, &mut s, B);
    for key in [
        "team.sponsor_grade_score",
        "team.total_home_attendance",
        "team.combined_payroll",
        "team.merchandise_stock_total",
    ] {
        fields(&mut p, vec![(key, json!(74), json!(1))]);
        assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err())
    }
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn team_profile_and_independent_amounts_undo_without_linking() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let orig = f.team.clone();
    let mut p = open(&mut f, &mut s, B);
    fields(
        &mut p,
        vec![
            ("name", json!("A"), json!("A 0")),
            ("team.fan_count", json!(123), json!(0)),
            ("team.fan_momentum", json!(0), json!(-5)),
            ("team.fan_satisfaction", json!("Normal"), json!("Satisfied")),
            ("team.total_balance", json!(15000.5), json!(-12.75)),
        ],
    );
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    assert_eq!(f.team["total_balance"], -12.75);
    assert_eq!(f.team["salary_budget"], orig["salary_budget"]);
    assert_eq!(f.team["fan_momentum"], -5);
    run(&mut f, &mut s, undo(r.token, B, 5)).unwrap();
    assert_eq!(orig, f.team)
}
#[test]
fn prevent_employee_retargeting_between_open_preview_confirm_and_undo() {
    for phase in 0..3 {
        let mut f = fixture();
        let mut s = EditorState::default();
        let mut p = open(&mut f, &mut s, A);
        fields(&mut p, vec![("age", json!(36), json!(42))]);
        let change = |f: &mut Fixture| {
            f.staff.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8)
        };
        if phase == 0 {
            change(&mut f);
            assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p))).is_err());
            continue;
        }
        let r = preview(&mut f, &mut s, &p);
        if phase == 1 {
            change(&mut f);
            assert!(run(&mut f, &mut s, apply(r.token, &p, false)).is_err());
            assert_eq!(f.write_attempts, 0);
            continue;
        }
        run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
        change(&mut f);
        assert!(run(&mut f, &mut s, undo(r.token, A, 1)).is_err());
        assert_eq!(f.staff[&1]["age"], 42)
    }
}
#[test]
fn free_agent_can_change_identity_but_has_no_club_or_agreement_actions() {
    let mut f = fixture();
    let mut s = EditorState::default();
    f.staff.get_mut(&1).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let mut p = open(&mut f, &mut s, A);
    fields(&mut p, vec![("age", json!(36), json!(40))]);
    p.scope = OfficeScope::Club(7);
    assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    p.scope = OfficeScope::One;
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    assert_eq!(f.staff[&1]["age"], 40)
}
#[test]
fn club_batch_needs_all_pages_and_fresh_consent() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, A);
    p.scope = OfficeScope::Club(7);
    p.task = OfficeTask::Section(SectionBatchAction::Adjust(-100));
    let old = f.staff.clone();
    let r = preview(&mut f, &mut s, &p);
    assert_eq!((r.scoped, r.affected, r.total), (2, 2, 20));
    assert!(run(
        &mut f,
        &mut s,
        Request::OfficePage {
            token: r.token,
            page: 2
        }
    )
    .is_err());
    assert!(run(&mut f, &mut s, apply(r.token, &p, true)).is_err());
    for ack in [false, true] {
        let r = preview(&mut f, &mut s, &p);
        for page in [1, 0, 1, 2] {
            let Response::OfficeReview(n) = run(
                &mut f,
                &mut s,
                Request::OfficePage {
                    token: r.token,
                    page,
                },
            )
            .unwrap() else {
                panic!()
            };
            assert_eq!(n.page, page)
        }
        let result = run(&mut f, &mut s, apply(r.token, &p, ack));
        if !ack {
            assert!(result.is_err());
            assert_eq!(old, f.staff);
            continue;
        }
        result.unwrap();
        assert_eq!(f.staff[&2]["stat"]["banpick"], 1);
        run(&mut f, &mut s, undo(r.token, A, 20)).unwrap();
        assert_eq!(old, f.staff);
    }
}
#[test]
fn checked_ids_and_partial_failures_never_leave_half_a_batch() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, A);
    fields(&mut p, vec![("age", json!(36), json!(18))]);
    for ids in [vec![1, 1], vec![1, 19], vec![], vec![2, 1]] {
        p.scope = OfficeScope::Checked(ids);
        assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err())
    }
    let old = f.staff.clone();
    p.scope = OfficeScope::Checked(vec![1, 2]);
    let r = preview(&mut f, &mut s, &p);
    f.reject_writes_to = Some(2);
    assert!(run(&mut f, &mut s, apply(r.token, &p, true)).is_err());
    assert_eq!(old, f.staff);
    assert!(f.write_attempts >= 3);
}
#[test]
fn staff_offer_and_other_record_kinds_cannot_use_the_fee_path() {
    let mut f = fixture();
    let mut s = EditorState::default();
    // Players have a card too, but the independent staff fee path stays closed.
    let mut player = open(&mut f, &mut s, PLAYER);
    fields(
        &mut player,
        vec![("contract.transfer_fee", json!(125), json!(10.0))],
    );
    reject(&mut f, &mut s, &player);
    f.staff.get_mut(&1).unwrap()["contract"]["InContract"]["transfer_requests"] = json!([{}]);
    let mut p = open(&mut f, &mut s, A);
    for key in [
        "contract.transfer_fee",
        "contract.weekly_salary",
        "staff.role",
    ] {
        fields(&mut p, vec![(key, json!(120.5), json!(10.0))]);
        assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err())
    }
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn three_budget_rule_is_explicit_and_cannot_change_scouting() {
    let mut f = fixture();
    let mut s = EditorState::default();
    f.team["scout_budget"] = json!(902.5);
    let old = f.team.clone();
    let mut p = open(&mut f, &mut s, B);
    p.task = OfficeTask::Section(SectionBatchAction::Max);
    assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    p.task = OfficeTask::Section(SectionBatchAction::Set(23000));
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, true)).unwrap();
    assert_eq!(f.team["scout_budget"], 902.5);
    assert_eq!(f.team["salary_budget"], 23000.0);
    run(&mut f, &mut s, undo(r.token, B, 3)).unwrap();
    assert_eq!(f.team, old)
}

#[test]
fn cannot_send_a_stale_origin_to_a_group_excluding_the_origin() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, A);
    p.scope = OfficeScope::Checked(vec![2]);
    fields(&mut p, vec![("age", json!(42), json!(40))]);
    assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    fields(&mut p, vec![("age", json!(36), json!(40))]);
    let r = preview(&mut f, &mut s, &p);
    assert_eq!((r.total, r.lines[0].edit.id), (1, 2));
    run(&mut f, &mut s, apply(r.token, &p, true)).unwrap();
    assert_eq!(f.staff[&1]["age"], 36);
    assert_eq!(f.staff[&2]["age"], 40);
    f.staff.get_mut(&1).unwrap()["role"] = json!("Analyst");
    assert!(run(&mut f, &mut s, undo(r.token, A, 1)).is_err());
    assert_eq!(f.staff[&2]["age"], 40);
}
#[test]
fn section_rules_require_valid_offsets_and_stable_club_membership() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, A);
    p.scope = OfficeScope::Club(7);
    for n in [-101, 0, 101] {
        p.task = OfficeTask::Section(SectionBatchAction::Adjust(n));
        assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    }
    p.task = OfficeTask::Section(SectionBatchAction::Adjust(-1));
    let r = preview(&mut f, &mut s, &p);
    for page in 1..=r.last() {
        run(
            &mut f,
            &mut s,
            Request::OfficePage {
                token: r.token,
                page,
            },
        )
        .unwrap();
    }
    f.staff.insert(4, f.staff[&2].clone());
    assert!(run(&mut f, &mut s, apply(r.token, &p, true)).is_err());
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn owner_product_stock_and_price_restore_other_products_and_unknown_fields() {
    let mut f = fixture();
    let mut s = EditorState::default();
    f.team["merchandise_products"][0]["sell_price"] = json!(100.25);
    f.team["merchandise_products"][0]["extra"] = json!({"season":3});
    f.team["merchandise_products"]
        .as_array_mut()
        .unwrap()
        .push(json!({"athlete_id":6,"product_type":"Kit","stock":53}));
    let old = f.team.clone();
    let mut p = open(&mut f, &mut s, B);
    fields(
        &mut p,
        vec![
            ("team.merchandise.224b697422.4.stock", json!(20), json!(0)),
            (
                "team.merchandise.224b697422.4.sell_price",
                json!(100.25),
                json!(231.125),
            ),
        ],
    );
    let r = preview(&mut f, &mut s, &p);
    assert_eq!(r.total, 2);
    assert!(r.lines.iter().all(|l| l.label.ends_with("|Kit #4")));
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    let mut expected = old.clone();
    expected["merchandise_products"][0]["stock"] = json!(0);
    expected["merchandise_products"][0]["sell_price"] = json!(231.125);
    assert_eq!(expected, f.team);
    assert!(f
        .with_context(|ctx| s.handle_owned(ctx, undo(r.token, B, 2), Some(8)))
        .is_err());
    run(&mut f, &mut s, undo(r.token, B, 2)).unwrap();
    assert_eq!(old, f.team);
}

#[test]
fn ambiguous_product_added_after_preview_blocks_confirmation() {
    let mut f = fixture();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, B);
    fields(
        &mut p,
        vec![("team.merchandise.224b697422.4.stock", json!(20), json!(4))],
    );
    let r = preview(&mut f, &mut s, &p);
    let dup = f.team["merchandise_products"][0].clone();
    f.team["merchandise_products"]
        .as_array_mut()
        .unwrap()
        .push(dup);
    assert!(run(&mut f, &mut s, apply(r.token, &p, false)).is_err());
    assert_eq!(f.write_attempts, 0);
}

const PLAYER: Subject = Subject(Athlete, 1);
fn players() -> Fixture {
    let mut f = Fixture::with_full_attributes();
    f.team = json!({"name":"Rapid"});
    for (&id, p) in &mut f.athletes {
        p["initial_stat"] = json!({"language":{"0":100}});
        p["stat"]["language"] = json!({"0":100,"1":50,"19":37});
        p["training_exp"] = json!({"language_by_region":{"2":45}});
        p["champion_proficiency"] = json!({"monk":{"value":791,"floor":id*300,"future":1},"other":{"value":640,"floor":400}});
        p["trait_values"] = json!({"0":37,"1":0,"76":12});
    }
    f
}
fn reject(f: &mut Fixture, s: &mut EditorState, p: &OfficePlan) {
    assert!(run(f, s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    assert_eq!(f.write_attempts, 0);
}
fn mastery_plan(p: &mut OfficePlan, action: SectionBatchAction) {
    p.task = OfficeTask::PlayerRule {
        champions: Some(vec!["mastery.monk".into()]),
        action,
    };
}
#[test]
fn player_zero_absence_and_explicit_removal_are_distinct_and_reversible() {
    let mut f = players();
    let old = f.athletes.clone();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, PLAYER);
    fields(&mut p, vec![("language.0", json!(100), Value::Null)]);
    reject(&mut f, &mut s, &p);
    fields(
        &mut p,
        vec![
            ("language.2", Value::Null, json!(0)),
            ("language.1", json!(50), Value::Null),
            ("age", json!(25), json!(26)),
        ],
    );
    let r = preview(&mut f, &mut s, &p);
    assert_eq!(r.total, 3);
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    assert_eq!(
        f.athletes[&1]["stat"]["language"],
        json!({"0":100,"2":0,"19":37})
    );
    assert_eq!(f.athletes[&1]["training_exp"], old[&1]["training_exp"]);
    run(&mut f, &mut s, undo(r.token, p.subject, r.total)).unwrap();
    assert_eq!(f.athletes, old);
}
#[test]
fn player_signed_aliases_cannot_double_write_or_change_agreements() {
    let mut f = players();
    let old = f.athletes.clone();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, PLAYER);
    fields(
        &mut p,
        vec![("contract.transfer_fee", json!(125), json!(14))],
    );
    reject(&mut f, &mut s, &p);
    fields(
        &mut p,
        vec![
            ("trait.aggressive_play", json!(37), json!(-50)),
            ("trait.defensive_play", json!(-37), json!(50)),
        ],
    );
    reject(&mut f, &mut s, &p);
    fields(
        &mut p,
        vec![("trait.defensive_play", json!(-37), json!(50))],
    );
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, false)).unwrap();
    assert_eq!(f.athletes[&1]["trait_values"]["0"], json!(-50));
    run(&mut f, &mut s, undo(r.token, p.subject, r.total)).unwrap();
    assert_eq!(f.athletes, old);
}
#[test]
fn player_mastery_review_respects_each_floor_unknown_fields_and_exact_undo() {
    let mut f = players();
    let old = f.athletes.clone();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, PLAYER);
    p.scope = OfficeScope::Checked(vec![1, 2]);
    mastery_plan(&mut p, SectionBatchAction::Set(599));
    reject(&mut f, &mut s, &p);
    mastery_plan(&mut p, SectionBatchAction::Adjust(-500));
    let r = preview(&mut f, &mut s, &p);
    assert_eq!(r.total, 2);
    for l in &r.lines {
        assert_eq!(l.floor, l.edit.after.as_i64());
    }
    assert!(run(&mut f, &mut s, apply(r.token, &p, false)).is_err());
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, true)).unwrap();
    for id in [1, 2] {
        let v = &f.athletes[&id]["champion_proficiency"];
        assert_eq!(v["monk"]["value"], json!(id * 300));
        assert_eq!(v["monk"]["future"], json!(1));
        assert_eq!(v["other"], old[&id]["champion_proficiency"]["other"]);
    }
    assert!(run(&mut f, &mut s, undo(r.token, A, r.total)).is_err());
    run(&mut f, &mut s, undo(r.token, p.subject, r.total)).unwrap();
    assert_eq!(f.athletes, old);
}
#[test]
fn player_unverified_champion_subsets_and_out_of_range_actions_never_expand() {
    let mut f = players();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, PLAYER);
    for keys in [
        vec![],
        vec!["stat.last_hit"],
        vec!["mastery.unknown"],
        vec!["mastery.monk"; 2],
        vec!["mastery.other", "mastery.monk"],
    ] {
        p.task = OfficeTask::PlayerRule {
            champions: Some(keys.into_iter().map(str::to_string).collect()),
            action: SectionBatchAction::Max,
        };
        reject(&mut f, &mut s, &p);
    }
    for n in [0, 1001, -1001, i64::MIN] {
        mastery_plan(&mut p, SectionBatchAction::Adjust(n));
        reject(&mut f, &mut s, &p);
    }
}
#[test]
fn roster_player_drift_cancels_confirmation_without_partial_writes() {
    for change in 0..5 {
        let mut f = players();
        let mut s = EditorState::default();
        let mut p = open(&mut f, &mut s, PLAYER);
        p.scope = OfficeScope::Club(7);
        mastery_plan(&mut p, SectionBatchAction::Max);
        let r = preview(&mut f, &mut s, &p);
        assert_eq!(r.scoped, 2);
        let q = f.athletes.get_mut(&2).unwrap();
        match change {
            0 => q["champion_proficiency"]["monk"]["floor"] = json!(700),
            1 => q["training_exp"]["language_by_region"]["2"] = json!(65),
            2 => q["contract"]["InContract"]["weekly_salary"] = json!(149),
            3 => q["name"] = json!("Different"),
            _ => {
                let new = q.clone();
                f.athletes.insert(3, new);
            }
        }
        assert!(run(&mut f, &mut s, apply(r.token, &p, true)).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn player_group_failure_rolls_back_and_keeps_outside_origin_unchanged() {
    let mut f = players();
    let old = f.athletes.clone();
    let mut s = EditorState::default();
    let mut p = open(&mut f, &mut s, PLAYER);
    p.scope = OfficeScope::Checked(vec![1, 2]);
    fields(&mut p, vec![("stat.last_hit", json!(40), json!(93))]);
    let r = preview(&mut f, &mut s, &p);
    f.reject_writes_to = Some(2);
    assert!(run(&mut f, &mut s, apply(r.token, &p, true)).is_err());
    assert_eq!(f.athletes, old);
    f.reject_writes_to = None;
    assert!(run(&mut f, &mut s, Request::OfficePreview(Box::new(p.clone()))).is_err());
    p.ticket = open(&mut f, &mut s, PLAYER).ticket;
    p.scope = OfficeScope::Checked(vec![2]);
    let r = preview(&mut f, &mut s, &p);
    run(&mut f, &mut s, apply(r.token, &p, true)).unwrap();
    assert_eq!(f.stat(2), &json!(93));
    assert_eq!(f.athletes[&1], old[&1]);
    f.athletes.get_mut(&2).unwrap()["champion_proficiency"]["monk"]["floor"] = json!(640);
    assert!(run(&mut f, &mut s, undo(r.token, p.subject, r.total)).is_err());
    assert_eq!(f.stat(2), &json!(93));
}
