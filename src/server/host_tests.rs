use std::{collections::BTreeMap, ffi::c_void, mem, ptr, slice, str, time::Instant};

use mod_api_stable::{ServerCtxV1, ServerVtableV1};

use super::*;

#[derive(Default)]
struct Fixture {
    athletes: BTreeMap<usize, Value>,
    reject_writes_to: Option<usize>,
}

impl Fixture {
    fn with_players() -> Self {
        let mut fixture = Self::default();
        for (id, salary, last_hit) in [(1, 10.0, 40), (2, 150.0, 60)] {
            fixture.athletes.insert(
                id,
                json!({
                    "name": format!("Player {id}"),
                    "stat": { "last_hit": last_hit },
                    "contract": {
                        "InContract": { "team_id": 7, "weekly_salary": salary, "transfer_fee": 125 }
                    }
                }),
            );
        }
        fixture
    }

    fn with_full_attributes() -> Self {
        let mut fixture = Self::with_players();
        for athlete in fixture.athletes.values_mut() {
            let last_hit = athlete["stat"]["last_hit"].clone();
            athlete["stat"] = json!({
                "last_hit": last_hit, "skill_avoid": 11, "skill_hit": 12,
                "control_speed": 13, "positioning": 14, "judgement": 15,
                "mental": 16, "concentration": 17, "order": 18, "roaming": 19,
                "aggressive": 20, "ego": 21, "top": 70, "language": { "1": 50 },
            });
            athlete["age"] = json!(25);
        }
        fixture
    }

    fn with_context<R>(&mut self, action: impl FnOnce(&mut StableServerCtx<'_>) -> R) -> R {
        // Every function slot is an Option<extern "C" fn>; zero initializes
        // absent slots. The size and the three functions used here follow.
        let mut table: ServerVtableV1 = unsafe { mem::zeroed() };
        table.size = mem::size_of::<ServerVtableV1>();
        table.record_ids = Some(record_ids);
        table.record_get_json = Some(record_get);
        table.record_set_json = Some(record_set);
        let mut raw = ServerCtxV1 {
            size: mem::size_of::<ServerCtxV1>(),
            vtable: &table,
            state: ptr::from_mut(self).cast(),
        };
        let mut context = unsafe { StableServerCtx::from_raw(&mut raw) }.unwrap();
        action(&mut context)
    }

    fn wage(&self, id: usize) -> &Value {
        &self.athletes[&id]["contract"]["InContract"]["weekly_salary"]
    }

    fn stat(&self, id: usize) -> &Value {
        &self.athletes[&id]["stat"]["last_hit"]
    }
}

unsafe extern "C" fn record_ids(
    state: *const c_void,
    kind: u32,
    out: *mut usize,
    cap: usize,
) -> usize {
    if kind != RecordKindV1::Athlete.code() {
        return 0;
    }
    let fixture = unsafe { &*state.cast::<Fixture>() };
    if !out.is_null() {
        for (index, id) in fixture.athletes.keys().take(cap).enumerate() {
            unsafe { out.add(index).write(*id) };
        }
    }
    fixture.athletes.len()
}

unsafe extern "C" fn record_get(
    state: *const c_void,
    kind: u32,
    record_id: usize,
    path: *const u8,
    path_len: usize,
    out: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> bool {
    if kind != RecordKindV1::Athlete.code() {
        return false;
    }
    let fixture = unsafe { &*state.cast::<Fixture>() };
    let path = unsafe { slice::from_raw_parts(path, path_len) };
    let Ok(path) = str::from_utf8(path) else {
        return false;
    };
    let Some(mut current) = fixture.athletes.get(&record_id) else {
        return false;
    };
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        let Some(value) = current.get(segment) else {
            return false;
        };
        current = value;
    }
    let encoded = current.to_string();
    unsafe { out_len.write(encoded.len()) };
    if !out.is_null() {
        unsafe { ptr::copy_nonoverlapping(encoded.as_ptr(), out, cap.min(encoded.len())) };
    }
    true
}

unsafe extern "C" fn record_set(
    state: *mut c_void,
    kind: u32,
    record_id: usize,
    path: *const u8,
    path_len: usize,
    json: *const u8,
    json_len: usize,
) -> bool {
    let fixture = unsafe { &mut *state.cast::<Fixture>() };
    if kind != RecordKindV1::Athlete.code() || fixture.reject_writes_to == Some(record_id) {
        return false;
    }
    let Some(mut current) = fixture.athletes.get_mut(&record_id) else {
        return false;
    };
    let path = unsafe { slice::from_raw_parts(path, path_len) };
    let Ok(path) = str::from_utf8(path) else {
        return false;
    };
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        let Some(value) = current.get_mut(segment) else {
            return false;
        };
        current = value;
    }
    let json = unsafe { slice::from_raw_parts(json, json_len) };
    let Ok(replacement) = serde_json::from_slice(json) else {
        return false;
    };
    *current = replacement;
    true
}

fn stat_edit(id: usize, before: i64, after: i64) -> Edit {
    Edit {
        kind: RecordKind::Athlete,
        id,
        key: "stat.last_hit".to_owned(),
        before: json!(before),
        after: json!(after),
    }
}

#[test]
fn both_contract_dates_move_and_undo_as_one_range_alongside_a_player_field() {
    let mut fixture = Fixture::with_players();
    let athlete = fixture.athletes.get_mut(&1).unwrap();
    athlete["contract"]["InContract"]["start_date"] = json!("2026-01-01T00:00:00");
    athlete["contract"]["InContract"]["end_date"] = json!("2026-12-31T23:59:59");
    let original = athlete.clone();
    let date = |key: &str, before: &str, after: &str| Edit {
        kind: RecordKind::Athlete, id: 1, key: key.into(), before: json!(before), after: json!(after),
    };
    let start = date("contract.start_date", "2026-01-01T00:00:00", "2027-01-01");
    let end = date("contract.end_date", "2026-12-31T23:59:59", "2027-12-31");
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let preview = editor.handle(ctx, Request::Preview { edits: vec![start, stat_edit(1, 40, 70), end] }).unwrap();
        let token = preview_token(preview, 3);
        assert!(matches!(editor.handle(ctx, Request::Apply { token }), Ok(Response::Applied { count: 3 })));
    });
    assert_eq!(fixture.athletes[&1]["contract"]["InContract"]["start_date"], json!("2027-01-01T00:00:00"));
    assert_eq!(fixture.athletes[&1]["contract"]["InContract"]["end_date"], json!("2027-12-31T23:59:59"));
    assert_eq!(fixture.stat(1), &json!(70));
    fixture.with_context(|ctx| assert!(matches!(editor.handle(ctx, Request::Undo), Ok(Response::Applied { count: 3 }))));
    assert_eq!(fixture.athletes[&1], original);
}

#[test]
fn team_averages_use_core_attributes_instead_of_other_player_values() {
    let mut fixture = Fixture::with_full_attributes();
    fixture.with_context(|ctx| {
        let averages = team_averages(ctx, &[1, 2]);
        assert_eq!(averages.len(), 12);
        let last_hit = averages.iter().find(|field| field.key == "stat.last_hit").unwrap();
        assert_eq!(last_hit.value, json!(50.0));
        assert!(averages.iter().all(|field| !field.editable && field.section == Section::Averages));
        assert!(team_averages(ctx, &[]).is_empty());
    });
}

#[test]
fn owner_only_merchandise_edits_reject_missing_or_mismatched_team() {
    let edits = [Edit { kind: RecordKind::Team, id: 7, key: "team.merchandise.jersey.0.stock".into(),
        before: json!(5), after: json!(10) }];
    assert!(check_owner(&edits, Some(7)).is_ok());
    assert_eq!(check_owner(&edits, None).unwrap_err(), "owner_team_required");
    assert_eq!(check_owner(&edits, Some(8)).unwrap_err(), "owner_team_required");
}

fn preview_token(response: Response, expected_total: usize) -> u64 {
    let Response::Preview { token, total, .. } = response else {
        panic!("expected preview, got {response:?}");
    };
    assert_eq!(total, expected_total);
    token
}

#[test]
fn wage_preview_applies_and_undoes_signed_wages_with_their_original_number_type() {
    let mut fixture = Fixture::with_players();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| {
        let preview = editor.handle(
            ctx,
            Request::SalaryPreview {
                min: Some(25),
                max: Some(100),
            },
        );
        preview_token(preview.unwrap(), 2)
    });
    assert_eq!(fixture.wage(1), &json!(10.0));
    assert_eq!(fixture.wage(2), &json!(150.0));
    fixture.with_context(|ctx| {
        assert!(matches!(
            editor.handle(ctx, Request::Apply { token }),
            Ok(Response::Applied { count: 2 })
        ));
        assert!(editor.handle(ctx, Request::Apply { token }).is_err());
    });
    assert_eq!(fixture.wage(1), &json!(25.0));
    assert_eq!(fixture.wage(2), &json!(100.0));
    assert_eq!(
        fixture.athletes[&1]["contract"]["InContract"]["transfer_fee"],
        125
    );
    fixture.with_context(|ctx| {
        assert!(matches!(
            editor.handle(ctx, Request::Undo),
            Ok(Response::Applied { count: 2 })
        ));
    });
    assert_eq!(fixture.wage(1), &json!(10.0));
    assert_eq!(fixture.wage(2), &json!(150.0));
}

#[test]
fn stale_preview_cannot_write_any_target() {
    let mut fixture = Fixture::with_players();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| {
        let preview = editor.handle(
            ctx,
            Request::Preview {
                edits: vec![stat_edit(1, 40, 80), stat_edit(2, 60, 90)],
            },
        );
        preview_token(preview.unwrap(), 2)
    });
    fixture.athletes.get_mut(&2).unwrap()["stat"]["last_hit"] = json!(61);
    fixture.with_context(|ctx| {
        assert_eq!(
            editor.handle(ctx, Request::Apply { token }).unwrap_err(),
            "edit_no_longer_current"
        );
    });
    assert_eq!(fixture.stat(1), &json!(40));
    assert_eq!(fixture.stat(2), &json!(61));
}

#[test]
fn game_rejection_rolls_back_preceding_writes_in_the_same_batch() {
    let mut fixture = Fixture::with_players();
    let mut editor = EditorState::default();
    fixture.reject_writes_to = Some(2);
    fixture.with_context(|ctx| {
        let preview = editor.handle(
            ctx,
            Request::Preview {
                edits: vec![stat_edit(1, 40, 80), stat_edit(2, 60, 90)],
            },
        );
        let token = preview_token(preview.unwrap(), 2);
        assert_eq!(
            editor.handle(ctx, Request::Apply { token }).unwrap_err(),
            "game_rejected_edit"
        );
        assert!(editor.handle(ctx, Request::Undo).is_err());
    });
    assert_eq!(fixture.stat(1), &json!(40));
    assert_eq!(fixture.stat(2), &json!(60));
}

#[test]
fn communication_add_change_remove_and_undo_preserve_other_career_values() {
    let mut fixture = Fixture::with_full_attributes();
    let mut editor = EditorState::default();
    let athlete = fixture.athletes.get_mut(&1).unwrap();
    athlete["stat"]["language"] = json!({"1": 50, "4": 0, "19": 37});
    athlete["initial_stat"] = json!({"language": {"0": 100}});
    athlete["training_exp"] = json!({"language_by_region": {"1": 13, "2": 22}});
    let original = athlete.clone();

    fixture.with_context(|ctx| {
        let response = editor
            .handle(
                ctx,
                Request::Detail {
                    kind: RecordKind::Athlete,
                    id: 1,
                },
            )
            .unwrap();
        let Response::Detail(detail) = response else {
            panic!("expected player detail");
        };
        let communication = detail.communication.unwrap();
        assert_eq!(communication.native_region, Some(0));
        let china = communication
            .regions
            .iter()
            .find(|region| region.id == 1)
            .unwrap();
        assert!(china.learned);
        assert_eq!(china.pending_xp, Some(13));
        let native = detail
            .fields
            .iter()
            .find(|field| field.key == "language.0")
            .unwrap();
        assert!(!native.editable);
    });

    let apply_level = |fixture: &mut Fixture, editor: &mut EditorState, before, after| {
        fixture.with_context(|ctx| {
            let preview = editor
                .handle(
                    ctx,
                    Request::Preview {
                        edits: vec![Edit {
                            kind: RecordKind::Athlete,
                            id: 1,
                            key: "language.2".into(),
                            before,
                            after,
                        }],
                    },
                )
                .unwrap();
            let token = preview_token(preview, 1);
            assert!(matches!(
                editor.handle(ctx, Request::Apply { token }),
                Ok(Response::Applied { count: 1 })
            ));
        });
    };
    let undo = |fixture: &mut Fixture, editor: &mut EditorState| {
        fixture.with_context(|ctx| {
            assert!(matches!(
                editor.handle(ctx, Request::Undo),
                Ok(Response::Applied { count: 1 })
            ));
        });
    };

    apply_level(&mut fixture, &mut editor, Value::Null, json!(25));
    assert_eq!(fixture.athletes[&1]["stat"]["language"]["2"], 25);
    undo(&mut fixture, &mut editor);
    assert_eq!(fixture.athletes[&1], original);

    apply_level(&mut fixture, &mut editor, Value::Null, json!(25));
    let added = fixture.athletes[&1].clone();
    apply_level(&mut fixture, &mut editor, json!(25), json!(100));
    assert_eq!(fixture.athletes[&1]["stat"]["language"]["2"], 100);
    undo(&mut fixture, &mut editor);
    assert_eq!(fixture.athletes[&1], added);

    apply_level(&mut fixture, &mut editor, json!(25), Value::Null);
    assert_eq!(fixture.athletes[&1], original);
    undo(&mut fixture, &mut editor);
    assert_eq!(fixture.athletes[&1], added);
}

fn max_attributes(
    editor: &mut EditorState,
    ctx: &mut StableServerCtx<'_>,
    ids: Vec<RecordId>,
    affected: usize,
) -> u64 {
    let response = editor
        .handle(
            ctx,
            Request::SectionPreview {
                kind: RecordKind::Athlete,
                scope: EditScope::Ids(ids),
                section: Section::Stats,
                action: SectionBatchAction::Max,
            },
        )
        .unwrap();
    let Response::Preview {
        token,
        total,
        affected: actual,
        ..
    } = response
    else {
        panic!("expected preview, got {response:?}");
    };
    assert_eq!(actual, affected);
    assert_eq!(total, 12 * affected);
    token
}

#[test]
fn max_all_attributes_deduplicates_scope_and_leaves_unselected_values_untouched() {
    let mut fixture = Fixture::with_full_attributes();
    let original = fixture.athletes.clone();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| max_attributes(&mut editor, ctx, vec![1, 1], 1));
    assert_eq!(fixture.athletes, original);
    fixture.with_context(|ctx| {
        assert!(matches!(
            editor.handle(ctx, Request::Apply { token }),
            Ok(Response::Applied { count: 12 })
        ));
    });
    let changed = &fixture.athletes[&1];
    assert_eq!(changed["stat"]["last_hit"], 100);
    assert_eq!(changed["stat"]["ego"], 100);
    assert_eq!(changed["stat"]["top"], 70);
    assert_eq!(
        changed["stat"]["language"],
        original[&1]["stat"]["language"]
    );
    assert_eq!(changed["age"], 25);
    assert_eq!(changed["contract"], original[&1]["contract"]);
    assert_eq!(fixture.athletes[&2], original[&2]);
    fixture.with_context(|ctx| {
        assert!(matches!(
            editor.handle(ctx, Request::Undo),
            Ok(Response::Applied { count: 12 })
        ));
    });
    assert_eq!(fixture.athletes, original);
}

#[test]
fn max_all_attributes_restores_the_first_player_when_the_second_write_fails() {
    let mut fixture = Fixture::with_full_attributes();
    let original = fixture.athletes.clone();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| max_attributes(&mut editor, ctx, vec![1, 2], 2));
    fixture.reject_writes_to = Some(2);
    fixture.with_context(|ctx| {
        assert_eq!(
            editor.handle(ctx, Request::Apply { token }).unwrap_err(),
            "game_rejected_edit"
        );
        assert_eq!(
            editor.handle(ctx, Request::Undo).unwrap_err(),
            "nothing_to_undo"
        );
    });
    assert_eq!(fixture.athletes, original);
}

#[test]
fn browse_counts_filter_hidden_selection_without_clearing_it() {
    let mut fixture = Fixture::with_full_attributes();
    fixture.athletes.get_mut(&1).unwrap()["age"] = json!(19);
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let browse = |editor: &mut EditorState, ctx: &mut StableServerCtx<'_>, age_min| {
            editor
                .handle(
                    ctx,
                    Request::Browse {
                        page_size: None,
                        kind: RecordKind::Athlete,
                        query: "Player".into(),
                        page: 0,
                        filters: BrowseFilters {
                            age_min,
                            ..Default::default()
                        },
                        sort: BrowseSort::Salary,
                        selected: vec![1, 2, 2],
                    },
                )
                .unwrap()
        };
        let Response::Browse {
            hidden_selected,
            total,
            records,
            ..
        } = browse(&mut editor, ctx, Some(20))
        else {
            panic!("expected browse results");
        };
        assert_eq!(hidden_selected, 1);
        assert_eq!(total, 1);
        assert_eq!(records[0].id, 2);

        let Response::Browse {
            hidden_selected,
            total,
            records,
            ..
        } = browse(&mut editor, ctx, None)
        else {
            panic!("expected browse results");
        };
        assert_eq!(hidden_selected, 0);
        assert_eq!(total, 2);
        assert_eq!(
            records.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![2, 1]
        );
    });
}

#[test]
#[ignore = "timing varies by host; run explicitly to profile the full-roster SDK fixture"]
fn benchmark_full_roster_sdk_fixture() {
    const RECORDS: usize = 2_097;
    const SAMPLES: usize = 15;
    let mut fixture = Fixture::with_full_attributes();
    let template = fixture.athletes[&1].clone();
    for id in 3..=RECORDS {
        let mut athlete = template.clone();
        athlete["name"] = json!(format!("Player {id:04}"));
        athlete["age"] = json!(18 + id % 20);
        athlete["hidden"] = json!({"potential": 20 + id % 80});
        athlete["contract"]["InContract"]["weekly_salary"] = json!((id * 10) as f64);
        fixture.athletes.insert(id, athlete);
    }
    let mut editor = EditorState::default();
    let mut cold = Vec::with_capacity(SAMPLES);
    let mut warm = Vec::with_capacity(SAMPLES);
    let mut bulk = Vec::with_capacity(SAMPLES);
    fixture.with_context(|ctx| {
        let browse_request = || Request::Browse {
            page_size: None,
            kind: RecordKind::Athlete,
            query: "Player".into(),
            page: 0,
            filters: BrowseFilters {
                position: Some("top".into()),
                ..Default::default()
            },
            sort: BrowseSort::Salary,
            selected: (1..=14).collect(),
        };
        for _ in 0..SAMPLES {
            editor.index.clear();
            let start = Instant::now();
            let result = editor.handle(ctx, browse_request());
            cold.push(start.elapsed().as_micros());
            assert!(matches!(
                result,
                Ok(Response::Browse {
                    total: RECORDS,
                    hidden_selected: 0,
                    ..
                })
            ));

            let start = Instant::now();
            let result = editor.handle(ctx, browse_request());
            warm.push(start.elapsed().as_micros());
            assert!(matches!(
                result,
                Ok(Response::Browse {
                    total: RECORDS,
                    hidden_selected: 0,
                    ..
                })
            ));

            let start = Instant::now();
            let token = max_attributes(&mut editor, ctx, (1..=14).collect(), 14);
            let result = editor.handle(ctx, Request::Apply { token });
            bulk.push(start.elapsed().as_micros());
            assert!(matches!(result, Ok(Response::Applied { count: 168 })));
            assert!(matches!(
                editor.handle(ctx, Request::Undo),
                Ok(Response::Applied { count: 168 })
            ));
        }
    });
    for (label, sample) in [
        ("cold Browse", &mut cold),
        ("warm Browse", &mut warm),
        ("Max All preview + apply for 14 selected", &mut bulk),
    ] {
        sample.sort_unstable();
        println!(
            "SDK fixture {label}: median {} µs, min {} µs, max {} µs over {SAMPLES} runs",
            sample[SAMPLES / 2],
            sample[0],
            sample[SAMPLES - 1]
        );
    }
}

#[test]
fn signed_attribute_adjustment_uses_each_players_value_and_preserves_scope() {
    let mut fixture = Fixture::with_full_attributes();
    let original = fixture.athletes.clone();
    let mut editor = EditorState::default();
    for (delta, expected) in [(5, 45), (-5, 35), (i64::MAX, 100)] {
        let token = fixture.with_context(|ctx| {
            let reply = editor.handle(ctx, Request::SectionPreview {
                kind: RecordKind::Athlete,
                scope: EditScope::Ids(vec![1]),
                section: Section::Stats,
                action: SectionBatchAction::Adjust(delta),
            }).unwrap();
            let Response::Preview { token, affected: 1, total: 12, .. } = reply else {
                panic!("expected 12 changes for a single athlete, got {reply:?}");
            };
            token
        });
        assert_eq!(fixture.athletes, original);
        fixture.with_context(|ctx| {
            assert!(matches!(editor.handle(ctx, Request::Apply { token }), Ok(Response::Applied { count: 12 })));
        });
        assert_eq!(fixture.athletes[&1]["stat"]["last_hit"], expected);
        assert_eq!(fixture.athletes[&1]["stat"]["top"], original[&1]["stat"]["top"]);
        assert_eq!(fixture.athletes[&2], original[&2]);
        fixture.with_context(|ctx| {
            assert!(matches!(editor.handle(ctx, Request::Undo), Ok(Response::Applied { count: 12 })));
        });
        assert_eq!(fixture.athletes, original);
    }
}

#[test]
fn signing_policy_adjusts_only_the_signed_wage_for_a_matching_completed_transfer() {
    use mod_api_stable::{ManagementEventKindV1, StableManagementEvent};

    let mut fixture = Fixture::with_players();
    let original = fixture.athletes.clone();
    let policy = SigningPolicy { min: Some(20), max: Some(100) };
    fixture.with_context(|ctx| {
        let mut event = StableManagementEvent {
            seq: 1,
            kind: Some(ManagementEventKindV1::TransferCompleted),
            payload_json: json!({"athlete_id": 2, "from_team_id": null, "to_team_id": 8}).to_string(),
        };
        assert!(policy.edit_for_event(ctx, &event).is_none());
        event.payload_json = json!({"athlete_id": 2, "from_team_id": null, "to_team_id": 7}).to_string();
        let edit = policy.edit_for_event(ctx, &event).expect("matching transfer");
        apply_edits(ctx, &[edit]).unwrap();
        assert!(policy.edit_for_event(ctx, &event).is_none());
    });
    assert_eq!(fixture.athletes[&1], original[&1]);
    let mut expected = original[&2].clone();
    expected["contract"]["InContract"]["weekly_salary"] = json!(100.0);
    assert_eq!(fixture.athletes[&2], expected);
}

#[test]
fn contract_release_rechecks_terms_and_changes_only_the_selected_contract() {
    let mut fixture = Fixture::with_players();
    let contract = &mut fixture.athletes.get_mut(&1).unwrap()["contract"];
    contract["InContract"]["transfer_requests"] = json!([]);
    contract["InContract"]["recruit_requests"] = json!([]);
    let before = contract.clone();
    let mut editor = EditorState::default();
    let operation = || Operation::Release { kind: RecordKind::Athlete, id: 1, contract: before.clone() };
    let stale = preview_token(editor.store_preview(operation(), vec![]), 0);
    fixture.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(4500);
    fixture.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::Apply { token: stale }).unwrap_err(), "stale_preview"));
    assert_eq!(fixture.wage(1), &json!(4500));
    fixture.athletes.get_mut(&1).unwrap()["contract"] = before.clone();
    let mut expected = fixture.athletes.clone();
    expected.get_mut(&1).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let token = preview_token(editor.store_preview(operation(), vec![]), 0);
    fixture.with_context(|ctx| assert!(matches!(editor.handle(ctx, Request::Apply { token }), Ok(Response::Applied { count: 1 }))));
    assert_eq!(fixture.athletes, expected);
}
