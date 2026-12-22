use super::super::super::EditorWorkspace;
use super::*;
use crate::roster_browse::RosterIndex;

fn row(id: usize) -> RecordSummary {
    RecordSummary {
        kind: Athlete,
        id,
        name: "Twin".into(),
        subtitle: "Stars".into(),
        team_id: Some(id % 2),
        region_id: Some(0),
        age: Some(16 + id as i64),
        rating: Some(55.25),
        potential: Some((95 - id % 20) as i64),
        salary: Some(10.37),
        contract_end: Some("2027-12-31".into()),
        positions: vec!["mid".into(), "top".into()],
        free_agent: false,
    }
}
fn state() -> State {
    let mut s = State {
        open: true,
        workspace: Some(EditorWorkspace::default()),
        page_size: 27,
        ..State::default()
    };
    s.park_directory();
    s.browse.loaded = true;
    s.browse.total = 24;
    s.browse.pages = 2;
    s.browse.records = (0..ROWS).map(row).collect();
    s
}
#[test]
fn every_filter_preserves_zero_and_inverted_ranges_are_refused() {
    let mut s = state();
    let b = &mut s.browse;
    b.filters = BrowseFilters {
        team: Some(0),
        region: Some(0),
        age_min: Some(0),
        age_max: Some(22),
        potential_min: Some(0),
        potential_max: Some(100),
        free_agents: true,
        position: Some("support".into()),
        ids: Some([0].into()),
    };
    s.scout.sync(b);
    assert_eq!(s.scout.submitted(b).unwrap().1, b.filters);
    for (index, value) in [
        (1, "-1"),
        (2, "abc"),
        (3, "23"),
        (4, "-1"),
        (5, "101"),
        (6, "5.0"),
    ] {
        s.scout.sync(b);
        s.scout.values[index] = value.into();
        assert_eq!(s.scout.submitted(b).unwrap_err(), "invalid_filter")
    }
}
#[test]
fn drafts_do_not_resurrect_lists_or_accept_long_queries() {
    let mut s = state();
    s.browse.filters.ids = Some([1].into());
    s.scout.sync(&s.browse);
    s.browse.filters.ids = None;
    s.scout.values[0] = "語".repeat(100);
    assert!(s.scout.submitted(&s.browse).unwrap().1.ids.is_none());
    s.scout.values[0].push('語');
    assert_eq!(s.scout.submitted(&s.browse).unwrap_err(), "bx_query_limit");
    assert_eq!(workspace_label(&"한".repeat(65)), None);
    assert!(workspace_label(&"한".repeat(64)).is_some());
}
#[test]
fn all_three_search_browsers_and_players_keep_their_own_checks() {
    let mut s = State::default();
    s.browse.selection.insert(177);
    s.browse.query = "outside".into();
    s.park_directory();
    for (k, id) in [(Athlete, 0), (Team, 4), (Staff, 8)] {
        s.scout_switch(k);
        assert!(s.browse.selection.is_empty());
        s.browse.selection.insert(id);
        s.browse.query = format!("id:{id}");
    }
    s.unpark_directory(false);
    assert_eq!(s.area, Area::Players);
    assert_eq!(s.browse.query, "outside");
    assert_eq!(s.browse.selection, [177].into());
    for (k, id) in [(Athlete, 0), (Team, 4), (Staff, 8)] {
        let b = &s.browser_cache[&(Area::Search, k)];
        assert_eq!(b.selection, [id].into());
        assert_eq!(b.query, format!("id:{id}"));
    }
}
#[test]
fn workspace_and_scouting_share_search_without_page_drift() {
    let mut s = state();
    s.browse.page = 4;
    s.browse.anchor = Some(48);
    s.browse.selection = [2, 60].into();
    s.browse.sort = BrowseSort::Potential;
    s.browse.filters.team = Some(0);
    for _ in 0..4 {
        s.unpark_directory(true);
        assert_eq!(s.browse.page, 1);
        assert!(!s.browse.loaded);
        s.browse.accept_anchor(1, 27, 100);
        s.park_directory();
        assert_eq!(s.browse.page, 4);
        assert_eq!(s.browse.selection, [2, 60].into());
        assert_eq!(s.browse.sort, BrowseSort::Potential);
        assert_eq!(s.scout.values[1], "0");
    }
    s.browse.accept_anchor(0, 12, 1);
    assert_eq!(s.browse.anchor, Some(0));
}
#[test]
fn empty_partial_clamped_and_malformed_replies() {
    let mut s = state();
    s.scout.pending_page = usize::MAX;
    assert!(s.valid_results(0, 1, 0, &[], 0));
    assert!(s.valid_results(1, 2, 13, &[row(42)], 0));
    assert!(!s.valid_results(1, 2, 13, &[], 0));
    assert!(!s.valid_results(0, 2, 13, &s.browse.records, 0));
    assert!(!s.valid_results(1, 2, 14, &[row(1), row(1)], 0));
    assert!(!s.valid_results(
        1,
        2,
        13,
        &[RecordSummary {
            kind: Staff,
            ..row(1)
        }],
        0
    ));
    assert!(!s.valid_results(0, 0, 0, &[], 0));
    assert!(!s.valid_results(1, 2, 13, &[row(42)], 1));
    s.browse.selection = [42].into();
    assert!(!s.valid_results(1, 2, 13, &[row(42)], 1));
    assert!(!s.valid_results(0, 1, 0, &[], 0));
    assert!(s.valid_results(0, 1, 0, &[], 1));
}
#[test]
fn list_and_tag_intersection_keeps_all_three_selection_counts_exact() {
    let mut s = state();
    s.browse.query = "tag:blue".into();
    s.browse.filters.ids = Some((0..17).collect());
    for id in 1..20 {
        s.workspace
            .as_mut()
            .unwrap()
            .tags
            .insert(id, "Blue star".into());
    }
    let (q, f) = s.search_request();
    assert_eq!(f.ids, Some((1..17).collect()));
    let mut index = RosterIndex::new((0..25).map(row).collect());
    s.browse.selection = [0, 1, 13, 18].into();
    for (page, counts) in [(0, (1, 1, 2)), (1, (1, 1, 2))] {
        s.prepare_results(page, ROWS);
        let a = index.page(&q, &f, BrowseSort::Name, page, ROWS, &s.browse.selection);
        assert!(s.valid_results(a.page, a.pages, a.total, &a.records, a.hidden_selected));
        s.browse.records = a.records;
        s.browse.hidden_selected = a.hidden_selected;
        assert_eq!(s.browse.counts(), counts);
        assert_eq!(s.browse.selection, [0, 1, 13, 18].into())
    }
}
#[test]
fn same_name_never_grants_tag_authority_to_a_different_id_or_kind() {
    let mut s = state();
    s.inspect(Pane::Card(Athlete, 0));
    assert!(s.can_tag(0));
    assert!(!s.can_tag(1));
    s.inspect(Pane::Card(Staff, 0));
    assert_eq!(s.scout.pane, Pane::Card(Athlete, 0));
    s.browse.records.remove(0);
    assert!(!s.can_tag(0));
    s.reconcile_scout();
    assert_eq!(s.scout.pane, Pane::Filters);
    s.prepare_results(1, ROWS);
    assert!(s.browse.visible(Athlete, 1).is_none());
}
#[test]
fn replace_and_delete_consent_are_bound_to_the_name_and_exact_sets() {
    let mut s = state();
    s.inspect(Pane::Lists);
    s.scout.values[LIST] = " Top ".into();
    s.selected_list = Some("Top".into());
    s.browse.selection.insert(3);
    s.workspace
        .as_mut()
        .unwrap()
        .lists
        .insert("Top".into(), [0, 1].into());
    let save = s.consent_for(false).unwrap();
    let delete = s.consent_for(true).unwrap();
    assert_ne!(save, delete);
    s.browse.selection = [4].into();
    assert_ne!(s.consent_for(false), Some(save));
    s.workspace
        .as_mut()
        .unwrap()
        .lists
        .insert("Top".into(), [0, 2].into());
    assert_ne!(s.consent_for(true), Some(delete));
    s.scout.pane = Pane::Filters;
    assert!(s.consent_for(true).is_none());
}
#[test]
fn modal_exposes_only_confirm_and_cancel_and_no_fields() {
    let mut s = state();
    for c in [
        Consent::Delete("Top".into(), [0].into()),
        Consent::Replace("Top".into(), [0].into(), [1].into()),
    ] {
        s.scout.consent = Some(c);
        let mut u = Ui::new(1.);
        s.scout_panel(&mut u, true);
        assert_eq!(
            u.buttons.iter().map(|b| b.1).collect::<Vec<_>>(),
            vec![
                Input::Scout(Command::Cancel),
                Input::Scout(Command::Confirm)
            ]
        );
        assert!(u.fields.is_empty());
    }
}
#[test]
fn all_panels_fit_native_budget_and_never_overlap_at_three_sizes() {
    fn overlap([x, y, w, h]: [i32; 4], [a, b, c, d]: [i32; 4]) -> bool {
        x < a + c && x + w > a && y < b + d && y + h > b
    }
    let mut s = state();
    s.browse.records[0].name = "長い名前".repeat(40);
    s.browse.selection.insert(0);
    s.selected_list = Some("Star".into());
    s.workspace
        .as_mut()
        .unwrap()
        .lists
        .insert("Star".into(), [0].into());
    s.browse.active_saved_list = Some("Star".into());
    for l in Locale::ALL {
        s.locale = l;
        for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
            for kind in [Athlete, Staff, Team] {
                s.kind = kind;
                for r in &mut s.browse.records {
                    r.kind = kind
                }
                for pane in [
                    Pane::Filters,
                    Pane::Lists,
                    Pane::Columns,
                    Pane::Card(kind, 0),
                ] {
                    if kind != Athlete && pane == Pane::Lists
                        || kind == Team && pane == Pane::Columns
                    {
                        continue;
                    }
                    s.scout.pane = pane;
                    let mut u = Ui::new(View::scaling(w, h));
                    s.scout_panel(&mut u, true);
                    assert!(u.buttons.len() <= SLOTS);
                    assert!(u.buttons.iter().all(|b| matches!(b.1, Input::Scout(_))));
                    assert_eq!(
                        u.fields.len(),
                        u.fields.iter().map(|f| f.0).collect::<BTreeSet<_>>().len()
                    );
                    let rects: Vec<_> = u
                        .rects
                        .iter()
                        .copied()
                        .chain(u.fields.iter().map(|f| f.1))
                        .collect();
                    for (i, &r) in rects.iter().enumerate() {
                        let [x, y, w, h] = r;
                        assert!(x >= 0 && y >= 0 && x + w <= 1880 && y + h <= 1040);
                        assert!(
                            rects[..i].iter().all(|&a| !overlap(a, r)),
                            "{r:?} {kind:?} {pane:?}"
                        );
                    }
                    assert!(u.labels.iter().all(|(_, s)| !s.contains("sc_title")));
                }
            }
        }
    }
}
#[test]
fn read_only_workspace_still_allows_inspecting_and_using_a_list() {
    let mut s = state();
    s.selected_list = Some("Star".into());
    s.workspace
        .as_mut()
        .unwrap()
        .lists
        .insert("Star".into(), [0].into());
    for pane in [Pane::Lists, Pane::Card(Athlete, 1)] {
        s.scout.pane = pane;
        let mut u = Ui::new(1.);
        s.scout_panel(&mut u, false);
        assert!(!u.buttons.iter().any(|b| matches!(
            b.1,
            Input::Scout(Command::Tag(..) | Command::Save | Command::Delete)
        )));
        assert_eq!(u.fields.len(), 1);
        if pane == Pane::Lists {
            assert!(u.buttons.iter().any(|b| b.1 == Input::Scout(Command::Use)))
        }
    }
}
#[test]
fn filter_and_sort_projection_agree_with_the_tools_index_on_unequal_pages() {
    let mut index = RosterIndex::new((0..97).map(row).collect());
    let checked = [0, 4, 25, 89].into();
    let mut s = state();
    s.browse.selection = checked;
    for sort in [
        BrowseSort::Name,
        BrowseSort::Rating,
        BrowseSort::Salary,
        BrowseSort::Potential,
        BrowseSort::ContractEnd,
    ] {
        for q in ["", "name:twin", "id:2,4,2,51", "id:2,z", "team:#0"] {
            let f = BrowseFilters {
                age_min: Some(20),
                position: Some("mid".into()),
                ..Default::default()
            };
            let mut collect = |size: usize| {
                let mut ids = vec![];
                for p in 0.. {
                    let a = index.page(q, &f, sort, p, size, &s.browse.selection);
                    if size == ROWS {
                        s.scout.pending_page = p;
                        assert!(s.valid_results(
                            a.page,
                            a.pages,
                            a.total,
                            &a.records,
                            a.hidden_selected
                        ))
                    }
                    ids.extend(a.records.into_iter().map(|r| r.id));
                    if p + 1 == a.pages {
                        break;
                    }
                }
                ids
            };
            assert_eq!(collect(ROWS), collect(27));
        }
    }
}
#[test]
fn role_pairs_and_potential_bounds_fit_without_ellipsis() {
    for l in Locale::ALL {
        for scale in [0.67, 0.71, 1.] {
            for &first in POSITIONS {
                for &second in POSITIONS {
                    if first == second {
                        continue;
                    }
                    let mut r = row(1);
                    r.positions = vec![first.into(), second.into()];
                    let mut u = Ui::new(scale);
                    let roles = panel::roles(&r, l);
                    u.left(0, 0, 154, 43, 18, TEXT, &roles);
                    u.left(0, 0, 146, 32, 17, TEXT, l.text("sc_min"));
                    u.left(0, 0, 146, 32, 17, TEXT, l.text("sc_max"));
                    assert!(!roles.contains("sc_role"));
                    for (_, text) in &u.labels {
                        assert!(!text.ends_with('…'), "{l:?} {scale:?} {text}")
                    }
                }
            }
        }
    }
}

#[test]
fn switching_check_sources_in_design_a_preserves_two_player_lists() {
    let mut s = state();
    s.browse.selection.insert(0);
    s.browse.query = "one".into();
    s.scout_area(Area::Players, Athlete);
    assert!(s.browse.selection.is_empty());
    s.browse.selection.insert(9);
    s.browse.query = "two".into();
    s.scout_switch(Staff);
    assert!(s.browse.selection.is_empty());
    s.scout_switch(Athlete);
    assert_eq!(s.browse.selection, [0].into());
    assert_eq!(s.browse.query, "one");
    s.scout_area(Area::Players, Athlete);
    s.unpark_directory(true);
    assert_eq!(s.area, Area::Players);
    assert_eq!(s.browse.selection, [9].into());
    assert_eq!(s.browse.query, "two");
}

#[test]
fn transfer_search_accepts_only_the_visible_kind_without_bulk_controls(){
    let mut s=state();
    for kind in [Athlete,Staff,Team] {
        s.area=Area::Transfers;s.kind=kind;
        s.browse.records.iter_mut().for_each(|r|r.kind=kind);
        s.scout.pane=Pane::Card(kind,0);
        let mut u=Ui::new(0.67);
        s.scout_panel(&mut u,true);
        let actions:Vec<_>=u.buttons.iter().map(|(_,input)|*input).collect();
        assert!(actions.contains(&Input::Scout(Command::Open(kind,0))));
        for action in actions {
            assert!(!matches!(action,Input::Scout(Command::Check(..)|Command::Bulk|Command::All|Command::Batch(..)|Command::Manage(..)|Command::Finance(..)|Command::Economy)));
            if let Input::Scout(Command::Kind(k)|Command::Open(k,_))=action{assert_eq!(k,kind)}
        }
    }
}

#[test]
fn unsigned_staff_remain_inspectable_but_cannot_be_selected_for_a_move() {
    let mut s = state();
    s.area = Area::Transfers;
    s.kind = Staff;
    for record in &mut s.browse.records {
        record.kind = Staff;
        record.team_id = None;
        record.free_agent = true;
    }
    s.scout.pane = Pane::Card(Staff, 0);
    let mut u = Ui::new(0.67);
    s.scout_panel(&mut u, true);
    assert!(u.buttons.iter().any(|(_, a)| matches!(a, Input::Scout(Command::Pane(Pane::Card(Staff,0))))));
    assert!(!u.buttons.iter().any(|(_, a)| matches!(a, Input::Scout(Command::Open(Staff,_)))));
    assert!(u.labels.iter().any(|(_, s1)| s1 == s.locale.text("ws_staff_signed")));
}

fn loading_search(kind: RecordKind) -> State {
    let mut s = state();
    s.scout_switch(kind);
    s.prepare_results(0, ROWS);
    s.pending = Some(super::super::super::Pending {
        serial: 41,
        kind: PendingKind::List,
        elapsed_us: 0,
    });
    s.scout.loading_form = s.search_form();
    s
}

#[test]
fn loading_and_ready_use_identical_native_search_and_filter_boxes() {
    for locale in Locale::ALL {
        for scale in [0.60, 2.0 / 3.0, 1366.0 / 1920.0, 1.0] {
            for kind in [Athlete, Staff, Team] {
                let mut s = loading_search(kind);
                s.locale = locale;
                s.scout.values[QUERY] = "Able 0".into();
                s.scout.values[2] = "0".into();
                let mut loading = Ui::new(scale);
                s.scout_panel(&mut loading, true);
                assert!(loading.buttons.is_empty());
                assert!(loading.rects.is_empty());
                assert_eq!(loading.fields.len(), match kind {
                    Athlete => 7, Staff => 5, Team => 2
                });
                assert!(loading.labels.iter().any(|(_, t)| t == locale.text("sc_type_now")));
                s.pending = None;
                s.status("ready");
                s.browse.loaded = true;
                let mut ready = Ui::new(scale);
                s.scout_panel(&mut ready, true);
                assert_eq!(loading.fields, ready.fields);
                assert_eq!(ready.fields[0], (QUERY, [854, 101, 614, 46], "Able 0".to_owned()));
                assert!(ready.labels.iter().any(|(_, t)| t == locale.text("sc_unapplied")));
                assert!(ready.buttons.iter().any(|(_, a)| *a == Input::Scout(Command::Go)));
            }
        }
    }
}

#[test]
fn pending_text_belongs_to_one_directory_kind_pane_and_request() {
    let mut s = loading_search(Athlete);
    assert!(s.owns_search_fields());
    s.area = Area::Transfers;
    assert!(!s.owns_search_fields());
    s.area = Area::Search;
    s.kind = Team;
    assert!(!s.owns_search_fields());
    s.kind = Athlete;
    s.scout.pane = Pane::Card(Athlete, 17);
    assert!(!s.owns_search_fields());
    s.scout.pane = Pane::Filters;
    assert!(s.owns_search_fields());
    s.pending.as_mut().unwrap().serial += 1;
    assert!(!s.owns_search_fields());
    s.pending.as_mut().unwrap().serial -= 1;
    s.prepare_results(1, ROWS);
    assert!(!s.owns_search_fields());
}

#[test]
fn loading_never_exposes_list_edits_tags_or_stale_record_targets() {
    for pane in [Pane::Columns, Pane::Lists, Pane::Card(Athlete, 0)] {
        let mut s = loading_search(Athlete);
        s.scout.pane = pane;
        s.browse.records.push(row(0));
        s.scout.values[TAG] = "Same".into();
        s.scout.values[LIST] = "Blue".into();
        let mut ui = Ui::new(1.0);
        s.scout_panel(&mut ui, true);
        assert_eq!(ui.fields.len(), 1);
        assert_eq!(ui.fields[0].0, QUERY);
        assert!(ui.buttons.is_empty());
        assert!(ui.labels.iter().all(|(_, t)| !t.contains("Twin") && t != "Blue" && t != "Same"));
    }
}

#[test]
fn profile_reads_confirmation_and_suspension_cannot_capture_search_text() {
    let mut s = loading_search(Athlete);
    for kind in [PendingKind::Roster(Some(1)), PendingKind::OfferRead(2), PendingKind::Apply] {
        s.pending.as_mut().unwrap().kind = kind;
        assert!(!s.owns_search_fields());
        let mut ui = Ui::new(1.0);
        s.scout_panel(&mut ui, true);
        assert!(ui.fields.is_empty() && ui.buttons.is_empty());
    }
    s.pending.as_mut().unwrap().kind = PendingKind::List;
    s.scout.consent = Some(Consent::Delete("x".into(), [0].into()));
    assert!(!s.owns_search_fields());
    s.scout.consent = None;
    s.nav.suspended = true;
    assert!(!s.owns_search_fields());
    s.nav.suspended = false;
    s.open = false;
    assert!(!s.owns_search_fields());
    s.open = true;
    s.unpark_directory(false);
    assert!(!s.owns_search_fields());
    assert!(s.scout.loading_form.is_none());
}

#[test]
fn late_query_is_a_draft_and_timeout_keeps_it_local() {
    let mut s = loading_search(Athlete);
    s.browse.query = "old".into();
    s.browse.selection.insert(12);
    s.scout.values[QUERY] = "  Able  ".into();
    s.scout.values[1] = "0".into();
    assert_eq!(s.search_request().0, "old");
    assert!(s.browse.filters.team.is_none());
    s.request_failed("request_timeout");
    assert!(!s.owns_search_fields());
    assert_eq!(s.scout.submitted(&s.browse).unwrap().0, "Able");
    assert_eq!(s.scout.submitted(&s.browse).unwrap().1.team, Some(0));
    assert_eq!(s.browse.query, "old");
    assert!(s.browse.selection.contains(&12));
    assert!(s.staged.is_empty());
    assert!(!s.browse.loaded);
}

#[test]
fn a_transfer_lookup_never_inherits_text_from_the_previous_search() {
    let mut s = loading_search(Athlete);
    s.scout.values[QUERY] = "Able".into();
    s.scout.values[1] = "0".into();
    s.scout_area(Area::Transfers, Staff);
    assert!(!s.owns_search_fields());
    assert_eq!(s.scout.values[QUERY], "");
    assert_eq!(s.scout.values[1], "");
    s.scout.values[QUERY] = "1962".into();
    s.scout_area(Area::Transfers, Team);
    assert!(!s.owns_search_fields());
    assert_eq!(s.scout.values[QUERY], "");
}

#[test]
fn loading_keeps_the_original_query_until_explicit_search() {
    let mut s = loading_search(Athlete);
    s.browse.query = "Able".into();
    s.scout.sync(&s.browse);
    for new in ["L", "플레이어0", "選手", "Đội", "id:0"] {
        s.scout.values[QUERY] = new.to_owned();
        let mut ui = Ui::new(1.0);
        s.scout_panel(&mut ui, false);
        assert_eq!(ui.fields[0].2, new);
        assert_eq!(s.search_request().0, "Able");
        assert_eq!(s.scout.submitted(&s.browse).unwrap().0, new);
    }
    s.scout.values[QUERY] = "語".repeat(101);
    assert!(s.scout.submitted(&s.browse).is_err());
    assert_eq!(s.search_request().0, "Able");
}

fn watched() -> State {
    let mut s = state();
    s.scout.shown = (0..LIST).collect();
    s.scout.notice.bind(Some(Prompt::Applied));
    s
}

fn sample(s: &mut State, index: usize, text: &str) -> Option<bool> {
    let change = s.update_notice(SAMPLE_US, || false, |i| (i == index).then(|| text.to_owned()));
    if change.is_some() {
        s.scout.notice.bind(change);
    }
    change.map(|v| v == Prompt::Draft)
}

#[test]
fn live_hint_follows_type_replace_delete_and_revert_without_submitting() {
    let mut s = watched();
    s.browse.selection.insert(0);
    let rows: Vec<_> = s.browse.records.iter().map(|r| r.id).collect();
    assert_eq!(sample(&mut s, QUERY, "L"), Some(true));
    assert_eq!(sample(&mut s, QUERY, "Able"), None);
    assert_eq!(sample(&mut s, QUERY, "  "), Some(false));
    assert_eq!(sample(&mut s, QUERY, "선수0"), Some(true));
    assert_eq!(sample(&mut s, QUERY, ""), Some(false));
    assert_eq!(s.browse.query, "");
    assert!(s.browse.selection.contains(&0));
    assert_eq!(rows, s.browse.records.iter().map(|r| r.id).collect::<Vec<_>>());
    assert!(s.staged.is_empty() && s.pending.is_none());
}

#[test]
fn live_hint_compares_numeric_values_and_preserves_zero_and_invalid_ranges() {
    let mut s = watched();
    s.browse.filters.team = Some(0);
    s.scout.sync(&s.browse);
    assert_eq!(sample(&mut s, 1, "00"), None);
    assert_eq!(sample(&mut s, 1, ""), Some(true));
    assert_eq!(sample(&mut s, 1, "0"), Some(false));
    assert_eq!(sample(&mut s, 3, "23"), Some(true));
    assert_eq!(sample(&mut s, 4, "20"), None);
    assert!(s.scout.submitted(&s.browse).is_err());
    assert_eq!(sample(&mut s, 3, ""), None);
    assert_eq!(sample(&mut s, 4, ""), Some(false));
    assert_eq!(s.browse.filters.team, Some(0));
    assert!(s.browse.filters.age_min.is_none());
}

#[test]
fn live_hint_has_a_bounded_cadence_and_skips_non_search_fields() {
    let mut s = watched();
    s.scout.shown = vec![QUERY, LIST, TAG];
    assert_eq!(s.update_notice(SAMPLE_US-1, || false, |_| panic!("too early")), None);
    let mut reads = vec![];
    assert_eq!(s.update_notice(1, || false, |i| {reads.push(i); None}), None);
    assert_eq!(reads, vec![QUERY]);
    assert_eq!(s.update_notice(u64::MAX, || false, |_| Some("0".into())), Some(Prompt::Draft));
    assert_eq!(s.update_notice(0, || false, |_| panic!("no catch-up loop")), None);
    s.scout.notice.bind(None);
    assert_eq!(s.update_notice(u64::MAX, || false, |_| panic!("detached")), None);
}

#[test]
fn live_hint_never_samples_a_request_modal_or_inactive_directory() {
    let mut s = watched();
    let verify = |s: &mut State| assert_eq!(s.update_notice(SAMPLE_US, || false, |_| panic!("not visible")), None);
    s.pending = Some(super::super::super::Pending { serial: 99, kind: PendingKind::List, elapsed_us: 0 });
    verify(&mut s);
    s.pending = None;
    s.scout.consent = Some(Consent::Delete("Blue".into(), [0].into()));
    verify(&mut s);
    s.scout.consent = None;
    s.nav.suspended = true;
    verify(&mut s);
    s.nav.suspended = false;
    s.browse.loaded = false;
    verify(&mut s);
    s.browse.loaded = true;
    s.open = false;
    verify(&mut s);
    s.open = true;
    s.unpark_directory(false);
    verify(&mut s);
}

#[test]
fn search_note_is_passive_and_preserves_all_row_hit_targets() {
    for locale in Locale::ALL {
        let mut s = watched();
        s.locale = locale;
        for scale in [0.60, 2.0 / 3.0, 1366.0 / 1920.0, 1.0] {
            let mut clean = Ui::new(scale);
            s.scout.values[QUERY].clear();
            s.scout_panel(&mut clean, true);
            let mut draft = Ui::new(scale);
            s.scout.values[QUERY] = "Able".into();
            s.scout_panel(&mut draft, true);
            assert_eq!(clean.buttons, draft.buttons);
            assert_eq!(clean.rects, draft.rects);
            assert_eq!(clean.src.matches("#search_draft:empty").count(), 1);
            for (ui, visible) in [(&clean, false), (&draft, true)] {
                assert!(ui.src.contains(&format!("ignore_event:true;visible:{visible};")));
                assert!(ui.labels.iter().any(|(id, value)| id.starts_with("search_draft.")
                    && value == locale.text("sc_unapplied")));
            }
        }
    }
}

#[test]
fn focus_transitions_only_change_the_hint_and_preserve_the_applied_query() {
    let mut s = watched();
    s.browse.selection.insert(7);
    s.browse.query = "Able".into();
    s.scout.sync(&s.browse);
    let row_ids = |s: &State| s.browse.records.iter().map(|row| row.id).collect::<Vec<_>>();
    let original = row_ids(&s);
    for (unfocused, input, expected) in [
        (false, "0", Some(Prompt::Draft)),
        (true, "0", Some(Prompt::Refocus)),
        (true, "0", None),
        (false, "0", Some(Prompt::Draft)),
        (true, "0", Some(Prompt::Refocus)),
        (true, "Able", Some(Prompt::Applied)),
    ] {
        let change = s.update_notice(SAMPLE_US, || unfocused, |i| {
            Some(if i == QUERY { input.into() } else { String::new() })
        });
        assert_eq!(change, expected);
        if change.is_some() { s.scout.notice.bind(change); }
        assert_eq!(s.search_request().0, "Able");
        assert_eq!(s.scout.values[QUERY], input);
        assert_eq!(row_ids(&s), original);
        assert_eq!(s.browse.selection, [7].into());
        assert!(s.pending.is_none() && s.staged.is_empty());
    }
}

#[test]
fn no_platform_query_for_applied_inputs_or_inactive_scouting() {
    let mut s = watched();
    let skip = || panic!("must not poll foreground ownership");
    assert_eq!(s.update_notice(SAMPLE_US, skip, |_| Some(String::new())), None);
    assert_eq!(s.update_notice(SAMPLE_US - 1, skip, |_| panic!()), None);
    s.nav.suspended = true;
    assert_eq!(s.update_notice(SAMPLE_US, skip, |_| panic!()), None);
    s.nav.suspended = false;
    s.scout.notice.bind(None);
    assert_eq!(s.update_notice(SAMPLE_US, skip, |_| panic!()), None);
    let mut s = loading_search(Staff);
    s.scout.notice.bind(Some(Prompt::Draft));
    assert_eq!(s.update_notice(SAMPLE_US, skip, |_| panic!()), None);
}

#[test]
fn submitted_search_reads_each_mounted_field_once_and_keeps_hidden_values() {
    let mut s = watched();
    s.scout.values[2] = "0".into();
    s.scout.shown = vec![QUERY, 3, 4];
    let mut reads = vec![];
    assert!(s.scout.capture_submission(|i| {
        reads.push(i);
        Some(match i { QUERY => "Đội0", 3 => "20", 4 => "24", _ => panic!() }.into())
    }));
    assert_eq!(reads, vec![QUERY, 3, 4]);
    let (query, filters) = s.scout.submitted(&s.browse).unwrap();
    assert_eq!(query, "Đội0");
    assert_eq!(filters.region, Some(0));
    assert_eq!((filters.age_min, filters.age_max), (Some(20), Some(24)));
    assert_eq!(s.browse.query, "");
    assert_eq!(s.browse.filters, BrowseFilters::default());
}

#[test]
fn incomplete_submission_is_atomic_even_when_the_last_field_cannot_be_read() {
    let mut s = watched();
    s.scout.values[1] = "12".into();
    s.scout.values[QUERY] = "old".into();
    let old = s.scout.values.clone();
    for missing in 0..LIST {
        assert!(!s.scout.capture_submission(|i| (i != missing).then_some("0".into())));
        assert_eq!(s.scout.values, old);
    }
    s.scout.shown = vec![1, 3];
    assert!(!s.scout.capture_submission(|_| panic!("query not mounted")));
    assert_eq!(s.scout.values, old);
}

#[test]
fn explicit_empty_input_and_zero_are_distinct_from_a_failed_read() {
    let mut s = watched();
    s.scout.values[QUERY] = "old".into();
    s.scout.values[2] = "12".into();
    assert!(s.scout.capture_submission(|i| Some(if i == 1 { "0" } else { "" }.into())));
    let (query, f) = s.scout.submitted(&s.browse).unwrap();
    assert!(query.is_empty());
    assert_eq!(f.team, Some(0));
    assert!(f.region.is_none());
}

#[test]
fn focus_hint_is_localized_without_clipping_or_new_click_slots() {
    for locale in Locale::ALL {
        for scale in [0.60, 2.0/3.0, 1366.0/1920.0, 1.0] {
            let mut s = watched();
            s.locale = locale;
            s.scout.values[QUERY] = "0".into();
            let mut ui = Ui::new(scale);
            s.scout_panel(&mut ui, true);
            assert!(ui.src.contains("#refocus:empty {width:100%;height:100%;ignore_event:true;visible:false;"));
            let labels: Vec<_> = ui.labels.iter().filter(|(id, _)| id.starts_with("search_draft.refocus.")).collect();
            assert_eq!(labels.len(), 1);
            assert_eq!(labels[0].1, locale.text("sc_refocus"));
            assert_eq!(ui.buttons.iter().filter(|(_, v)| *v == Input::Scout(Command::Go)).count(), 2);
            let s = loading_search(Athlete);
            let mut u = Ui::new(scale);
            s.scout_panel(&mut u, true);
            assert!(!u.src.contains("#refocus:"));
            assert!(u.buttons.is_empty());
        }
    }
}

#[test]
fn activation_changes_only_the_nested_passive_visual() {
    let mut ops = Vec::new();
    let mut last = Some(Prompt::Applied);
    for next in [Prompt::Refocus, Prompt::Draft, Prompt::Applied] {
        last = next.display(last, |node, visible| { ops.push((node.to_string(), visible)); true });
        assert_eq!(last, Some(next));
    }
    assert_eq!(ops, vec![(REFOCUS_NODE.into(),true), (DRAFT_NODE.into(),true),
                         (REFOCUS_NODE.into(),false), (DRAFT_NODE.into(),false)]);
}

#[test]
fn detached_or_missing_hints_fall_back_without_touching_a_text_control() {
    assert_eq!(Prompt::Refocus.display(None, |_,_| panic!()), None);
    assert_eq!(Prompt::Refocus.display(Some(Prompt::Applied), |node,_| node == DRAFT_NODE), Some(Prompt::Draft));
    assert_eq!(Prompt::Draft.display(Some(Prompt::Applied), |_,_| false), None);
}

mod selection_review {
    use super::*;
    use Command as C;

    fn checked() -> State {
        let mut s = state();
        s.browse.selection = [0, 3, 14, 16, 90, 99].into();
        s.browse.hidden_selected = 2;
        s
    }
    fn press(s: &mut State, c: Command) -> bool {
        let Some(Consent::Checks(review)) = s.scout.consent.take() else {
            panic!("no review")
        };
        s.review_checks(review, c)
    }
    fn actions(s: &State) -> Vec<Command> {
        let mut u = Ui::new(1.);
        s.scout_panel(&mut u, true);
        u.buttons
            .iter()
            .map(|(_, i)| match i {
                Input::Scout(c) => *c,
                _ => panic!("unexpected action"),
            })
            .collect()
    }
    #[test]
    fn cancel_clear_preserves_every_id_draft_and_saved_list() {
        let mut s = checked();
        let original = s.browse.selection.clone();
        s.scout.values[QUERY] = "Able0".into();
        s.workspace
            .as_mut()
            .unwrap()
            .lists
            .insert("Watch".into(), original.clone());
        s.start_check_review(true);
        assert!(actions(&s).contains(&C::UpdateChecks));
        assert!(!s.has_search_notice());
        assert!(!press(&mut s, C::Cancel));
        assert!(s.scout.consent.is_none());
        assert_eq!(s.browse.selection, original);
        assert_eq!(s.browse.counts(), (2, 2, 2));
        assert_eq!(s.scout.values[QUERY], "Able0");
        s.start_check_review(true);
        assert!(!press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.counts(), (0, 0, 0));
        assert!(s.browse.selection.is_empty());
        assert_eq!(s.workspace.unwrap().lists["Watch"], original);
    }
    #[test]
    fn page_only_keeps_original_checks_without_adding_visible_rows() {
        let mut s = checked();
        s.start_check_review(false);
        assert!(!actions(&s).contains(&C::UpdateChecks));
        press(&mut s, C::ToggleKeep(Athlete, 0));
        press(&mut s, C::KeepPage);
        assert_eq!(s.browse.selection.len(), 6);
        assert!(!press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.selection, [0, 3].into());
        assert_eq!(s.browse.counts(), (2, 0, 0));
        assert!(s.browse.loaded);
    }
    #[test]
    fn mixed_hidden_and_other_pages_require_recount_on_original_query() {
        let mut s = checked();
        s.browse.query = "Able".into();
        s.scout.values[QUERY] = "Different".into();
        s.start_check_review(false);
        press(&mut s, C::ToggleKeep(Athlete, 14));
        assert!(press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.selection, [0, 3, 16, 90, 99].into());
        assert!(!s.browse.loaded);
        assert_eq!(s.search_request().0, "Able");
        assert_eq!(s.scout.values[QUERY], "Different");
        assert!(!actions(&s).contains(&C::ReviewChecks));
        assert!(!actions(&s).contains(&C::Bulk));
    }
    #[test]
    fn exact_counts_when_only_one_type_of_unseen_record_exists() {
        for hidden in [0, 4] {
            let mut s = checked();
            s.browse.hidden_selected = hidden;
            s.start_check_review(false);
            press(&mut s, C::ToggleKeep(Athlete, 99));
            assert!(!press(&mut s, C::UpdateChecks));
            assert!(s.browse.loaded);
            assert_eq!(
                s.browse.counts(),
                if hidden == 0 { (2, 3, 0) } else { (2, 0, 3) }
            );
        }
        let mut s = checked();
        s.start_check_review(false);
        press(&mut s, C::ToggleKeep(Athlete, 0));
        assert!(!press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.counts(), (1, 2, 2));
    }
    #[test]
    fn reject_stale_scope_row_query_filter_page_and_generation() {
        for mutate in [
            (|s: &mut State| s.area = Area::Players) as fn(&mut State),
            |s| s.kind = Staff,
            |s| s.workspace_generation = Some(71),
            |s| s.browse.records[0].name = "Changed".into(),
            |s| s.browse.records[0].id = 77,
            |s| s.browse.filters.age_min = Some(18),
            |s| s.browse.filters.ids = Some([1].into()),
            |s| s.browse.sort = BrowseSort::Potential,
            |s| s.browse.page = 1,
            |s| s.browse.query = "0".into(),
            |s| s.browse.hidden_selected = 1,
            |s| s.browse.loaded = false,
            |s| {
                s.browse.selection.insert(34);
            },
            |s| s.nav.suspended = true,
            |s| s.open = false,
        ] {
            let mut s = checked();
            s.start_check_review(true);
            mutate(&mut s);
            let now = s.browse.selection.clone();
            assert!(!press(&mut s, C::UpdateChecks));
            assert_eq!(s.status_key, "stale_preview");
            assert_eq!(s.browse.selection, now);
            assert!(s.scout.consent.is_none());
        }
    }
    #[test]
    fn review_paging_refuses_wrong_kind_offscreen_and_unchecked_ids() {
        let mut s = checked();
        s.browse.selection = (0..25).collect();
        s.browse.hidden_selected = 1;
        s.start_check_review(false);
        for c in [
            C::ToggleKeep(Staff, 0),
            C::ToggleKeep(Athlete, 24),
            C::ToggleKeep(Athlete, 72),
            C::ReviewPage(false),
        ] {
            press(&mut s, c);
        }
        assert!(!actions(&s).contains(&C::UpdateChecks));
        press(&mut s, C::ReviewPage(true));
        press(&mut s, C::ReviewPage(true));
        press(&mut s, C::ReviewPage(true));
        assert!(!actions(&s).contains(&C::ReviewPage(true)));
        assert!(actions(&s).contains(&C::ToggleKeep(Athlete, 24)));
        press(&mut s, C::ToggleKeep(Athlete, 24));
        press(&mut s, C::ReviewPage(false));
        assert!(press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.selection, (0..24).collect());
    }
    #[test]
    fn no_selection_controls_in_picker_and_no_overlapping_list_consent() {
        let mut s = checked();
        s.area = Area::Transfers;
        s.start_check_review(true);
        assert!(s.scout.consent.is_none());
        assert!(!actions(&s).contains(&C::ReviewChecks));
        s.area = Area::Search;
        let c = Consent::Delete("Held".into(), [10].into());
        s.scout.consent = Some(c.clone());
        s.start_check_review(true);
        assert_eq!(s.scout.consent, Some(c));
        s.scout.consent = None;
        s.browse.selection.clear();
        s.browse.hidden_selected = 0;
        s.start_check_review(false);
        assert!(s.scout.consent.is_none());
        assert!(!actions(&s).contains(&C::ReviewChecks));
    }
    #[test]
    fn no_results_still_allows_review_and_restore() {
        let mut s = checked();
        s.browse.records.clear();
        s.browse.total = 0;
        s.browse.pages = 1;
        s.browse.hidden_selected = 6;
        s.start_check_review(true);
        assert!(!actions(&s).contains(&C::KeepPage));
        press(&mut s, C::ResetChecks);
        assert!(!actions(&s).contains(&C::UpdateChecks));
        press(&mut s, C::DropChecks);
        press(&mut s, C::ToggleKeep(Athlete, 0));
        assert!(!press(&mut s, C::UpdateChecks));
        assert_eq!(s.browse.selection, [0].into());
        assert_eq!(s.browse.counts(), (0, 0, 1));
    }
    #[test]
    fn many_checked_ids_each_appear_once_with_no_64_player_limit() {
        let mut s = checked();
        s.browse.selection = (0..2070).collect();
        s.browse.hidden_selected = 2046;
        s.start_check_review(false);
        let mut seen = BTreeSet::new();
        loop {
            let page = actions(&s);
            for action in &page {
                if let C::ToggleKeep(Athlete, id) = action {
                    assert!(seen.insert(*id));
                }
            }
            if !page.contains(&C::ReviewPage(true)) {
                break;
            }
            press(&mut s, C::ReviewPage(true));
        }
        assert_eq!(seen, s.browse.selection);
        assert_eq!(s.browse.page, 0);
    }
    #[test]
    fn localized_modal_fits_and_keeps_only_review_actions() {
        for (kind, area) in [
            (Athlete, Area::Search),
            (Athlete, Area::Players),
            (Staff, Area::Staff),
            (Team, Area::Teams),
        ] {
            for locale in Locale::ALL {
                let mut s = checked();
                s.area = area;
                s.kind = kind;
                s.scout.kind = Some(kind);
                s.locale = locale;
                for r in &mut s.browse.records {
                    r.kind = kind;
                }
                s.browse.selection = (0..22).collect();
                s.browse.selection.remove(&4);
                s.start_check_review(false);
                for c in [C::DropChecks, C::KeepPage, C::ReviewPage(true)] {
                    press(&mut s, c);
                    for scale in [0.60, 2.0 / 3.0, 1366.0 / 1920.0, 1.0] {
                        let mut u = Ui::new(scale);
                        s.scout_panel(&mut u, false);
                        assert!(u.buttons.len() <= SLOTS && u.fields.is_empty());
                        assert!(u.buttons.iter().all(|(_, a)| matches!(
                            a,
                            Input::Scout(
                                C::Cancel
                                    | C::KeepPage
                                    | C::ResetChecks
                                    | C::DropChecks
                                    | C::ToggleKeep(..)
                                    | C::ReviewPage(..)
                                    | C::UpdateChecks
                            )
                        )));
                        for (i, &[x, y, w, h]) in u.rects.iter().enumerate() {
                            assert!(x >= 0 && y >= 0 && x + w <= 1880 && y + h <= 1040);
                            assert!(u.rects[..i].iter().all(|&[a, b, c, d]| x >= a + c
                                || a >= x + w
                                || y >= b + d
                                || b >= y + h));
                        }
                        for (_, v) in u.labels {
                            assert!(
                                !v.ends_with('…') && !v.contains("ck_"),
                                "{locale:?} {scale} {v}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn resume_starts_at_search_and_a_picker_cannot_seed_it() {
    let mut s = State::default();
    assert!(!s.can_resume_scout());
    assert_eq!(s.scout_destination(), (Area::Search, Athlete));
    s.home_and_visit(Area::Transfers, Staff);
    s.unpark_directory(false);
    assert!(!s.can_resume_scout());
    assert_eq!(s.scout_destination(), (Area::Search, Athlete));
    s.exchange_browser(Area::Search, Team);
    s.park_directory();
    assert_eq!((s.area, s.kind), (Area::Search, Team));
}

#[test]
fn all_six_scouting_directories_resume_across_both_exits() {
    for (own, kind) in [(Area::Players, Athlete), (Area::Staff, Staff), (Area::Teams, Team)] {
        for area in [Area::Search, own] {
            for tools in [false, true] {
                let mut s = state();
                s.scout_area(area, kind);
                s.browse.selection = [0, 99].into();
                s.browse.query = "id:0".into();
                s.browse.filters.team = Some(0);
                s.browse.anchor = Some(36);
                s.browse.page = 3;
                s.unpark_directory(tools);
                assert_eq!(s.scout_destination(), (area, kind));
                assert_eq!(s.checked_count(area, kind), 2);
                s.park_directory();
                assert_eq!((s.area, s.kind), (area, kind));
                assert_eq!(s.browse.selection, [0, 99].into());
                assert_eq!(s.scout.values[QUERY], "id:0");
                assert_eq!(s.scout.values[1], "0");
                assert_eq!(s.browse.page, 3);
            }
        }
    }
}

#[test]
fn returning_to_scouting_requires_a_new_list_and_uses_only_applied_input() {
    let mut s = state();
    s.browse.query = "Able".into();
    s.scout.values[QUERY] = "Able0".into();
    s.browse.hidden_selected = 1;
    s.browse.selection = [1, 19].into();
    s.scout.pane = Pane::Card(Athlete, 1);
    s.unpark_directory(false);
    s.park_directory();
    assert!(s.browse.records.is_empty() && !s.browse.loaded);
    assert_eq!(s.browse.hidden_selected, 0);
    assert_eq!(s.scout.values[QUERY], "Able");
    assert!(matches!(s.scout.pane, Pane::Filters));
    assert_eq!(s.browse.selection, [1, 19].into());
}

#[test]
fn transfer_pickers_cannot_steal_the_last_scouting_list() {
    let mut s = state();
    s.scout_area(Area::Staff, Staff);
    s.browse.selection = [356].into();
    s.unpark_directory(true);
    for k in [Staff, Athlete, Team] {
        s.home_and_visit(Area::Transfers, k);
        assert_eq!(s.scout.kind, Some(k));
        assert_eq!(s.scout_destination(), (Area::Staff, Staff));
        s.unpark_directory(false);
    }
    s.park_directory();
    assert_eq!(s.scout.kind, Some(Staff));
    assert_eq!(s.area, Area::Staff);
    assert_eq!(s.browse.selection, [356].into());
}

#[test]
fn shared_and_separate_counts_with_overlapping_ids_never_merge() {
    let mut s = state();
    for (k, n) in [(Athlete, 1), (Staff, 2), (Team, 3)] {
        s.scout_switch(k);
        s.browse.selection = (0..n).collect();
    }
    s.scout_area(Area::Staff, Staff);
    s.browse.selection = [0, 1, 2, 3].into();
    let n = s.browser_cache.len();
    for _ in 0..2 {
        assert_eq!(s.checked_count(Area::Search, Athlete), 1);
        assert_eq!(s.checked_count(Area::Search, Staff), 2);
        assert_eq!(s.checked_count(Area::Search, Team), 3);
        assert_eq!(s.checked_count(Area::Staff, Staff), 4);
        assert_eq!(s.checked_count(Area::Teams, Team), 0);
    }
    assert_eq!(s.browser_cache.len(), n);
    assert_eq!(s.scout_destination(), (Area::Staff, Staff));
    s.scout_switch(Staff);
    assert_eq!(s.browse.selection, [0, 1].into());
    assert_eq!(s.scout_destination(), (Area::Search, Staff));
}

#[test]
fn p43_shortcut_warning_survives_loading_and_draft_visibility() {
    for locale in Locale::ALL {
        for scale in [0.53, 0.67, 0.72, 1.0] {
            for kind in [Athlete, Staff, Team] {
                let mut s = loading_search(kind);
                s.locale = locale;
                for step in 0..3 {
                    if step == 1 {
                        s.pending = None;
                        s.status("ready");
                        s.browse.loaded = true;
                    } else if step == 2 {
                        s.scout.values[QUERY] = "s".into();
                    }
                    let mut ui = Ui::new(scale);
                    s.scout_panel(&mut ui, true);
                    let labels: Vec<_> = ui.labels.iter()
                        .filter(|(_, text)| text == locale.text("input_save_hint")).collect();
                    assert_eq!(labels.len(), 1);
                    assert!(!labels[0].0.starts_with("search_draft"));
                    assert!(ui.fields.iter().any(|f| f.0 == QUERY));
                }
            }
        }
    }
}
