use std::{collections::BTreeMap, ffi::c_void, mem, ptr, slice, str, time::Instant};

use mod_api_stable::{ServerCtxV1, ServerVtableV1};

use super::*;

#[derive(Default)]
struct Fixture {
    games: BTreeMap<usize, Value>,
    leagues: BTreeMap<usize, Value>,
    athletes: BTreeMap<usize, Value>,
    staff: BTreeMap<usize, Value>,
    team: Value,
    destination: Option<Value>,
    transfers: Vec<(usize, usize, f64)>,
    reject_transfer: bool,
    reject_writes_to: Option<usize>,
    reject_after_write: Option<usize>,
    block_restoring: Option<(usize, Value)>,
    write_attempts: usize,
    drift_on_write: Option<(usize, usize, Value)>,
    fragments_only: bool,
    athlete_get_calls: std::cell::Cell<usize>,
}

impl Fixture {
    fn with_players() -> Self {
        let mut fixture = Self::default();
        for (id, salary, last_hit) in [(1, 10.0, 40), (2, 150.0, 60)] {
            fixture.athletes.insert(
                id,
                json!({
                    "name": format!("Player {id}"), "past_contracts": [],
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
        table.force_transfer = Some(force_transfer);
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
    let fixture = unsafe { &*state.cast::<Fixture>() };
    let records = if kind == RecordKindV1::LeagueCompetition.code() { &fixture.leagues } else if kind==RecordKindV1::Match.code(){&fixture.games} else if kind == RecordKindV1::Athlete.code() {
        &fixture.athletes
    } else if kind == RecordKindV1::Staff.code() {
        &fixture.staff
    } else { return 0 };
    if !out.is_null() {
        for (index, id) in records.keys().take(cap).enumerate() {
            unsafe { out.add(index).write(*id) };
        }
    }
    records.len()
}

unsafe extern "C" fn force_transfer(state: *mut c_void, id: usize, team: usize, fee: f64) -> bool {
    let fixture = unsafe { &mut *state.cast::<Fixture>() };
    fixture.transfers.push((id, team, fee));
    if fixture.reject_transfer { return false; }
    let Some(athlete) = fixture.athletes.get_mut(&id) else { return false; };
    athlete["contract"]["InContract"]["team_id"] = json!(team);
    true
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
    let fixture = unsafe { &*state.cast::<Fixture>() };
    let path = unsafe { slice::from_raw_parts(path, path_len) };
    let Ok(path) = str::from_utf8(path) else {
        return false;
    };
    if kind == RecordKindV1::Athlete.code() {
        fixture.athlete_get_calls.set(fixture.athlete_get_calls.get() + 1);
        if fixture.fragments_only && path.is_empty() { return false; }
    }
    let Some(mut current) = (if kind == RecordKindV1::LeagueCompetition.code() { fixture.leagues.get(&record_id) } else if kind==RecordKindV1::Match.code(){fixture.games.get(&record_id)}else if kind == RecordKindV1::Team.code() && record_id == 7 {
        Some(&fixture.team)
    } else if kind == RecordKindV1::Team.code() && record_id == 8 {
        fixture.destination.as_ref()
    } else if kind == RecordKindV1::Staff.code() {
        fixture.staff.get(&record_id)
    } else if kind == RecordKindV1::Athlete.code() {
        fixture.athletes.get(&record_id)
    } else { None }) else {
        return false;
    };
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        // Model the dotted array paths used by team merchandise fields.
        let child = if current.is_array() {
            segment.parse::<usize>().ok().and_then(|i| current.get(i))
        } else {
            current.get(segment)
        };
        let Some(value) = child else {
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
    fixture.write_attempts += 1;
    if fixture.reject_writes_to == Some(record_id) {
        return false;
    }
    let Some(mut current) = (if kind == RecordKindV1::Team.code() && record_id == 7 {
        Some(&mut fixture.team)
    } else if kind == RecordKindV1::Staff.code() {
        fixture.staff.get_mut(&record_id)
    } else if kind == RecordKindV1::Athlete.code() {
        fixture.athletes.get_mut(&record_id)
    } else { None }) else {
        return false;
    };
    let path = unsafe { slice::from_raw_parts(path, path_len) };
    let Ok(path) = str::from_utf8(path) else {
        return false;
    };
    for segment in path.split('.').filter(|s| !s.is_empty()) {
        // Model the dotted array paths used by team merchandise fields.
        let child = if current.is_array() {
            segment.parse::<usize>().ok().and_then(|i| current.get_mut(i))
        } else {
            current.get_mut(segment)
        };
        let Some(value) = child else {
            return false;
        };
        current = value;
    }
    let json = unsafe { slice::from_raw_parts(json, json_len) };
    let Ok(replacement) = serde_json::from_slice(json) else {
        return false;
    };
    if fixture.block_restoring.as_ref().is_some_and(|(id, value)| *id == record_id && *value == replacement) {
        return false;
    }
    *current = replacement;
    if let Some((trigger, target, value)) = &fixture.drift_on_write {
        if fixture.write_attempts == *trigger {
            fixture.athletes.get_mut(target).unwrap()["contract"]["InContract"]["transfer_fee"] = value.clone();
        }
    }
    fixture.reject_after_write != Some(record_id)
}

#[test]
fn roster_snapshot_matches_individual_paths_with_one_read_per_athlete() {
    let mut fixture = Fixture::with_full_attributes();
    fixture.team = json!({"name":"Test club"});
    let player = fixture.athletes.get_mut(&1).unwrap();
    player["hidden"] = json!({"potential": 89, "other": [1,2]});
    player["contract"]["InContract"]["end_date"] = json!("2026-12-31T23:59:59");
    fixture.athletes.get_mut(&2).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let full = fixture.with_context(|ctx| records::list(ctx, RecordKind::Athlete)).unwrap();
    // Each SDK read first asks for the buffer size and then receives the data.
    assert_eq!(fixture.athlete_get_calls.get(), 2 * fixture.athletes.len());
    assert_eq!(full.len(), 2);
    assert_eq!(full[0].potential, Some(89));
    assert_eq!(full[0].subtitle, "Test club");
    assert_eq!(full[0].salary, Some(10.0));
    assert!(full[1].free_agent);
    fixture.fragments_only = true;
    let fallback = fixture.with_context(|ctx| records::list(ctx, RecordKind::Athlete)).unwrap();
    assert_eq!(serde_json::to_value(full).unwrap(), serde_json::to_value(fallback).unwrap());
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
fn a_cached_browse_reflects_both_salary_apply_and_undo() {
    let mut fixture = Fixture::with_full_attributes();
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let wages = |editor: &mut EditorState, ctx: &mut StableServerCtx<'_>| {
            let request = Request::Browse {
                refresh: false,
                kind: RecordKind::Athlete, query: "Player".into(), page: 0, page_size: Some(2),
                filters: BrowseFilters::default(), sort: BrowseSort::Salary, selected: vec![1],
            };
            let Response::Browse { records, .. } = editor.handle(ctx, request).unwrap() else {
                panic!("expected salary results");
            };
            records.into_iter().map(|row| row.salary.unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(wages(&mut editor, ctx), vec![150.0, 10.0]);
        let token = preview_token(editor.handle(ctx, Request::SalaryPreview {
            min: Some(25), max: Some(100),
        }).unwrap(), 2);
        editor.handle(ctx, Request::Apply { token }).unwrap();
        assert_eq!(wages(&mut editor, ctx), vec![100.0, 25.0]);
        editor.handle(ctx, Request::Undo).unwrap();
        assert_eq!(wages(&mut editor, ctx), vec![150.0, 10.0]);
    });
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
    for page in 1..total.div_ceil(PREVIEW_PAGE_SIZE) {
        let reply = editor.handle(ctx, Request::PreviewPage { token, page }).unwrap();
        assert!(matches!(reply, Response::Preview { page: shown, .. } if shown == page));
    }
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
            editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(),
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
                        refresh: false,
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
            refresh: false,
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
            let result = editor.handle(ctx, Request::ConfirmReview { token });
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
        ("Max All preview + all pages + apply for 14 selected", &mut bulk),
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
    fixture.team = json!({"last_starting": [null, 2, 9, 3, 0]});
    let contract = &mut fixture.athletes.get_mut(&1).unwrap()["contract"];
    contract["InContract"]["transfer_requests"] = json!([]);
    contract["InContract"]["recruit_requests"] = json!([]);
    let before = contract.clone();
    let mut editor = EditorState::default();
    let operation = || Operation::Release { kind: RecordKind::Athlete, id: 1, contract: before.clone(), lineup: None };
    let stale = preview_token(editor.store_preview(operation(), vec![]), 0);
    fixture.athletes.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(4500);
    fixture.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token: stale }).unwrap_err(), "stale_preview"));
    assert_eq!(fixture.wage(1), &json!(4500));
    fixture.athletes.get_mut(&1).unwrap()["contract"] = before.clone();
    let mut expected = fixture.athletes.clone();
    expected.get_mut(&1).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let token = preview_token(editor.store_preview(operation(), vec![]), 0);
    fixture.with_context(|ctx| assert!(matches!(editor.handle(ctx, Request::ConfirmReview { token }), Ok(Response::Applied { count: 1 }))));
    assert_eq!(fixture.athletes, expected);
}

fn starter_fixture() -> Fixture {
    let mut fixture = Fixture::with_players();
    fixture.team = json!({"name":"Test club", "last_starting": [1, 2, 9, 3, 0]});
    let signed = &mut fixture.athletes.get_mut(&1).unwrap()["contract"]["InContract"];
    signed["transfer_requests"] = json!([]);
    signed["recruit_requests"] = json!([]);
    fixture
}

fn preview_starter(fixture: &mut Fixture, editor: &mut EditorState) -> u64 {
    fixture.with_context(|ctx| {
        let request = Request::ReleasePreview { kind: RecordKind::Athlete, id: 1 };
        let response = editor.handle(ctx, request).unwrap();
        assert!(matches!(response, Response::Preview { affected: 2, .. }));
        preview_token(response, 2)
    })
}

#[test]
fn releasing_a_starter_vacates_only_the_matching_slot() {
    let mut fixture = starter_fixture();
    let mut editor = EditorState::default();
    let token = preview_starter(&mut fixture, &mut editor);
    fixture.with_context(|ctx| {
        assert!(outgoing_lineup(ctx, 7, RecordKind::Staff, 1).unwrap().is_none());
        assert!(matches!(editor.handle(ctx, Request::ConfirmReview { token }), Ok(Response::Applied { count: 2 })));
    });
    assert_eq!(fixture.team["last_starting"], json!([null, 2, 9, 3, 0]));
    assert_eq!(fixture.athletes[&1]["contract"], json!({"FreeAgent":{"requests":[]}}));
}

#[test]
fn releasing_a_starter_rechecks_lineup_and_rolls_back_a_rejected_contract() {
    let mut fixture = starter_fixture();
    let mut editor = EditorState::default();
    let original = fixture.athletes.clone();
    let token = preview_starter(&mut fixture, &mut editor);
    fixture.team["last_starting"][1] = json!(5);
    fixture.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "stale_preview"));
    assert_eq!(fixture.athletes, original);
    for id in [1, 7] {
        let token = preview_starter(&mut fixture, &mut editor);
        fixture.reject_writes_to = Some(id);
        fixture.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "game_rejected_edit"));
        assert_eq!(fixture.team["last_starting"], json!([1, 5, 9, 3, 0]));
        assert_eq!(fixture.athletes, original);
    }
}

fn transfer_fixture() -> Fixture {
    let mut f = starter_fixture();
    f.destination = Some(json!({"name":"Buyer", "last_starting":[10,11,12,13,14]}));
    f.staff.insert(1, json!({
        "name":"Coach", "role":"HeadCoach",
        "contract":{"InContract":{"team_id":7,"weekly_salary":88.5,"end_date":"2028-12-31",
            "transfer_requests":[],"recruit_requests":[]}}
    }));
    f
}

fn paid_preview(f: &mut Fixture, editor: &mut EditorState) -> Response {
    f.with_context(|ctx| editor.handle(ctx, Request::PaidTransferPreview {
        athlete: 1, team: 8, fee: 120_000_000.0,
    }).unwrap())
}

#[test]
fn paid_move_shows_limits_and_clears_only_the_sellers_starting_slot() {
    let mut f = transfer_fixture();
    let buyer = f.destination.clone();
    let mut editor = EditorState { signing_policy: Some(SigningPolicy { min: Some(25), max: None }),
        ..Default::default() };
    let Response::Preview { token, affected, changes, .. } = paid_preview(&mut f, &mut editor)
        else { panic!("missing preview") };
    assert_eq!(affected, 2);
    assert!(changes.iter().any(|c| c.label == "release_lineup" && c.before == "Player 1" && c.after.is_null()));
    assert!(changes.iter().any(|c| c.label == "field.contract.weekly_salary" && c.after == 25));
    assert_eq!(f.team["last_starting"][0], 1);
    assert!(f.transfers.is_empty());
    f.with_context(|ctx| {
        assert!(matches!(editor.handle(ctx, Request::ConfirmReview { token }), Ok(Response::Applied { count: 2 })));
        assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "preview_expired");
    });
    assert_eq!(f.transfers, [(1, 8, 120_000_000.0)]);
    assert_eq!(f.team["last_starting"], json!([null,2,9,3,0]));
    assert_eq!(f.destination, buyer);
    assert_eq!(f.athletes[&1]["contract"]["InContract"]["team_id"], 8);
    assert_eq!(f.wage(1).as_f64(), Some(25.0));
}

#[test]
fn transfer_rejects_a_changed_lineup_and_rolls_back_a_failed_move() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let token = preview_token(paid_preview(&mut f, &mut editor), 5);
    f.team["last_starting"][1] = json!(5);
    f.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "stale_preview"));
    let original = f.team.clone();
    f.reject_writes_to = Some(7);
    let token = preview_token(paid_preview(&mut f, &mut editor), 5);
    f.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "game_rejected_edit"));
    assert!(f.transfers.is_empty());
    f.reject_writes_to = None;
    f.reject_transfer = true;
    let token = preview_token(paid_preview(&mut f, &mut editor), 5);
    f.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "transfer_rejected"));
    assert_eq!(f.team, original);
    assert_eq!(f.transfers.len(), 1);
    assert_eq!(f.athletes[&1]["contract"]["InContract"]["team_id"], 7);
}

#[test]
fn reserve_move_leaves_the_starting_lineup_untouched() {
    let mut f = transfer_fixture();
    f.team["last_starting"][0] = json!(6);
    f.reject_writes_to = Some(7);
    let original = f.team.clone();
    let mut editor = EditorState::default();
    let token = preview_token(paid_preview(&mut f, &mut editor), 4);
    f.with_context(|ctx| assert!(matches!(editor.handle(ctx, Request::ConfirmReview { token }),
        Ok(Response::Applied { count: 1 }))));
    assert_eq!(f.team, original);
    assert_eq!(f.transfers.len(), 1);
}

#[test]
fn head_coach_moves_check_the_vacancy_at_review_and_apply() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let preview = || Request::StaffMovePreview { staff: 1, team: 8 };
    let token = f.with_context(|ctx| preview_token(editor.handle(ctx, preview()).unwrap(), 1));
    let mut incumbent = f.staff[&1].clone();
    incumbent["contract"]["InContract"]["team_id"] = json!(8);
    f.staff.insert(2, incumbent);
    let unchanged = f.staff.clone();
    f.with_context(|ctx| {
        assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "head_coach_occupied");
        assert_eq!(editor.handle(ctx, preview()).unwrap_err(), "head_coach_occupied");
    });
    assert_eq!(f.staff, unchanged);
    f.staff.get_mut(&2).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    let token = f.with_context(|ctx| preview_token(editor.handle(ctx, preview()).unwrap(), 1));
    f.staff.get_mut(&1).unwrap()["role"] = json!("Analyst");
    f.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "stale_preview"));
    f.staff.get_mut(&1).unwrap()["role"] = json!("HeadCoach");
    let mut expected = f.staff.clone();
    expected.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
    f.with_context(|ctx| {
        let token = preview_token(editor.handle(ctx, preview()).unwrap(), 1);
        assert!(matches!(editor.handle(ctx, Request::ConfirmReview { token }), Ok(Response::Applied { count: 1 })));
    });
    assert_eq!(f.staff, expected);
    assert_eq!(f.team["last_starting"], json!([1,2,9,3,0]));
}

fn assigned_staff(role: &str) -> Fixture {
    let mut f = transfer_fixture();
    let staff = f.staff.get_mut(&1).unwrap();
    staff["role"] = json!(role);
    staff["stat"] = json!({"power_analysis":92,"control_coaching":76});
    staff["contract"]["InContract"]["incentives"] = json!([{"win":125}]);
    f.team["scout_dispatch"] = json!({
        "is_active":true,"conditions":{"age_max":23},"candidates":[17,32]
    });
    f.team["champion_tier_delegated"] = json!(true);
    f.team["champion_line_tiers"] = json!({"archer":["S","C","A","B","A"]});
    f.team["training_facility_grade"] = json!(4);
    let target = f.destination.as_mut().unwrap();
    target["scout_dispatch"] = json!(null);
    target["champion_tier_delegated"] = json!(false);
    target["champion_line_tiers"] = json!({"archer":["B","C","A","C","S"]});
    f
}

#[test]
fn support_staff_moves_only_change_the_employer_and_show_the_correct_role() {
    for (role, label) in [
        ("Scouter", "transfer_scout"),
        ("Analyst", "transfer_analyst"),
        ("TrainingCoach", "transfer_training_coach"),
    ] {
        let mut f = assigned_staff(role);
        let teams = (f.team.clone(), f.destination.clone());
        let players = f.athletes.clone();
        let mut expected = f.staff.clone();
        expected.get_mut(&1).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
        let mut editor = EditorState::default();
        f.with_context(|ctx| {
            let preview = editor.handle(ctx, Request::StaffMovePreview { staff: 1, team: 8 }).unwrap();
            let Response::Preview { changes, affected: 1, .. } = &preview else { panic!("missing review") };
            assert_eq!(changes[0].label, label);
            assert_eq!(changes[0].after, "Buyer");
            let token = preview_token(preview, 1);
            let result = editor.handle(ctx, Request::ConfirmReview { token }).unwrap();
            assert!(matches!(result, Response::Applied { count: 1 }));
        });
        assert_eq!(f.staff, expected);
        assert_eq!((f.team, f.destination), teams);
        assert_eq!(f.athletes, players);
        assert!(f.transfers.is_empty());
    }
}

#[test]
fn support_staff_review_expires_on_role_or_contract_change() {
    for role in ["Scouter", "Analyst", "TrainingCoach"] {
        for change_role in [false, true] {
            let mut f = assigned_staff(role);
            let mut editor = EditorState::default();
            let token = f.with_context(|ctx| preview_token(editor.handle(ctx,
                Request::StaffMovePreview { staff: 1, team: 8 }).unwrap(), 1));
            let staff = f.staff.get_mut(&1).unwrap();
            if change_role {
                staff["role"] = json!("HeadCoach");
            } else {
                staff["contract"]["InContract"]["recruit_requests"] = json!([{"team_id":4}]);
            }
            let expected = (f.staff.clone(), f.team.clone(), f.destination.clone());
            f.with_context(|ctx| {
                assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "stale_preview");
                assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "preview_expired");
            });
            assert_eq!((f.staff, f.team, f.destination), expected);
        }
    }
}

#[test]
fn rejected_staff_contract_leaves_active_club_assignments_intact() {
    for role in ["Scouter", "Analyst", "TrainingCoach"] {
        let mut f = assigned_staff(role);
        f.reject_writes_to = Some(1);
        let expected = (f.staff.clone(), f.team.clone(), f.destination.clone());
        let mut editor = EditorState::default();
        f.with_context(|ctx| {
            let token = preview_token(editor.handle(ctx,
                Request::StaffMovePreview { staff: 1, team: 8 }).unwrap(), 1);
            assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "game_rejected_edit");
        });
        assert_eq!((f.staff, f.team, f.destination), expected);
    }
}

#[test]
fn staff_round_trip_preserves_combined_payroll_and_club_accounts() {
    // Staff IDs overlap player IDs. Include incumbents and equal salaries so
    // neither a name lookup nor a wage match can stand in for the record ID.
    let mut f = assigned_staff("TrainingCoach");
    let template = f.staff[&1].clone();
    for (id, role, employer, wage) in [
        (1, "TrainingCoach", 7, 88.5),
        (2, "Scouter", 7, 91.25),
        (3, "Analyst", 7, 96.0),
        (4, "TrainingCoach", 8, 88.5),
        (5, "HeadCoach", 7, 142.5),
    ] {
        let mut staff = template.clone();
        staff["role"] = json!(role);
        staff["contract"]["InContract"]["team_id"] = json!(employer);
        staff["contract"]["InContract"]["weekly_salary"] = json!(wage);
        f.staff.insert(id, staff);
    }
    f.team["total_balance"] = json!(23000);
    f.team["salary_budget"] = json!(41000);
    let buyer = f.destination.as_mut().unwrap();
    buyer["total_balance"] = json!(15500);
    buyer["salary_budget"] = json!(7500);
    let accounts = (f.team.clone(), f.destination.clone());
    let initial = f.staff.clone();
    let players = f.athletes.clone();
    let weekly = |f: &Fixture, team: usize| -> f64 {
        f.staff.values().chain(f.athletes.values())
            .map(|p| &p["contract"]["InContract"])
            .filter(|c| c["team_id"] == team)
            .map(|c| c["weekly_salary"].as_f64().unwrap()).sum()
    };
    let baseline = (weekly(&f, 7), weekly(&f, 8));
    let mut editor = EditorState::default();
    for (staff, team, shifted) in [
        (1, 8, 88.5), (2, 8, 179.75), (3, 8, 275.75),
        (2, 7, 184.5), (3, 7, 88.5), (1, 7, 0.0),
    ] {
        f.with_context(|ctx| {
            let req = Request::StaffMovePreview { staff, team };
            let token = preview_token(editor.handle(ctx, req).unwrap(), 1);
            let result = editor.handle(ctx, Request::ConfirmReview { token }).unwrap();
            assert!(matches!(result, Response::Applied { count: 1 }));
            assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "preview_expired");
        });
        assert_eq!(f.staff[&staff]["contract"]["InContract"]["team_id"], team);
        assert_eq!(weekly(&f, 7), baseline.0 - shifted);
        assert_eq!(weekly(&f, 8), baseline.1 + shifted);
        assert_eq!(f.team, accounts.0);
        assert_eq!(f.destination, accounts.1);
        assert_eq!(f.athletes, players);
    }
    assert_eq!(f.staff, initial);
    assert!(f.transfers.is_empty());
}

#[test]
fn generic_edits_cannot_clear_or_reschedule_a_retirement() {
    let mut fixture = Fixture::with_players();
    let decision = json!({"Decided": {"retire_after_year": 2027}});
    fixture.athletes.get_mut(&1).unwrap()["retirement"] = decision.clone();
    let original = fixture.athletes.clone();
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        for (key, before, after) in [
            ("retirement", decision, json!("Active")),
            ("retirement.Decided.retire_after_year", json!(2027), json!(2028)),
        ] {
            let token = preview_token(editor.handle(ctx, Request::Preview {
                edits: vec![stat_edit(1, 40, 55)],
            }).unwrap(), 1);
            let edit = Edit {
                kind: RecordKind::Athlete, id: 1, key: key.into(), before, after: after.clone(),
            };
            let mixed = Request::Preview { edits: vec![stat_edit(1, 40, 55), edit] };
            assert_eq!(editor.handle(ctx, mixed).unwrap_err(), "field_unavailable");
            assert!(editor.handle(ctx, Request::Apply { token }).is_err());
            let bulk = Request::BulkPreview {
                kind: RecordKind::Athlete, ids: vec![1, 2], key: key.into(), after,
            };
            assert_eq!(editor.handle(ctx, bulk).unwrap_err(), "bulk_field_unavailable");
        }
    });
    assert_eq!(fixture.athletes, original);
}

#[test]
fn stat_apply_and_undo_preserve_pending_retirements_for_signed_and_free_players() {
    let mut fixture = Fixture::with_players();
    fixture.athletes.get_mut(&2).unwrap()["contract"] = json!({"FreeAgent": {"requests": []}});
    for player in fixture.athletes.values_mut() {
        player["retirement"] = json!({"Decided": {"retire_after_year": 2027}});
        player["became_staff_id"] = Value::Null;
    }
    let original = fixture.athletes.clone();
    let mut expected = original.clone();
    expected.get_mut(&1).unwrap()["stat"]["last_hit"] = json!(55);
    expected.get_mut(&2).unwrap()["stat"]["last_hit"] = json!(65);
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let edits = vec![stat_edit(1, 40, 55), stat_edit(2, 60, 65)];
        let token = preview_token(editor.handle(ctx, Request::Preview { edits }).unwrap(), 2);
        assert!(matches!(editor.handle(ctx, Request::Apply { token }), Ok(Response::Applied { count: 2 })));
    });
    assert_eq!(fixture.athletes, expected);
    fixture.with_context(|ctx| {
        assert!(matches!(editor.handle(ctx, Request::Undo), Ok(Response::Applied { count: 2 })));
    });
    assert_eq!(fixture.athletes, original);
}

#[test]
fn retired_athletes_are_not_free_agents_but_their_staff_careers_remain_available() {
    let mut fixture = Fixture::with_players();
    for player in fixture.athletes.values_mut() {
        player["contract"] = json!({"FreeAgent": {"requests": []}});
    }
    let former = fixture.athletes.get_mut(&1).unwrap();
    former["retirement"] = json!("Retired");
    former["became_staff_id"] = json!(1);
    fixture.athletes.get_mut(&2).unwrap()["retirement"] = json!({"Decided": {"retire_after_year": 2028}});
    fixture.staff.insert(1, json!({
        "name": "Player 1", "former_athlete_id": 1, "retirement": "Active",
        "contract": {"FreeAgent": {"requests": []}}
    }));
    for fragments_only in [false, true] {
        fixture.fragments_only = fragments_only;
        fixture.with_context(|ctx| {
            let players = records::list(ctx, RecordKind::Athlete).unwrap();
            assert_eq!(players.len(), 1);
            assert_eq!(players[0].id, 2);
            assert!(players[0].free_agent);
            assert_eq!(records::list(ctx, RecordKind::Staff).unwrap()[0].id, 1);
            assert_eq!(records::player_contract(ctx, 1).unwrap_err(), "record_unavailable");
            assert!(records::signed_wage(ctx, 1).unwrap().is_none());
        });
    }
    fixture.fragments_only = false;
    fixture.with_context(|ctx| {
        assert!(records::detail(ctx, RecordKind::Athlete, 1).is_err());
        assert!(records::detail(ctx, RecordKind::Staff, 1).is_ok());
        assert!(records::detail(ctx, RecordKind::Athlete, 2).is_ok());
    });
}

#[test]
fn retirement_between_preview_and_apply_blocks_free_agent_signing_even_if_contract_is_unchanged() {
    let mut fixture = transfer_fixture();
    let player = fixture.athletes.get_mut(&1).unwrap();
    player["contract"] = json!({"FreeAgent": {"requests": []}});
    player["retirement"] = json!({"Decided": {"retire_after_year": 2027}});
    let mut editor = EditorState::default();
    let sign = || Request::TransferPreview { athlete: 1, team: 8 };
    let token = fixture.with_context(|ctx| preview_token(editor.handle(ctx, sign()).unwrap(), 2));
    fixture.athletes.get_mut(&1).unwrap()["retirement"] = json!("Retired");
    let before = fixture.athletes.clone();
    fixture.with_context(|ctx| {
        assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "record_unavailable");
        assert_eq!(editor.handle(ctx, sign()).unwrap_err(), "record_unavailable");
    });
    assert_eq!(fixture.athletes, before);
    assert!(fixture.transfers.is_empty());
}

#[test]
fn retired_member_invalidates_the_entire_pending_attribute_batch() {
    let mut fixture = Fixture::with_full_attributes();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| max_attributes(&mut editor, ctx, vec![1, 2], 2));
    fixture.athletes.get_mut(&2).unwrap()["retirement"] = json!("Retired");
    let before = fixture.athletes.clone();
    fixture.with_context(|ctx| {
        assert_eq!(editor.handle(ctx, Request::ConfirmReview { token }).unwrap_err(), "record_unavailable");
        assert!(records::batch_fields(ctx, RecordKind::Athlete, 2, Section::Stats).is_err());
    });
    assert_eq!(fixture.athletes, before);
}

fn renewal_fixture() -> Fixture {
    let mut fixture = Fixture::with_players();
    fixture.team = json!({"name": "Test Club"});
    for player in fixture.athletes.values_mut() {
        player["retirement"] = json!("Active");
        player["past_contracts"] = json!([{
            "team_id": 7, "loan": false, "academy": false, "weekly_salary": 70.5,
            "start_date": "2026-01-01T00:00:00", "end_date": "2027-12-31T23:59:59"
        }]);
        let terms = &mut player["contract"]["InContract"];
        terms["transfer_fee"] = json!(0.0);
        terms["start_date"] = json!("2027-12-31T23:59:59");
        terms["end_date"] = json!("2029-12-31T23:59:59");
        terms["recruit_requests"] = json!([{"kind":"Resign", "team_id":7,
            "phase":[{"state":"Waiting","is_ask":true,"is_draft":false,"weekly_salary":180.5}]}]);
        terms["incentives"] = json!([{"OnPog":{"bonus":12.0}}]);
    }
    fixture
}

fn renewal_request(scope: Option<EditScope>) -> Request {
    Request::RenewalPreview { min: Some(25), max: Some(100), scope }
}

#[test]
fn renewal_preview_respects_selection_and_only_adjusts_the_signed_wage() {
    let mut fixture = renewal_fixture();
    let before = fixture.athletes.clone();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| {
        let result = editor.handle(ctx, renewal_request(Some(EditScope::Ids(vec![1, 1])))).unwrap();
        assert!(matches!(&result, Response::Preview { changes, .. } if changes[0].label == "renewal_wage"));
        preview_token(result, 1)
    });
    assert_eq!(fixture.athletes, before);
    fixture.with_context(|ctx| {
        editor.handle(ctx, Request::Apply { token }).unwrap();
        assert!(editor.handle(ctx, Request::Apply { token }).is_err());
    });
    let mut expected = before.clone();
    expected.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(25.0);
    assert_eq!(fixture.athletes, expected);
    fixture.with_context(|ctx| {
        assert!(editor.handle(ctx, Request::Undo).is_err());
        editor.handle(ctx, Request::WageUndo { token }).unwrap();
    });
    assert_eq!(fixture.athletes, before);
}

#[test]
fn renewals_exclude_moves_loans_academies_gaps_and_unconfirmed_terms() {
    for (path, value) in [
        ("/past_contracts/0/team_id", json!(8)),
        ("/past_contracts/0/loan", json!(true)),
        ("/past_contracts/0/academy", json!(true)),
        ("/past_contracts/0/end_date", json!("2027-12-30T23:59:59")),
        ("/past_contracts/0/start_date", json!("2028-01-01T00:00:00")),
        ("/past_contracts", json!([])),
        ("/contract/InContract/transfer_fee", json!(20.0)),
        ("/contract/InContract/end_date", json!("invalid")),
        ("/contract", json!({"FreeAgent":{"requests":[]}})),
        ("/retirement", json!("Retired")),
    ] {
        let mut fixture = renewal_fixture();
        *fixture.athletes.get_mut(&1).unwrap().pointer_mut(path).unwrap() = value;
        let mut editor = EditorState::default();
        fixture.with_context(|ctx| {
            let only_first = renewal_request(Some(EditScope::Ids(vec![1])));
            assert_eq!(editor.handle(ctx, only_first).unwrap_err(), "no_renewal_changes", "{path}");
            let token = preview_token(editor.handle(ctx, renewal_request(None)).unwrap(), 1);
            editor.handle(ctx, Request::Apply { token }).unwrap();
        });
        assert_eq!(fixture.wage(2), &json!(100.0));
    }
}

#[test]
fn renewal_batch_rechecks_employer_and_term_on_apply_and_undo() {
    let mut fixture = renewal_fixture();
    let mut editor = EditorState::default();
    let token = fixture.with_context(|ctx| preview_token(editor.handle(ctx, renewal_request(None)).unwrap(), 2));
    fixture.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["team_id"] = json!(8);
    fixture.with_context(|ctx| {
        assert_eq!(editor.handle(ctx, Request::Apply { token }).unwrap_err(), "stale_preview");
    });
    assert_eq!(fixture.wage(1), &json!(10.0));
    fixture.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["team_id"] = json!(7);
    let fresh_token = fixture.with_context(|ctx| {
        let req = renewal_request(Some(EditScope::Roster(7)));
        let token = preview_token(editor.handle(ctx, req).unwrap(), 2);
        editor.handle(ctx, Request::Apply { token }).unwrap();
        token
    });
    fixture.athletes.get_mut(&2).unwrap()["contract"]["InContract"]["end_date"] = json!("2030-12-31T23:59:59");
    fixture.with_context(|ctx| assert_eq!(editor.handle(ctx, Request::WageUndo { token: fresh_token }).unwrap_err(), "stale_preview"));
    assert_eq!(fixture.wage(1), &json!(25.0));
    assert_eq!(fixture.wage(2), &json!(100.0));
}

#[test]
fn rejected_renewal_wage_rolls_back_the_whole_review() {
    let mut fixture = renewal_fixture();
    let before = fixture.athletes.clone();
    fixture.reject_writes_to = Some(2);
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let token = preview_token(editor.handle(ctx, renewal_request(None)).unwrap(), 2);
        assert!(editor.handle(ctx, Request::Apply { token }).is_err());
    });
    assert_eq!(fixture.athletes, before);
}

fn manager_offer(ask: bool, state: &str) -> Value {
    let mut phases = vec![json!({"state":"Waiting", "is_draft":false, "is_ask":false, "weekly_salary":2400000.0})];
    if ask {
        phases.push(json!({"state":state, "is_draft":false, "is_ask":true, "weekly_salary":3965105.305188762}));
    }
    json!({"FreeAgent":{"requests":[{"team_id":7,"kind":"Recruit","phase":phases}]}})
}

#[test]
fn manager_counteroffer_and_final_approval_require_a_native_reply() {
    use crate::protocol::OfferAction::*;
    for (state, reason) in [("Waiting", "offer_reply_in_news"), ("PendingFinalApproval", "offer_final_approval")] {
        let mut fixture = Fixture::with_players();
        fixture.athletes.get_mut(&1).unwrap()["contract"] = manager_offer(true, state);
        let original = fixture.athletes.clone();
        let mut editor = EditorState::default();
        fixture.with_context(|ctx| {
            for action in [LimitWage, Accept, ClearCooldown] {
                let req = Request::OfferPreview { athlete: 1, action };
                assert_eq!(editor.handle_owned(ctx, req, Some(7)).unwrap_err(), reason);
                assert!(editor.preview.is_none());
            }
        });
        assert_eq!(fixture.athletes, original);
    }
}

#[test]
fn counteroffer_arriving_after_review_invalidates_outgoing_changes() {
    use crate::protocol::OfferAction::*;
    for action in [LimitWage, Accept] {
        let mut fixture = Fixture::with_players();
        fixture.athletes.get_mut(&1).unwrap()["contract"] = manager_offer(false, "Waiting");
        let mut editor = EditorState::default();
        editor.signing_policy = Some(SigningPolicy { min: None, max: Some(2000000) });
        let token = fixture.with_context(|ctx| {
            let request = Request::OfferPreview { athlete: 1, action };
            preview_token(editor.handle_owned(ctx, request, Some(7)).unwrap(), 1)
        });
        fixture.athletes.get_mut(&1).unwrap()["contract"] = manager_offer(true, "Waiting");
        let before = fixture.athletes.clone();
        fixture.with_context(|ctx| {
            let apply = Request::ConfirmReview { token };
            assert_eq!(editor.handle_owned(ctx, apply, Some(7)).unwrap_err(), "stale_preview");
        });
        assert_eq!(fixture.athletes, before);
    }
}

#[test]
fn retirement_year_is_in_player_details_only_and_cannot_be_edited() {
    let mut fixture = Fixture::with_players();
    fixture.athletes.get_mut(&1).unwrap()["retirement"] = json!({"Decided":{"retire_after_year":2027}});
    fixture.athletes.get_mut(&2).unwrap()["contract"] = json!({"FreeAgent":{"requests":[]}});
    fixture.athletes.get_mut(&2).unwrap()["retirement"] = json!({"Decided":{"retire_after_year":2028}});
    fixture.staff.insert(3, json!({"name":"Scout","retirement":{"Decided":{"retire_after_year":2028}}}));
    fixture.with_context(|ctx| {
        for (id, year) in [(1, 2027), (2, 2028)] {
            let detail = records::detail(ctx, RecordKind::Athlete, id).unwrap();
            assert_eq!(detail.retirement_year, Some(year));
            assert!(!detail.fields.iter().any(|f| f.key.contains("retirement")));
            let encoded = serde_json::to_vec(&detail).unwrap();
            assert_eq!(serde_json::from_slice::<crate::protocol::RecordDetail>(&encoded).unwrap().retirement_year, Some(year));
        }
        assert_eq!(records::detail(ctx, RecordKind::Staff, 3).unwrap().retirement_year, None);
    });
}

#[test]
fn uncertain_decisions_and_contract_expiry_do_not_produce_retirement_headings() {
    for status in [
        json!("Active"), Value::Null, json!({"Decided":null}), json!({"Decided":{"retire_after_year":"2027"}}),
        json!({"Decided":{"retire_after_year":-1}}), json!({"Decided":{"retire_after_year":99999}}),
        json!({"Decided":{"retire_after_year":2027},"Active":true}),
    ] {
        let mut fixture = Fixture::with_players();
        let p = fixture.athletes.get_mut(&1).unwrap();
        p["retirement"] = status;
        p["contract"]["InContract"]["end_date"] = json!("2027-12-31T23:59:59");
        fixture.with_context(|ctx| {
            let detail = records::detail(ctx, RecordKind::Athlete, 1).unwrap();
            assert_eq!(detail.retirement_year, None);
            let wire = serde_json::to_value(detail).unwrap();
            assert!(wire.get("retirement_year").is_none());
            assert_eq!(serde_json::from_value::<crate::protocol::RecordDetail>(wire).unwrap().retirement_year, None);
        });
    }
}

#[test]
fn roster_preview_keeps_the_club_unchanged_and_preserves_an_edit_review() {
    let mut f = Fixture::with_full_attributes();
    f.team = json!({"name":"Test club","logo":"custom:example"});
    f.athletes.get_mut(&1).unwrap()["champion_proficiency"] =
        json!({"monk":{"value":730,"floor":360}});
    let before = f.athletes.clone();
    let mut editor = EditorState::default();
    let token = f.with_context(|ctx| {
        let token = preview_token(editor.handle(ctx, Request::Preview {
            edits: vec![stat_edit(1,40,42)],
        }).unwrap(),1);
        let request = Request::Roster { player: Some(1), club: None, navigating: false };
        let Response::Roster(s) = editor.handle(ctx,request).unwrap() else {panic!("expected roster")};
        assert_eq!(s.crest.as_deref(),Some("custom:example"));
        assert_eq!(s.members.len(),2);
        assert_eq!(s.champs[0].value,730);
        assert_eq!(s.members[1].skills[0],Some(60));
        assert!(editor.handle(ctx,Request::Roster {player:Some(999),club:None,navigating:true}).is_err());
        token
    });
    assert_eq!(before,f.athletes);
    assert!(f.transfers.is_empty());
    f.with_context(|ctx| {
        editor.handle(ctx,Request::Apply{token}).unwrap();
        editor.handle(ctx,Request::Roster{player:None,club:Some(7),navigating:false}).unwrap();
        editor.handle(ctx,Request::Undo).unwrap();
    });
    assert_eq!(before,f.athletes);
}

#[test]
fn unattached_player_does_not_borrow_the_managers_roster() {
    let mut f = Fixture::with_full_attributes();
    f.athletes.get_mut(&1).unwrap()["contract"] = json!({"FreeAgent":{}});
    f.with_context(|ctx| {
        let s = crate::roster::snapshot(ctx,Some(1),Some(7), &mut None).unwrap();
        assert_eq!(s.members.len(),1);
        assert!(s.team.is_empty() && s.crest.is_none() && s.wage.is_none());
    });
}


#[test]
fn roster_navigation_rechecks_contracts_skills_and_explicit_refresh() {
    let mut fixture = Fixture::with_full_attributes();
    fixture.team = json!({"name":"Test club"});
    let mut editor = EditorState::default();
    let mut read = |fixture: &mut Fixture, player, navigating| {
        fixture.with_context(|ctx| {
            let request = Request::Roster { player: Some(player), club: None, navigating };
            let Response::Roster(s) = editor.handle(ctx, request).unwrap() else { panic!("expected roster") };
            s
        })
    };
    assert_eq!(read(&mut fixture,1,false).members.len(),2);
    fixture.athletes.get_mut(&1).unwrap()["stat"]["last_hit"]=json!(79);
    let data = read(&mut fixture,2,true);
    assert_eq!(data.members.iter().find(|m|m.id==1).unwrap().skills[0],Some(79));
    fixture.athletes.get_mut(&1).unwrap()["contract"]=json!({"FreeAgent":{}});
    assert_eq!(read(&mut fixture,2,true).members.len(),1);
    fixture.athletes.get_mut(&1).unwrap()["contract"]=json!({"InContract":{"team_id":7}});
    assert_eq!(read(&mut fixture,2,false).members.len(),2);
    assert!(editor.members.is_some());
    editor.clear_browse();
    assert!(editor.members.is_none());
}

#[path = "host_tests/safety.rs"]
mod safety;
#[path = "host_tests/clubs.rs"]
mod clubs;
#[path = "host_tests/coaching.rs"]
mod coaching;
#[path = "host_tests/groups.rs"]
mod groups;

#[path = "host_tests/review_guard.rs"]
mod review_guard;

#[path="host_tests/office.rs"]
mod management;

#[test]
fn economy_undo_ownership_covers_checked_roster_career_and_renewals() {
    for req in [
        Request::ScopedSalaryPreview { min: Some(25), max: None, scope: Some(EditScope::Ids(vec![1])) },
        Request::ScopedSalaryPreview { min: Some(25), max: None, scope: Some(EditScope::Roster(7)) },
        Request::ScopedSalaryPreview { min: Some(25), max: None, scope: None },
        renewal_request(None),
    ] {
        let mut f = renewal_fixture();
        let mut editor = EditorState::default();
        let before = f.athletes.clone();
        let token = f.with_context(|ctx| {
            let Response::Preview { token, .. } = editor.handle(ctx, req).unwrap() else { panic!() };
            editor.handle(ctx, Request::Apply { token }).unwrap();
            token
        });
        let applied = f.athletes.clone();
        assert_ne!(before, applied);
        f.with_context(|ctx| {
            assert!(editor.handle(ctx, Request::Undo).is_err());
            assert!(editor.handle(ctx, Request::WageUndo { token: token + 1 }).is_err());
        });
        assert_eq!(f.athletes, applied);
        f.with_context(|ctx| {
            editor.handle(ctx, Request::WageUndo { token }).unwrap();
            assert!(editor.handle(ctx, Request::WageUndo { token }).is_err());
        });
        assert_eq!(f.athletes, before);
    }
}

#[test]
fn workspace_undo_ownership_excludes_economy_even_for_a_single_wage() {
    let mut f = renewal_fixture();
    let before = f.athletes.clone();
    let mut editor = EditorState::default();
    f.with_context(|ctx| {
        let edits = vec![Edit { kind: RecordKind::Athlete, id: 1, key: records::WAGE_KEY.into(),
            before: json!(10.0), after: json!(25.0) }];
        let token = preview_token(editor.preview_edits(ctx, edits).unwrap(), 1);
        editor.handle(ctx, Request::Apply { token }).unwrap();
        assert!(editor.handle(ctx, Request::WageUndo { token }).is_err());
        editor.handle(ctx, Request::Undo).unwrap();
    });
    assert_eq!(f.athletes, before);
}

#[path="host_tests/continuity.rs"]
mod continuity;
#[path = "host_tests/pay_safety.rs"]
mod pay_safety;

#[test]
fn renewal_review_rejects_departure_or_history_drift_before_any_wage_write() {
    for change in 0..4 {
        let mut f = renewal_fixture();
        let mut editor = EditorState::default();
        let token = f.with_context(|ctx| preview_token(editor.handle(ctx, renewal_request(None)).unwrap(), 2));
        let p = f.athletes.get_mut(&2).unwrap();
        match change {
            0 => p["retirement"] = json!({"Decided":{"retire_after_year":2028}}),
            1 => p["past_contracts"][0]["weekly_salary"] = json!(77.0),
            2 => p["past_contracts"].as_array_mut().unwrap().insert(0, json!({"team_id": 11})),
            _ => p["academy_of"] = json!(0),
        }
        let before = f.athletes.clone();
        f.with_context(|ctx| {
            assert_eq!(editor.handle(ctx, Request::Apply { token }).unwrap_err(), "stale_preview", "{change}");
        });
        assert_eq!(f.athletes, before);
    }
}

#[test]
fn renewal_undo_rejects_changed_history_even_if_the_current_term_is_unchanged() {
    let mut f = renewal_fixture();
    let mut editor = EditorState::default();
    let token = f.with_context(|ctx| {
        let token = preview_token(editor.handle(ctx, renewal_request(None)).unwrap(), 2);
        editor.handle(ctx, Request::Apply { token }).unwrap();
        token
    });
    f.athletes.get_mut(&1).unwrap()["past_contracts"][0]["transfer_fee"] = json!(10.0);
    let before = f.athletes.clone();
    f.with_context(|ctx| {
        assert_eq!(editor.handle(ctx, Request::WageUndo { token }).unwrap_err(), "stale_preview");
    });
    assert_eq!(f.athletes, before);
}

#[test]
fn renewal_review_skips_unknown_departure_and_ambiguous_signed_roles() {
    for change in 0..7 {
        let mut f = renewal_fixture();
        let p = f.athletes.get_mut(&1).unwrap();
        match change {
            0 => p["retirement"] = Value::Null,
            1 => p["retirement"] = json!("Other"),
            2 => p["contract"]["InContract"]["loan"] = json!(true),
            3 => p["contract"]["InContract"]["academy"] = json!(true),
            4 => p["academy_of"] = json!(0),
            5 => p["retirement"] = json!({"Decided":{"retire_after_year":0}}),
            _ => p["contract"]["InContract"]["loan"] = Value::Null,
        }
        f.with_context(|ctx| {
            let req = renewal_request(Some(EditScope::Ids(vec![1])));
            assert_eq!(EditorState::default().handle(ctx, req).unwrap_err(), "no_renewal_changes", "{change}");
        });
    }
}

#[test]
fn renewal_wage_preserves_announced_exit_offers_history_and_incentives() {
    let mut f = renewal_fixture();
    let mut s = EditorState::default();
    let p = f.athletes.get_mut(&1).unwrap();
    p["retirement"] = json!({"Decided":{"retire_after_year":2028}});
    p["academy_of"] = Value::Null;
    let before = f.athletes.clone();
    let mut paid = before.clone();
    paid.get_mut(&1).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(25.0);
    let token = f.with_context(|ctx| {
        let req = renewal_request(Some(EditScope::Ids(vec![1])));
        let token = preview_token(s.handle(ctx, req).unwrap(), 1);
        s.handle(ctx, Request::Apply { token }).unwrap();
        token
    });
    assert_eq!(f.athletes, paid);
    f.with_context(|ctx| { s.handle(ctx, Request::WageUndo { token }).unwrap(); });
    assert_eq!(f.athletes, before);
}

#[test]
fn p57_explicitly_conflicting_athlete_id_is_never_a_roster_target() {
    let mut world = Fixture::with_full_attributes();
    for invalid in [json!(2), json!(-1), json!("1"), Value::Null] {
        world.athletes.get_mut(&1).unwrap()["id"] = invalid;
        world.with_context(|ctx| {
            assert!(crate::roster::snapshot(ctx, Some(1), Some(7), &mut None).is_err());
            assert!(crate::records::read_document(ctx, RecordKind::Athlete, 1).is_err());
        });
    }
    assert_eq!(world.write_attempts, 0);
}
#[path="host_tests/bridge.rs"]
mod bridge;

#[path="host_tests/employment.rs"]
mod employment_cases;

#[test]
fn rc2_failed_moves_never_reuse_a_confirmation_or_leave_a_lineup_gap() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let before = (f.team.clone(), f.athletes.clone());
    for i in 0..32 {
        f.reject_writes_to = (i % 2 == 0).then_some(7);
        f.reject_transfer = i % 2 != 0;
        let token = preview_token(paid_preview(&mut f, &mut editor), 5);
        let count = f.transfers.len();
        f.with_context(|ctx| {
            assert!(editor.handle(ctx, Request::ConfirmReview { token }).is_err());
            assert!(editor.handle(ctx, Request::ConfirmReview { token }).is_err());
        });
        assert_eq!(f.transfers.len(), count + i % 2);
        assert_eq!(f.team, before.0);
        assert_eq!(f.athletes, before.1);
    }
}
