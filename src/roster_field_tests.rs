use super::*;
use serde_json::json;

fn view(group: Section) -> View {
    let doc = json!({"trait_values":{"0":-43,"1":0,"4":11},
        "hidden":{"potential":90,"stamina_recovery_min":9,"stamina_recovery_max":14,"stamina_cost_per_set_min":9,"stamina_cost_per_set_max":12,"condition_period":15},
        "stat":{"top":97,"jungle":35,"mid":0,"support":0,"bottom":0},
        "management":{"fan_count":3533,"stamina":80,"condition":70,"stress":10,"loyalty":43,"morale":50}});
    let s = Snapshot {
        id: 42,
        team_id: Some(7),
        fields: crate::records::roster_fields(&doc),
        members: vec![Member {
            id: 42,
            name: "Sample".into(),
            skills: [Some(80); 12],
            roles: [Some(97), Some(35), Some(0), Some(0), Some(0)],
        }],
        champs: (0..80)
            .map(|i| Mastery {
                key: format!("champ_{i}"),
                value: 791,
                sets: Some(0), floor: Some(390),
            })
            .collect(),
        ..Default::default()
    };
    let mut v = View::default();
    v.load(Box::new(s), None);
    if group == Section::Stats {
        v.handle(Input::Edit);
    } else {
        v.handle(Input::Group(group));
    }
    v
}
fn edits(v: &View) -> Vec<Edit> {
    let Some(Request::RosterDraft { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    edits
}
fn input(v: &mut View, raw: &str) {
    v.draft.as_mut().unwrap().typed(raw.into());
}
fn sheet(v: &View) -> &Sheet {
    v.draft.as_ref().unwrap().sheet.as_ref().unwrap()
}

#[test]
fn mirrored_input_and_zero_change_only_one_key() {
    let mut v = view(Section::Traits);
    v.handle(Input::Step(1, true));
    assert_eq!(edits(&v).len(), 1);
    assert_eq!(edits(&v)[0].after, -44);
    v.handle(Input::Sign);
    assert_eq!(edits(&v)[0].after, 44);
    input(&mut v, "-100");
    assert_eq!(edits(&v)[0].after, 100);
    input(&mut v, "0");
    assert_eq!(edits(&v)[0].after, 0);
    for bad in ["-101", "+1", "", "1.0", "—1"] {
        input(&mut v, bad);
        assert!(v.guarded_preview().is_none());
    }
    v.handle(Input::Restore);
    assert_eq!(sheet(&v).rows[0].value, -43);
    assert!(v.guarded_preview().is_none());
}

#[test]
fn wide_input_paired_ranges_and_projected_potential() {
    let mut v = view(Section::Hidden);
    input(&mut v, "0");
    assert!(v.guarded_preview().is_none());
    input(&mut v, "91");
    v.handle(Input::Select(1));
    input(&mut v, "15");
    assert_eq!(sheet(&v).issue(), Some("invalid_stamina_range"));
    v.handle(Input::Select(2));
    input(&mut v, "16");
    assert_eq!(edits(&v)[0].key, "hidden.stamina_recovery_max");
    let i = sheet(&v)
        .rows
        .iter()
        .position(|r| r.key == "management.fan_count")
        .unwrap();
    v.handle(Input::Select(i));
    input(&mut v, "2147483648");
    assert!(v.guarded_preview().is_none());
    input(&mut v, "2147483647");
    assert_eq!(edits(&v).last().unwrap().after, 2147483647);
    let p = v
        .draft
        .as_ref()
        .unwrap()
        .project(v.data.as_ref().unwrap(), 0);
    assert_eq!(p.potential, Some(91));
    assert_eq!(v.data.as_ref().unwrap().potential, None);
}

#[test]
fn swaps_reorder_and_project_without_changing_team_or_identity() {
    let mut v = view(Section::Positions);
    v.handle(Input::Step(2, true));
    v.handle(Input::Step(4, true));
    assert!(v.guarded_preview().is_none());
    v.handle(Input::Select(1));
    input(&mut v, "0");
    for a in [
        Input::Player(999),
        Input::Refresh,
        Input::Page(true),
        Input::Group(Section::Mastery),
    ] {
        assert!(v.handle(a).is_none());
    }
    let e = edits(&v);
    assert_eq!(e[0].key, "position.jungle");
    let p = v
        .draft
        .as_ref()
        .unwrap()
        .project(v.data.as_ref().unwrap(), 0);
    assert_eq!(
        p.members[0].roles,
        [Some(97), Some(0), Some(1), Some(0), Some(1)]
    );
    assert!(v.verify_page(4, 0, e.len(), &e).unwrap().is_none());
    assert_eq!(v.apply_target(), Some((42, 4)));
    v.handle(Input::CancelReview);
    assert_eq!(edits(&v), e);
    v.handle(Input::Discard);
    assert!(!v.editing());
    assert_eq!(v.data.unwrap().members[0].roles[1], Some(35));
}

#[test]
fn mastery_keypad_and_native_text_agree_on_floor_and_exact_tenths() {
    let mut v = view(Section::Mastery);
    input(&mut v, "389");
    assert!(v.guarded_preview().is_none());
    input(&mut v, "390");
    v.handle(Input::Step(0, false));
    assert_eq!(edits(&v)[0].after, 390);
    input(&mut v, "1001");
    assert!(v.guarded_preview().is_none());
    v.handle(Input::Restore);
    for digit in [7, 9, 9] {
        v.handle(Input::Digit(digit));
    }
    assert_eq!(edits(&v)[0].after, 799);
    assert_eq!(score(799), "79.9");
    v.handle(Input::StepMax);
    assert_eq!(edits(&v)[0].after, 1000);
}

#[test]
fn twenty_one_changes_require_both_wire_pages_and_three_review_screens() {
    let mut v = view(Section::Mastery);
    for i in 0..21 {
        v.handle(Input::Step(i, true));
    }
    let e = edits(&v);
    for bad in [0, 1, 2, 3] {
        let mut page = e[..16].to_vec();
        match bad {
            0 => page[0].id = 1,
            1 => page[0].key = "mastery.other".into(),
            2 => page.swap(0, 1),
            _ => page[0].before = json!(900),
        }
        assert!(v.verify_page(1, 0, 21, &page).is_err());
    }
    assert!(v.verify_page(1, 0, 21, &e[..15]).is_err());
    assert!(v.verify_page(0, 0, 21, &e[..16]).is_err());
    assert!(matches!(
        v.verify_page(1, 0, 21, &e[..16]),
        Ok(Some(Request::RosterPage { page: 1, token: 1 }))
    ));
    assert!(v.apply_target().is_none());
    assert!(v.verify_page(1, 1, 20, &e[16..]).is_err());
    assert!(v.verify_page(1, 1, 21, &e[16..]).unwrap().is_none());
    assert!(v.apply_target().is_none());
    v.handle(Input::SheetPage(true));
    assert!(v.apply_target().is_none());
    v.handle(Input::SheetPage(true));
    assert_eq!(v.apply_target(), Some((42, 1)));
    v.handle(Input::Discard);
    assert!(v.editing());
    v.handle(Input::CancelReview);
    assert_eq!(edits(&v), e);
}

#[test]
fn original_attributes_use_the_same_identity_bound_wire_review() {
    let mut v = view(Section::Stats);
    v.handle(Input::Step(3, true));
    let e = edits(&v);
    assert!(v.verify_page(99, 0, 1, &e).unwrap().is_none());
    assert_eq!(v.apply_target(), Some((42, 99)));
}

#[test]
fn layouts_respect_control_pool_and_action_locks_in_all_four_languages() {
    for section in [
        Section::Traits,
        Section::Hidden,
        Section::Positions,
        Section::Mastery,
    ] {
        let mut v = view(section);
        v.handle(Input::Step(0, true));
        for locked in [false, true] {
            if locked {
                let e = edits(&v);
                v.verify_page(9, 0, e.len(), &e).unwrap();
            }
            for l in Locale::ALL {
                for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
                    let mut u = Ui::new(View::scaling(w, h));
                    let d = v.draft.as_ref().unwrap();
                    let p = d.project(v.data.as_ref().unwrap(), 0);
                    v.frame(&mut u, l, &p, 0);
                    v.draw_sheet(&mut u, l, &p, &p.members[0], d);
                    assert!(u.buttons.len() <= SLOTS);
                    assert_eq!(u.buttons.iter().any(|(_, k)| *k == Input::Apply), locked);
                    assert!(u.buttons.iter().all(|(_, k)| !matches!(
                        k,
                        Input::Player(_) | Input::Undo | Input::Refresh
                    )));
                    assert!(u
                        .labels
                        .iter()
                        .all(|(_, v)| !v.starts_with("rv_") && !v.starts_with("field.")));
                    assert_eq!(v.entry_text().is_none(), locked);
                }
            }
        }
    }
}

#[test]
fn positions_original_overlay_tracks_the_snapshot_and_never_changes_edits() {
    let mut v = view(Section::Positions);
    v.handle(Input::Step(0, false));
    let before = edits(&v);
    assert_eq!(before.len(), 1);
    v.handle(Input::Original);
    assert!(v.show_original);
    let d = v.data.as_ref().unwrap();
    let projected = v.draft.as_ref().unwrap().project(d, 0);
    assert_ne!(projected.members[0].roles, d.members[0].roles);
    let mut ui = Ui::new(1.);
    v.chart(&mut ui, Locale::English, &projected, &projected.members[0]);
    assert!(ui.labels.iter().any(|p| p.1 == "Original"));
    assert_eq!(edits(&v)[0].after, before[0].after);
    v.handle(Input::Discard);
    v.handle(Input::Group(Section::Positions));
    assert!(!v.show_original);
}
