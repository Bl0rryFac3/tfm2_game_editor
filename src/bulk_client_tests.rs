use super::super::super::EditorWorkspace;
use super::*;
fn sample(n: usize) -> Page {
    Page::new(
        (0..n)
            .map(|id| Player {
                id,
                name: "Duplicate".into(),
                team: Some((id, "Teams".into())),
                age: Some(19),
                stats: [id as u8; FIELDS],
            })
            .collect(),
        2,
        Library::new(),
        true,
    )
}
#[test]
fn strict_native_input_supports_zero_and_signed_changes() {
    for bad in ["-0", "+1", "101", "0.0", "1e2", "0000", "9x", "１２", " "] {
        assert!(parse(bad, false).is_err())
    }
    for bad in ["0", "+", "-", "-101", "-0", "1.0", "1 2"] {
        assert!(parse(bad, true).is_err())
    }
    assert_eq!(parse("0", false), Ok(Some(Rule::Set(0))));
    assert_eq!(parse("+100", true), Ok(Some(Rule::Adjust(100))));
    assert_eq!(parse("-25", true), Ok(Some(Rule::Adjust(-25))));
    assert_eq!(Rule::Adjust(-25).apply(20), (0, true));
    assert_eq!(Rule::Adjust(5).apply(95), (100, false));
}
#[test]
fn proposals_survive_paging_and_review_cancel_until_discard() {
    let mut p = sample(10);
    p.type_text("90".into());
    p.local(Input::Page(true));
    p.local(Input::Select(3));
    p.local(Input::SetMode(true));
    p.type_text("-2".into());
    let plan = p.plan().unwrap();
    let cells = plan.cells();
    assert_eq!(p.page, 1);
    assert_eq!(cells.len(), 20);
    assert_eq!(plan.edits().len(), 19);
    assert!(p.accept(PendingKind::GroupPreview, 1, 0, 20, cells[..9].to_vec()));
    p.local(Input::Discard);
    assert!(!p.type_text("25".into()));
    assert_eq!(p.plan(), Some(plan.clone()));
    p.local(Input::CancelReview);
    assert_eq!(p.plan(), Some(plan));
    p.local(Input::Restore);
    assert_eq!(p.plan().unwrap().cells().len(), 10);
    p.local(Input::Discard);
    assert!(p.clean() && p.plan().is_none());
}
#[test]
fn altered_page_duplicate_token_and_early_apply_fail() {
    let mut p = sample(19);
    p.type_text("0".into());
    let cells = p.plan().unwrap().cells();
    assert!(!p.accept(PendingKind::GroupPreview, 0, 0, 19, cells[..9].to_vec()));
    assert!(!p.accept(PendingKind::GroupPreview, 2, 0, 19, cells[1..10].to_vec()));
    assert!(p.accept(PendingKind::GroupPreview, 2, 0, 19, cells[..9].to_vec()));
    assert!(p.confirm().is_none());
    assert!(!p.accept(PendingKind::GroupNext(2, 2), 2, 2, 19, cells[18..].to_vec()));
    assert!(!p.accept(
        PendingKind::GroupNext(2, 1),
        3,
        1,
        19,
        cells[9..18].to_vec()
    ));
    assert!(p.accept(
        PendingKind::GroupNext(2, 1),
        2,
        1,
        19,
        cells[9..18].to_vec()
    ));
    assert!(p.accept(PendingKind::GroupNext(2, 2), 2, 2, 19, cells[18..].to_vec()));
    assert!(p.confirm().is_none());
    p.local(Input::Arm);
    assert!(p.confirm().is_some());
    assert!(p.accept(
        PendingKind::GroupNext(2, 1),
        2,
        1,
        19,
        cells[9..18].to_vec()
    ));
    p.local(Input::Arm);
    assert!(!p.review.as_ref().unwrap().armed);
    assert!(p.accept(PendingKind::GroupNext(2, 2), 2, 2, 19, cells[18..].to_vec()));
    assert!(p.confirm().is_none());
}
#[test]
fn preset_round_trip_preserves_shortlists_and_carries_no_targets() {
    let mut ws: EditorWorkspace =
        serde_json::from_str(r#"{"compact":true,"tags":{"9":"Alpha"},"lists":{"Try":[1,9]}}"#)
            .unwrap();
    assert!(ws.attribute_presets.is_empty());
    let mut p = sample(2);
    p.type_text("85".into());
    p.local(Input::SaveAs);
    p.type_text("Ace".into());
    ws.attribute_presets = p.modified_presets(true).unwrap();
    let raw = serde_json::to_string(&ws).unwrap();
    assert!(!raw.contains("Duplicate"));
    let restored: EditorWorkspace = serde_json::from_str(&raw).unwrap();
    assert_eq!(restored.tags[&9], "Alpha");
    assert_eq!(restored.lists["Try"].len(), 2);
    let mut q = sample(6);
    q.library = restored.attribute_presets;
    q.local(Input::Presets);
    q.local(Input::LoadPreset);
    assert_eq!(q.plan().unwrap().edits().len(), 6);
    q.local(Input::Presets);
    assert_eq!(q.mode, Mode::Edit);
    q.type_text("103".into());
    assert!(q.plan().is_none());
}
#[test]
fn preset_names_limits_and_deletion_are_guarded() {
    let mut p = sample(3);
    p.type_text("1".into());
    p.local(Input::SaveAs);
    for bad in ["  ", "xxxxxxxxxxxxxxxxxxxxxxxxx", "a\nb"] {
        p.type_text(bad.into());
        assert!(p.modified_presets(true).is_err());
    }
    p.type_text("한글".into());
    p.library = p.modified_presets(true).unwrap();
    assert_eq!(p.modified_presets(true), Err("bx_exists"));
    for n in 1..8 {
        p.type_text(n.to_string());
        p.library = p.modified_presets(true).unwrap();
    }
    assert_eq!(p.modified_presets(true), Err("bx_full"));
    p.local(Input::CancelReview);
    p.local(Input::Discard);
    p.local(Input::Presets);
    assert!(p.modified_presets(false).is_err());
    p.local(Input::DeletePreset);
    assert_eq!(p.modified_presets(false).unwrap().len(), 7);
    p.local(Input::PickPreset(1));
    assert!(p.modified_presets(false).is_err());
    p.writable = false;
    p.local(Input::DeletePreset);
    assert!(p.modified_presets(false).is_err());
}
#[test]
fn four_languages_fit_control_pool_and_review_locks_drafts() {
    let mut p = sample(64);
    p.type_text("74".into());
    for mode in [Mode::Edit, Mode::Save, Mode::Library, Mode::Edit] {
        p.mode = mode;
        if mode == Mode::Library {
            p.library.insert("Example".into(), p.rules().unwrap());
        }
        if mode == Mode::Edit && !p.library.is_empty() {
            p.review = Some(Review {
                token: 1,
                page: 0,
                armed: false,
            });
        }
        for l in Locale::ALL {
            let mut u = Ui::new(0.64);
            p.draw(&mut u, l, &View::default());
            assert!(u.buttons.len() <= SLOTS);
            if p.review.is_some() {
                assert!(!u.buttons.iter().any(|(_, e)| matches!(
                    e,
                    Input::Select(_) | Input::Apply | Input::Undo | Input::Back | Input::SaveAs
                )));
            }
        }
    }
}
#[test]
fn exact_selection_required_for_undo_even_with_the_same_count() {
    let mut p = sample(2);
    let mut v = View::default();
    v.group_undo = Some((vec![0, 1], 7, 2));
    assert_eq!(p.allowed_undo(&v), Some((7, 2)));
    p.players[1].id = 5;
    assert!(p.allowed_undo(&v).is_none());
    v.invalidate_undo();
    assert!(v.group_undo.is_none());
}
