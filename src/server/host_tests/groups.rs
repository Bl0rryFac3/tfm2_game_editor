use super::*;
use crate::bulk::{Plan, Rule, FIELDS, LIMIT, ROWS};
fn run(f: &mut Fixture, s: &mut EditorState, r: Request) -> Result<Response, String> {
    f.with_context(|ctx| s.handle(ctx, r))
}
fn open(f: &mut Fixture, s: &mut EditorState) -> Box<Plan> {
    let ids = f.athletes.keys().copied().collect();
    let Response::Group(players) = run(f, s, Request::Group(ids)).unwrap() else {
        panic!()
    };
    let mut rules = [None; FIELDS];
    rules[0] = Some(Rule::Adjust(55));
    rules[1] = Some(Rule::Set(0));
    Box::new(Plan { players, rules })
}
fn review(f: &mut Fixture, s: &mut EditorState, p: &Plan) -> u64 {
    let Response::GroupReview {
        token,
        page,
        total,
        cells,
    } = run(f, s, Request::GroupPreview(Box::new(p.clone()))).unwrap()
    else {
        panic!()
    };
    assert_eq!(page, 0);
    let all = p.cells();
    assert_eq!(total, all.len());
    assert_eq!(cells, all[..total.min(ROWS)]);
    token
}
fn confirm(f: &mut Fixture, s: &mut EditorState, p: &Plan, t: u64) -> Result<Response, String> {
    run(
        f,
        s,
        Request::GroupConfirm {
            plan: Box::new(p.clone()),
            token: t,
        },
    )
}
fn setup() -> (Fixture, EditorState) {
    let mut f = Fixture::with_full_attributes();
    f.team = json!({"name":"Trial"});
    (f, EditorState::default())
}
#[test]
fn changed_and_capped_values_roundtrip_including_literal_zero() {
    let (mut f, mut s) = setup();
    f.athletes.get_mut(&2).unwrap()["name"] = json!("Player 1");
    f.athletes.get_mut(&2).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let original = f.athletes.clone();
    let p = open(&mut f, &mut s);
    let token = review(&mut f, &mut s, &p);
    assert_eq!(p.cells()[2].capped, true);
    assert!(matches!(
        confirm(&mut f, &mut s, &p, token),
        Ok(Response::Applied { count: 4 })
    ));
    assert_eq!(f.athletes[&1]["stat"]["last_hit"], 95);
    assert_eq!(f.athletes[&2]["stat"]["last_hit"], 100);
    assert_eq!(f.athletes[&1]["stat"]["skill_avoid"], 0);
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
    assert!(run(
        &mut f,
        &mut s,
        Request::GroupUndo {
            token,
            ids: p.ids()
        }
    )
    .is_ok());
    assert_eq!(f.athletes, original);
    assert!(run(
        &mut f,
        &mut s,
        Request::GroupUndo {
            token,
            ids: p.ids()
        }
    )
    .is_err());
}
#[test]
fn explicit_ids_must_be_sorted_unique_complete_and_bounded() {
    let (mut f, mut s) = setup();
    for ids in [
        vec![],
        vec![1, 1],
        vec![2, 1],
        vec![1, 99],
        (1..=LIMIT + 1).collect(),
    ] {
        assert!(run(&mut f, &mut s, Request::Group(ids)).is_err());
    }
    let mut p = open(&mut f, &mut s);
    p.players.pop();
    assert!(run(&mut f, &mut s, Request::GroupPreview(p)).is_err());
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn retired_and_incomplete_players_block_whole_group() {
    for (k, v) in [
        ("retirement", json!("Retired")),
        ("stat", json!({"last_hit":30})),
        ("contract", json!({})),
    ] {
        let (mut f, mut s) = setup();
        f.athletes.get_mut(&2).unwrap()[k] = v;
        assert!(run(&mut f, &mut s, Request::Group(vec![1, 2])).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn invalid_recipes_never_create_a_review() {
    let (mut f, mut s) = setup();
    for rule in [
        None,
        Some(Rule::Set(101)),
        Some(Rule::Adjust(0)),
        Some(Rule::Adjust(-101)),
        Some(Rule::Adjust(i16::MAX)),
        Some(Rule::Set(11)),
    ] {
        let mut p = open(&mut f, &mut s);
        p.rules = [None; FIELDS];
        p.rules[1] = rule;
        assert!(run(&mut f, &mut s, Request::GroupPreview(p)).is_err());
        assert!(s.preview.is_none());
    }
}
#[test]
fn employer_or_clause_change_since_open_blocks_preview() {
    for key in ["team_id", "weekly_salary", "unrelated_offer"] {
        let (mut f, mut s) = setup();
        let p = open(&mut f, &mut s);
        f.athletes.get_mut(&2).unwrap()["contract"]["InContract"][key] = json!(555);
        assert!(run(&mut f, &mut s, Request::GroupPreview(p)).is_err());
        assert_eq!(f.write_attempts, 0);
    }
}
#[test]
fn no_op_player_still_bound_to_confirmation() {
    let (mut f, mut s) = setup();
    let mut p = open(&mut f, &mut s);
    p.rules = [None; FIELDS];
    p.rules[0] = Some(Rule::Set(40));
    let token = review(&mut f, &mut s, &p);
    assert_eq!(p.edits().len(), 1);
    assert_eq!(p.cells().len(), 2);
    f.athletes.get_mut(&1).unwrap()["stat"]["ego"] = json!(3);
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
    assert_eq!(f.write_attempts, 0)
}
#[test]
fn all_twelve_fields_require_sequential_complete_review() {
    let (mut f, mut s) = setup();
    let mut p = open(&mut f, &mut s);
    p.rules = [Some(Rule::Adjust(2)); FIELDS];
    let token = review(&mut f, &mut s, &p);
    assert!(run(&mut f, &mut s, Request::Apply { token }).is_err());
    assert!(run(&mut f, &mut s, Request::GroupPage { token, page: 2 }).is_err());
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
    assert_eq!(f.write_attempts, 0);
    for i in [1, 0, 1, 2] {
        let Response::GroupReview {
            cells, page, total, ..
        } = run(&mut f, &mut s, Request::GroupPage { token, page: i }).unwrap()
        else {
            panic!()
        };
        assert_eq!(page, i);
        assert_eq!(total, 24);
        assert_eq!(cells, p.cells()[i * ROWS..total.min((i + 1) * ROWS)]);
    }
    assert!(matches!(
        confirm(&mut f, &mut s, &p, token),
        Ok(Response::Applied { count: 24 })
    ));
}
#[test]
fn wrong_names_clubs_rules_or_token_never_confirm() {
    let (mut f, mut s) = setup();
    let p = open(&mut f, &mut s);
    let token = review(&mut f, &mut s, &p);
    assert!(confirm(&mut f, &mut s, &p, token + 1).is_err());
    for n in 0..3 {
        let mut q = p.clone();
        match n {
            0 => q.players[0].name = "Other".into(),
            1 => q.players[0].team = None,
            _ => q.rules[0] = None,
        }
        assert!(confirm(&mut f, &mut s, &q, token).is_err());
    }
    assert_eq!(f.write_attempts, 0);
}
#[test]
fn second_player_failure_rolls_back_first_player() {
    let (mut f, mut s) = setup();
    let original = f.athletes.clone();
    let p = open(&mut f, &mut s);
    let token = review(&mut f, &mut s, &p);
    f.reject_writes_to = Some(2);
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
    assert_eq!(f.athletes, original);
    assert!(s.undo.is_none());
    // The engine sends one complete stat object per player, then restores the first.
    assert_eq!(f.write_attempts, 3);
}
#[test]
fn failed_restore_warns_and_invalidates_history() {
    let (mut f, mut s) = setup();
    let p = open(&mut f, &mut s);
    let token = review(&mut f, &mut s, &p);
    f.reject_writes_to = Some(2);
    f.block_restoring = Some((1, f.athletes[&1]["stat"].clone()));
    assert_eq!(
        confirm(&mut f, &mut s, &p, token).unwrap_err(),
        "rollback_failed_restore_backup"
    );
    assert!(s.undo.is_none() && s.preview.is_none());
}
#[test]
fn stale_undo_cannot_cross_groups_or_overwrite_newer_contract() {
    let (mut f, mut s) = setup();
    let p = open(&mut f, &mut s);
    let token = review(&mut f, &mut s, &p);
    confirm(&mut f, &mut s, &p, token).unwrap();
    for ids in [vec![1], vec![2, 1], vec![1, 3]] {
        assert!(run(&mut f, &mut s, Request::GroupUndo { token, ids }).is_err())
    }
    assert!(run(
        &mut f,
        &mut s,
        Request::GroupUndo {
            token: token + 1,
            ids: p.ids()
        }
    )
    .is_err());
    f.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["team_id"] = json!(12);
    let keep = f.athletes.clone();
    assert!(run(
        &mut f,
        &mut s,
        Request::GroupUndo {
            token,
            ids: p.ids()
        }
    )
    .is_err());
    assert!(run(&mut f, &mut s, Request::Undo).is_err());
    assert_eq!(f.athletes, keep);
}
#[test]
fn maximum_selection_fits_wire_and_last_short_page() {
    let (mut f, mut s) = setup();
    for id in 3..=LIMIT {
        f.athletes.insert(id, f.athletes[&1].clone());
    }
    let mut p = open(&mut f, &mut s);
    p.rules = [Some(Rule::Set(80)); FIELDS];
    let token = review(&mut f, &mut s, &p);
    assert!(crate::protocol::encode_request(&Request::GroupConfirm {
        token,
        plan: p.clone()
    })
    .is_ok());
    let total = LIMIT * FIELDS;
    for page in 1..total.div_ceil(ROWS) {
        let Response::GroupReview { cells, .. } =
            run(&mut f, &mut s, Request::GroupPage { token, page }).unwrap()
        else {
            panic!()
        };
        assert_eq!(cells.len(), ROWS.min(total - page * ROWS));
    }
    assert!(matches!(
        confirm(&mut f, &mut s, &p, token),
        Ok(Response::Applied { count: 768 })
    ));
    assert!(run(
        &mut f,
        &mut s,
        Request::GroupUndo {
            token,
            ids: p.ids()
        }
    )
    .is_ok());
}

#[test]
fn p51_group_backtracking_relocks_confirmation_and_disallows_skips() {
    let (mut f, mut s) = setup();
    let mut p = open(&mut f, &mut s);
    p.rules = [Some(Rule::Adjust(2)); FIELDS];
    let token = review(&mut f, &mut s, &p);
    for page in [1, 2, 1] {
        run(&mut f, &mut s, Request::GroupPage { token, page }).unwrap();
    }
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
    assert_eq!(f.write_attempts, 0);
    run(&mut f, &mut s, Request::GroupPage { token, page: 0 }).unwrap();
    for page in [0, 2, usize::MAX] {
        assert!(run(&mut f, &mut s, Request::GroupPage { token, page }).is_err());
    }
    for page in [1, 2] {
        run(&mut f, &mut s, Request::GroupPage { token, page }).unwrap();
    }
    confirm(&mut f, &mut s, &p, token).unwrap();
    assert!(confirm(&mut f, &mut s, &p, token).is_err());
}
