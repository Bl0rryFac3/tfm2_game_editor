use super::*;

fn preview(editor: &mut EditorState, f: &mut Fixture, edits: Vec<Edit>) -> u64 {
    let count = edits.len();
    f.with_context(|ctx| {
        preview_token(
            editor.handle(ctx, Request::Preview { edits }).unwrap(),
            count,
        )
    })
}
fn issue(editor: &mut EditorState, f: &mut Fixture, command: Request) -> Result<Response, String> {
    f.with_context(|ctx| editor.handle(ctx, command))
}

#[test]
fn sponsor_totals_are_read_only_and_never_substitute_a_legacy_counter() {
    let mut f = Fixture::with_players();
    f.team = json!({"name":"Example","sponsor_grade":"B","sponsor_grade_score":6721,"sponsor_score":444});
    let mut editor = EditorState::default();
    let Response::Detail(d) = issue(
        &mut editor,
        &mut f,
        Request::Detail {
            kind: RecordKind::Team,
            id: 7,
        },
    )
    .unwrap() else {
        panic!()
    };
    for (key, value) in [
        ("team.sponsor_grade", json!("B")),
        ("team.sponsor_grade_score", json!(6721)),
    ] {
        let field = d.fields.iter().find(|x| x.key == key).unwrap();
        assert_eq!(field.value, value);
        assert!(!field.editable);
        let edit = Edit {
            kind: RecordKind::Team,
            id: 7,
            key: key.into(),
            before: value,
            after: json!(99),
        };
        assert_eq!(
            issue(&mut editor, &mut f, Request::Preview { edits: vec![edit] }).unwrap_err(),
            "field_read_only"
        );
    }
    assert!(!d.fields.iter().any(|x| x.key == "team.sponsor_score"));
    f.team = json!({"name":"Missing","sponsor_grade":3,"sponsor_grade_score":"6721","sponsor_score":444});
    f.with_context(|ctx| {
        let detail = records::detail(ctx, RecordKind::Team, 7).unwrap();
        assert!(detail.fields.iter().all(|x| !x.key.contains("sponsor")));
    });
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn oversized_request_with_valid_history_leaves_undo_and_no_applicable_token() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    let first = preview(&mut editor, &mut f, vec![stat_edit(1, 40, 42)]);
    issue(&mut editor, &mut f, Request::Apply { token: first }).unwrap();
    let token = preview(&mut editor, &mut f, vec![stat_edit(1, 42, 44)]);
    let oversized = Request::Preview {
        edits: vec![stat_edit(1, 42, 51); MAX_EDITS + 1],
    };
    assert_eq!(
        issue(&mut editor, &mut f, oversized).unwrap_err(),
        "too_many_edits"
    );
    assert_eq!(
        issue(&mut editor, &mut f, Request::Apply { token }).unwrap_err(),
        "preview_expired"
    );
    assert_eq!(f.write_attempts, 1);
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!(*f.stat(1), 40);
}

#[test]
fn late_transfer_invalidates_drafts_review_and_undo_even_with_same_value() {
    let mut editor = EditorState::default();
    let mut f = Fixture::with_players();
    let token = preview(&mut editor, &mut f, vec![stat_edit(1, 40, 41)]);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    let token = preview(&mut editor, &mut f, vec![stat_edit(1, 41, 42)]);
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
    let draft = Request::DraftPreview {
        drafts: vec![(stat_edit(1, 41, 43), Some(7))],
    };
    for req in [Request::Apply { token }, draft, Request::Undo] {
        assert_eq!(
            issue(&mut editor, &mut f, req).unwrap_err(),
            "stale_preview"
        );
    }
    assert_eq!(f.write_attempts, 1);
    assert_eq!(*f.stat(1), 41);
}

#[test]
fn matching_wage_on_a_new_contract_is_not_the_original_agreement() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    let wages = || Request::SalaryPreview {
        min: Some(20),
        max: None,
    };
    let token = preview_token(issue(&mut editor, &mut f, wages()).unwrap(), 1);
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["end_date"] = json!("2027-12-31");
    assert_eq!(
        issue(&mut editor, &mut f, Request::Apply { token }).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.write_attempts, 0);
    let token = preview_token(issue(&mut editor, &mut f, wages()).unwrap(), 1);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["end_date"] = json!("2028-12-31");
    assert_eq!(
        issue(&mut editor, &mut f, Request::Undo).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.wage(1), &json!(20.0));
}

#[test]
fn rejected_after_write_restores_the_failed_field_and_all_prior_targets() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    let original = f.athletes.clone();
    let token = preview(
        &mut editor,
        &mut f,
        vec![stat_edit(1, 40, 41), stat_edit(2, 60, 61)],
    );
    f.reject_after_write = Some(2);
    assert_eq!(
        issue(&mut editor, &mut f, Request::Apply { token }).unwrap_err(),
        "readback_mismatch_restored"
    );
    assert_eq!(f.athletes, original);
    assert_eq!(f.write_attempts, 4);
    assert!(editor.undo.is_none() && editor.preview.is_none());
}

#[test]
fn failed_restore_clears_older_undo_and_demands_a_backup() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    let token = preview(&mut editor, &mut f, vec![stat_edit(1, 40, 41)]);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    let token = preview(
        &mut editor,
        &mut f,
        vec![stat_edit(1, 41, 42), stat_edit(2, 60, 61)],
    );
    f.reject_writes_to = Some(2);
    f.block_restoring = Some((1, json!(41)));
    assert_eq!(
        issue(&mut editor, &mut f, Request::Apply { token }).unwrap_err(),
        "rollback_failed_restore_backup"
    );
    assert_eq!(f.stat(1), &json!(42));
    assert_eq!(
        issue(&mut editor, &mut f, Request::Undo).unwrap_err(),
        "nothing_to_undo"
    );
}

#[test]
fn rejected_undo_restores_applied_state_then_allows_one_retry() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    let original = f.athletes.clone();
    let token = preview(
        &mut editor,
        &mut f,
        vec![stat_edit(1, 40, 41), stat_edit(2, 60, 61)],
    );
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    let applied = f.athletes.clone();
    f.reject_writes_to = Some(1);
    assert_eq!(
        issue(&mut editor, &mut f, Request::Undo).unwrap_err(),
        "game_rejected_edit"
    );
    assert_eq!(f.athletes, applied);
    f.reject_writes_to = None;
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!(f.athletes, original);
    assert_eq!(
        issue(&mut editor, &mut f, Request::Undo).unwrap_err(),
        "nothing_to_undo"
    );
}

#[test]
fn invalid_position_or_range_never_reaches_the_first_write() {
    let mut f = Fixture::with_players();
    let p = f.athletes.get_mut(&1).unwrap();
    p["stat"] = json!({"top":80,"mid":70,"support":0,"bottom":0,"jungle":0});
    p["hidden"] = json!({"stamina_recovery_min":10,"stamina_recovery_max":40});
    let edit = |key: &str, a, b| Edit {
        key: key.into(),
        ..stat_edit(1, a, b)
    };
    let mut editor = EditorState::default();
    for (edits, error) in [
        (
            vec![
                edit("position.support", 0, 75),
                edit("position.bottom", 0, 44),
            ],
            "max_three_positions",
        ),
        (
            vec![
                edit("hidden.stamina_recovery_min", 10, 28),
                edit("hidden.stamina_recovery_max", 40, 26),
            ],
            "invalid_stamina_range",
        ),
    ] {
        assert_eq!(
            issue(&mut editor, &mut f, Request::Preview { edits }).unwrap_err(),
            error
        );
        assert!(editor.preview.is_none());
    }
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn position_swap_and_paired_range_move_are_order_independent_and_reversible() {
    let mut f = Fixture::with_players();
    let p = f.athletes.get_mut(&1).unwrap();
    p["stat"] = json!({"top":80,"mid":70,"support":0,"bottom":0,"jungle":30});
    p["hidden"] = json!({"stamina_recovery_min":10,"stamina_recovery_max":40});
    let edit = |key: &str, a, b| Edit {
        key: key.into(),
        ..stat_edit(1, a, b)
    };
    let mut editor = EditorState::default();
    let original = f.athletes.clone();
    for reverse in [false, true] {
        let mut edits = vec![
            edit("position.support", 0, 75),
            edit("position.mid", 70, 0),
            edit("hidden.stamina_recovery_min", 10, 50),
            edit("hidden.stamina_recovery_max", 40, 60),
        ];
        if reverse {
            edits.reverse();
        }
        let token = preview(&mut editor, &mut f, edits);
        issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
        assert_eq!(f.athletes[&1]["stat"]["support"], 75);
        assert_eq!(f.athletes[&1]["hidden"]["stamina_recovery_min"], 50);
        issue(&mut editor, &mut f, Request::Undo).unwrap();
        assert_eq!(f.athletes, original);
    }
}

#[test]
fn approval_and_counteroffer_cannot_be_bypassed_by_a_transfer_to_the_same_club() {
    for (state, error) in [
        ("Waiting", "offer_reply_in_news"),
        ("PendingFinalApproval", "offer_final_approval"),
    ] {
        let mut f = transfer_fixture();
        let mut editor = EditorState::default();
        f.athletes.get_mut(&1).unwrap()["contract"] = manager_offer(true, state);
        for req in [
            Request::TransferPreview {
                athlete: 1,
                team: 7,
            },
            Request::PaidTransferPreview {
                athlete: 1,
                team: 7,
                fee: 0.0,
            },
        ] {
            assert_eq!(issue(&mut editor, &mut f, req).unwrap_err(), error);
        }
        assert!(f.transfers.is_empty() && editor.preview.is_none());
        assert_eq!(f.write_attempts, 0);
    }
}

#[test]
fn release_review_is_read_only_and_a_new_bid_cancels_both_writes() {
    let mut f = starter_fixture();
    let mut editor = EditorState::default();
    let token = preview_starter(&mut f, &mut editor);
    assert_eq!(f.write_attempts, 0);
    f.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["recruit_requests"] =
        json!([{"team_id":9}]);
    let old = f.athletes.clone();
    assert_eq!(
        issue(&mut editor, &mut f, Request::ConfirmReview { token }).unwrap_err(),
        "stale_preview"
    );
    assert_eq!(
        issue(
            &mut editor,
            &mut f,
            Request::ReleasePreview {
                kind: RecordKind::Athlete,
                id: 1
            }
        )
        .unwrap_err(),
        "release_pending_offers"
    );
    assert_eq!(f.athletes, old);
    assert_eq!(f.team["last_starting"][0], 1);
    assert_eq!(f.write_attempts, 0);
}

#[test]
fn completed_transfer_with_a_rejected_wage_is_never_reported_as_full_success() {
    let mut f = transfer_fixture();
    let mut editor = EditorState {
        signing_policy: Some(SigningPolicy {
            min: Some(25),
            max: None,
        }),
        ..Default::default()
    };
    let token = preview_token(paid_preview(&mut f, &mut editor), 5);
    f.reject_writes_to = Some(1);
    assert_eq!(
        issue(&mut editor, &mut f, Request::ConfirmReview { token }).unwrap_err(),
        "transfer_wage_failed"
    );
    assert_eq!(f.transfers.len(), 1);
    assert_eq!(f.athletes[&1]["contract"]["InContract"]["team_id"], 8);
    assert_eq!(f.team["last_starting"][0], Value::Null);
    assert_eq!(
        issue(&mut editor, &mut f, Request::ConfirmReview { token }).unwrap_err(),
        "preview_expired"
    );
    assert!(editor.undo.is_none());
}

#[test]
fn roster_review_apply_snapshot_and_scoped_undo_round_trip() {
    let mut f = Fixture::with_full_attributes();
    f.team = json!({"name":"Test Club"});
    let mut editor = EditorState::default();
    let load = |editor: &mut EditorState, f: &mut Fixture| {
        let Response::Roster(snapshot) = issue(
            editor,
            f,
            Request::Roster {
                player: Some(1),
                club: None,
                navigating: false,
            },
        )
        .unwrap() else {
            panic!()
        };
        snapshot
    };
    let original = f.athletes.clone();
    let initial = load(&mut editor, &mut f);
    assert_eq!(initial.team_id, Some(7));
    let player = initial.members.iter().find(|p| p.id == 1).unwrap();
    let drafts = records::PLAYER_STATS
        .iter()
        .enumerate()
        .map(|(i, k)| {
            (
                Edit {
                    kind: RecordKind::Athlete,
                    id: 1,
                    key: format!("stat.{k}"),
                    before: json!(player.skills[i].unwrap()),
                    after: json!(100 - i),
                },
                initial.team_id,
            )
        })
        .collect();
    let result = issue(&mut editor, &mut f, Request::DraftPreview { drafts }).unwrap();
    let Response::Preview {
        token,
        changes,
        pages,
        total,
        affected,
        ..
    } = result
    else {
        panic!()
    };
    assert_eq!((changes.len(), total, pages, affected), (12, 12, 1, 1));
    for (i, c) in changes.iter().enumerate() {
        assert_eq!(c.label, format!("field.stat.{}", records::PLAYER_STATS[i]));
        assert_eq!(c.before, json!(player.skills[i]));
        assert_eq!(c.after, json!(100 - i));
    }
    assert_eq!(f.athletes, original);
    assert!(matches!(
        issue(&mut editor, &mut f, Request::Apply { token }),
        Ok(Response::Applied { count: 12 })
    ));
    let after = load(&mut editor, &mut f);
    assert_eq!(
        after.members.iter().find(|m| m.id == 1).unwrap().skills,
        std::array::from_fn(|i| Some(100 - i as u8))
    );
    assert_eq!(f.athletes[&2], original[&2]);
    assert_eq!(f.athletes[&1]["stat"]["top"], 70);
    assert!(issue(
        &mut editor,
        &mut f,
        Request::RosterUndo { player: 2, token }
    )
    .is_err());
    assert!(issue(
        &mut editor,
        &mut f,
        Request::RosterUndo {
            player: 1,
            token: token + 1
        }
    )
    .is_err());
    assert!(matches!(
        issue(
            &mut editor,
            &mut f,
            Request::RosterUndo { player: 1, token }
        ),
        Ok(Response::Applied { count: 12 })
    ));
    assert_eq!(f.athletes, original);
    assert!(issue(
        &mut editor,
        &mut f,
        Request::RosterUndo { player: 1, token }
    )
    .is_err());
}

#[test]
fn roster_undo_cannot_reverse_later_writes_or_an_entire_squad() {
    let mut f = Fixture::with_full_attributes();
    let mut editor = EditorState::default();
    let old = preview(&mut editor, &mut f, vec![stat_edit(1, 40, 49)]);
    issue(&mut editor, &mut f, Request::Apply { token: old }).unwrap();
    let second = preview(&mut editor, &mut f, vec![stat_edit(1, 49, 54)]);
    issue(&mut editor, &mut f, Request::Apply { token: second }).unwrap();
    assert!(issue(
        &mut editor,
        &mut f,
        Request::RosterUndo {
            player: 1,
            token: old
        }
    )
    .is_err());
    assert_eq!(f.stat(1), &json!(54));
    let group = preview(
        &mut editor,
        &mut f,
        vec![stat_edit(1, 54, 70), stat_edit(2, 60, 70)],
    );
    issue(&mut editor, &mut f, Request::Apply { token: group }).unwrap();
    assert!(issue(
        &mut editor,
        &mut f,
        Request::RosterUndo {
            player: 1,
            token: group
        }
    )
    .is_err());
    assert_eq!((f.stat(1), f.stat(2)), (&json!(70), &json!(70)));
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!((f.stat(1), f.stat(2)), (&json!(54), &json!(60)));
}

#[test]
fn free_agent_roster_edit_checks_unattached_status_on_undo() {
    let mut f = Fixture::with_full_attributes();
    f.athletes.get_mut(&1).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let mut editor = EditorState::default();
    let Response::Roster(s) = issue(
        &mut editor,
        &mut f,
        Request::Roster {
            player: Some(1),
            club: Some(7),
            navigating: false,
        },
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!((s.team_id, s.members.len()), (None, 1));
    let resp = issue(
        &mut editor,
        &mut f,
        Request::DraftPreview {
            drafts: vec![(stat_edit(1, 40, 99), s.team_id)],
        },
    )
    .unwrap();
    let token = preview_token(resp, 1);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    f.athletes.get_mut(&1).unwrap()["contract"] =
        json!({"InContract":{"team_id":7,"weekly_salary":1}});
    assert_eq!(
        issue(
            &mut editor,
            &mut f,
            Request::RosterUndo { player: 1, token }
        )
        .unwrap_err(),
        "stale_preview"
    );
    assert_eq!(f.stat(1), &json!(99));
}

#[path="design_a.rs"]
mod design_a;

mod dashboard {
    use super::*;
    fn squad() -> Fixture {
        let mut f = Fixture::with_full_attributes();
        f.team = json!({"name":"Custom Club"});
        f
    }
    fn read(f:&mut Fixture, player:Option<usize>, club:Option<usize>) -> Result<Box<crate::roster::Snapshot>,String> {
        let mut editor=EditorState::default();
        let Response::Roster(data)=issue(&mut editor,f,Request::Roster{player,club,navigating:false})? else {panic!()};
        Ok(data)
    }
    #[test]
    fn starts_with_the_active_club_and_a_deterministic_athlete(){
        let mut f=squad();
        let before=f.athletes.clone();
        let data=read(&mut f,None,Some(7)).unwrap();
        assert_eq!((data.id,data.team_id,data.team.as_str()),(1,Some(7),"Custom Club"));
        assert_eq!(data.members[0].skills[0],Some(40));
        assert_eq!(before,f.athletes);
        assert!(data.crest.is_none() && data.avatar.is_none());
    }
    #[test]
    fn no_club_no_players_and_unknown_teams_never_select_an_unrelated_player(){
        let mut f=squad();
        f.destination=Some(json!({"name":"New Club"}));
        for club in [None,Some(8),Some(90)] {
            assert!(read(&mut f,None,club).is_err())
        }
        assert!(read(&mut f,Some(99),Some(7)).is_err());
    }
    #[test]
    fn retirement_or_missing_stats_skip_only_on_automatic_entry(){
        for key in ["stat","retirement"]{
            let mut f=squad();
            f.athletes.get_mut(&1).unwrap()[key]=if key=="stat" {json!({})}else{json!("Retired")};
            f.staff.insert(1,json!({"name":"Player 1"}));
            assert!(read(&mut f,Some(1),Some(7)).is_err());
            let data=read(&mut f,None,Some(7)).unwrap();
            assert_eq!((data.id,data.members.len()),(2,1));
        }
    }
    #[test]
    fn explicit_id_follows_the_live_employer_then_free_agency(){
        let mut f=squad();
        f.destination=Some(json!({"name":"New Club"}));
        f.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["team_id"]=json!(8);
        let data=read(&mut f,Some(2),Some(7)).unwrap();
        assert_eq!((data.id,data.team_id,data.members.len()),(2,Some(8),1));
        f.athletes.get_mut(&2).unwrap()["contract"]=json!("FreeAgent");
        let data=read(&mut f,Some(2),Some(7)).unwrap();
        assert_eq!((data.id,data.team_id,data.members.len()),(2,None,1));
    }
    #[test]
    fn squad_cap_is_inclusive_and_never_truncates_a_larger_group(){
        let mut f=squad();
        for id in 3..=128 {f.athletes.insert(id,f.athletes[&1].clone());}
        assert_eq!(read(&mut f,None,Some(7)).unwrap().members.len(),128);
        f.athletes.insert(129,f.athletes[&1].clone());
        assert!(read(&mut f,None,Some(7)).is_err());
    }
}

#[test]
fn p43_single_draft_uses_the_verified_id_even_for_a_numeric_name() {
    let mut f = Fixture::with_players();
    f.athletes.get_mut(&1).unwrap()["name"] = json!("13");
    let mut editor = EditorState::default();
    let request = Request::DraftPreview { drafts: vec![(stat_edit(1, 40, 60), Some(7))] };
    let Response::Preview { changes, token, .. } = issue(&mut editor, &mut f, request).unwrap() else { panic!() };
    assert_eq!(changes[0].name, "#1 13");
    assert_eq!(f.write_attempts, 0);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    assert_eq!([f.stat(1), f.stat(2)], [&json!(60), &json!(60)]);
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!([f.stat(1), f.stat(2)], [&json!(40), &json!(60)]);
}

#[test]
fn p43_one_remaining_bulk_change_uses_the_actual_record_not_the_first_selection() {
    let mut f = Fixture::with_players();
    for p in f.athletes.values_mut() { p["name"] = json!("Twin"); }
    let mut editor = EditorState::default();
    let request = Request::BulkPreview { kind: RecordKind::Athlete, ids: vec![1, 2],
        key: "stat.last_hit".into(), after: json!(40) };
    let Response::Preview { changes, affected, token, .. } = issue(&mut editor, &mut f, request).unwrap() else { panic!() };
    assert_eq!((affected, changes.len()), (1, 1));
    assert_eq!(changes[0].name, "#2 Twin");
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    assert_eq!(f.write_attempts, 1);
    assert_eq!([f.stat(1), f.stat(2)], [&json!(40), &json!(40)]);
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!([f.stat(1), f.stat(2)], [&json!(40), &json!(60)]);
}

#[test]
fn p43_starting_slot_belongs_to_the_selling_team_in_both_reviews() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let release = issue(&mut editor, &mut f, Request::ReleasePreview { kind: RecordKind::Athlete, id: 1 }).unwrap();
    for response in [release, paid_preview(&mut f, &mut editor)] {
        let Response::Preview { changes, .. } = response else { panic!() };
        let row = changes.iter().find(|c| c.label == "release_lineup").unwrap();
        assert_eq!(row.name, "#7 Test club");
        assert_eq!(row.before, json!("Player 1"));
    }
    assert_eq!(f.write_attempts, 0);
}

fn p43_group() -> Fixture {
    let mut f = Fixture::with_full_attributes();
    for id in 3..=9 {
        let mut member = f.athletes[&1].clone();
        member["name"] = json!("Twin");
        // A max rule must omit the unchanged item even across a page break.
        member["stat"]["last_hit"] = json!(100);
        member["untouched"] = json!({"id":id, "items":[null,1,"abc"]});
        f.athletes.insert(id, member);
    }
    f
}

fn p43_review_all(f: &mut Fixture, e: &mut EditorState) -> u64 {
    let request = Request::SectionPreview {
        kind: RecordKind::Athlete,
        scope: EditScope::Ids((1..=9).rev().collect()),
        section: Section::Stats,
        action: SectionBatchAction::Max,
    };
    let mut response = issue(e, f, request).unwrap();
    let mut offset = 0;
    for index in 0..7 {
        let Response::Preview { token, changes, page, pages, total, affected } = response else { panic!() };
        assert_eq!((page, pages, affected, total), (index, 7, 9, 101));
        for row in changes {
            let expected = if offset < 24 { 1 + offset / 12 } else { 3 + (offset - 24) / 11 };
            assert!(row.name.starts_with(&format!("#{expected} ")));
            assert_eq!(row.after, json!(100));
            offset += 1;
        }
        if page + 1 == pages {
            assert_eq!(offset, total);
            return token;
        }
        response = issue(e, f, Request::PreviewPage { token, page: index + 1 }).unwrap();
    }
    unreachable!()
}

#[test]
fn p43_seven_pages_survive_repeated_apply_undo_and_token_replay() {
    let mut f = p43_group();
    let baseline = f.athletes.clone();
    let mut editor = EditorState::default();
    for _ in 0..12 {
        let token = p43_review_all(&mut f, &mut editor);
        let confirm = || Request::ConfirmReview { token };
        assert!(matches!(issue(&mut editor, &mut f, confirm()), Ok(Response::Applied { count: 101 })));
        assert_eq!(issue(&mut editor, &mut f, confirm()).unwrap_err(), "preview_expired");
        issue(&mut editor, &mut f, Request::Undo).unwrap();
        assert_eq!(f.athletes, baseline);
        assert_eq!(issue(&mut editor, &mut f, Request::Undo).unwrap_err(), "nothing_to_undo");
    }
}

#[test]
fn p43_each_target_can_reject_a_write_without_leaving_a_partial_group() {
    for id in 1..=9 {
        let mut f = p43_group();
        let baseline = f.athletes.clone();
        let mut editor = EditorState::default();
        let token = p43_review_all(&mut f, &mut editor);
        f.reject_writes_to = Some(id);
        let confirm = || Request::ConfirmReview { token };
        assert_eq!(issue(&mut editor, &mut f, confirm()).unwrap_err(), "game_rejected_edit");
        assert_eq!(f.athletes, baseline);
        assert_eq!(issue(&mut editor, &mut f, confirm()).unwrap_err(), "preview_expired");
        assert!(editor.undo.is_none());
    }
}

#[test]
fn p43_final_member_changing_clubs_blocks_the_whole_review() {
    let mut f = p43_group();
    let mut editor = EditorState::default();
    let token = p43_review_all(&mut f, &mut editor);
    f.athletes.get_mut(&9).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
    let live = f.athletes.clone();
    assert_eq!(issue(&mut editor, &mut f, Request::ConfirmReview { token }).unwrap_err(), "stale_preview");
    assert_eq!(f.write_attempts, 0);
    assert_eq!(f.athletes, live);
}

#[test]
fn archive_dispatch_uses_server_records_without_writing_or_consuming_undo() {
    let mut f = Fixture::with_players();
    let mut editor = EditorState::default();
    f.leagues.insert(0, json!({"id":0,"matches":[4],"playoffs":[97]}));
    f.games.insert(4, json!({"id":4,"running_state":"Wait"}));
    f.games.insert(97, json!({"id":97,"date":"2026-02-12T16:00:00",
        "team1":{"Normal":0},"team2":{"Normal":1},"need_win":3,"replays":[0,1,2,3],
        "running_state":{"End":{"winner":0,"loser":1,"team1_score":3,"team2_score":1}}}));
    let token = preview(&mut editor, &mut f, vec![stat_edit(1, 40, 42)]);
    issue(&mut editor, &mut f, Request::Apply { token }).unwrap();
    let previous = f.games.clone();
    let Response::Archive(report) = issue(&mut editor, &mut f, Request::Archive { league:0 }).unwrap()
        else { panic!("missing archive") };
    assert!(report.valid_for(0) && !report.partial);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].refs, 4);
    assert!(issue(&mut editor, &mut f, Request::Archive { league:1 }).is_err());
    assert_eq!(f.games, previous);
    assert_eq!(f.write_attempts, 1);
    assert_eq!(*f.stat(1), 42);
    issue(&mut editor, &mut f, Request::Undo).unwrap();
    assert_eq!(*f.stat(1), 40);
}
