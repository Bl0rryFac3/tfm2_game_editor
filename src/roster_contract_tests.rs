use super::*;
use crate::protocol::{Change, Request};
use serde_json::json;

fn screen() -> View {
    let doc = json!({"contract":{"InContract":{"team_id":7,"weekly_salary":18710699.487178538,
        "start_date":"2026-01-01T00:00:00","end_date":"2028-12-31T14:16:06","transfer_fee":125,
        "transfer_requests":[],"recruit_requests":[]}}});
    let mut v = View::default();
    v.load(
        Box::new(Snapshot {
            id: 13,
            team_id: Some(7),
            team: "First".into(),
            agreement: doc["contract"].clone(),
            fields: crate::records::roster_fields(&doc),
            members: vec![Member {
                id: 13,
                name: "Player".into(),
                skills: [Some(71); 12],
                roles: [None; 5],
            }],
            ..Default::default()
        }),
        None,
    );
    v.handle(Input::Tab(5));
    v
}
fn stage(v: &mut View, i: usize, raw: &str) {
    v.handle(Input::Select(i));
    v.terms.as_mut().unwrap().type_text(raw.into());
}
#[test]
fn numbers_require_complete_plain_decimal_input_and_keep_original_precision() {
    for bad in [
        "",
        "0.",
        "-1",
        "1e3",
        "0,1",
        "1000000000000001",
        "NaN",
        "inf",
        "1.00000000000000001",
        "25..01",
        ".2",
    ] {
        assert!(contracts::money(bad).is_none(), "{bad}");
    }
    for (s, n) in [
        ("001.020", 1.02),
        ("0", 0.),
        ("1000000000000000", 1e15),
        ("18710699.487178538", 18710699.487178538),
    ] {
        assert_eq!(contracts::money(s), Some(n))
    }
}
#[test]
fn term_drafts_lock_player_preserve_suffixes_and_require_exact_review() {
    let mut v = screen();
    v.handle(Input::Terms);
    stage(&mut v, 0, "0.25");
    stage(&mut v, 2, "2025-12-31");
    assert!(v.guarded_preview().is_none());
    stage(&mut v, 2, "2030-12-31");
    stage(&mut v, 3, "1.2");
    assert!(v.guarded_preview().is_none());
    v.handle(Input::Restore);
    let Some(Request::RosterDraft { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[1].after, "2030-12-31T14:16:06");
    let mut wrong = edits.clone();
    wrong[1].id = 21;
    assert!(v.verify_page(1, 0, 2, &wrong).is_err());
    assert!(v.apply_target().is_none());
    v.verify_page(1, 0, 2, &edits).unwrap();
    assert_eq!(v.apply_target(), Some((13, 1)));
    assert!(v.entry_text().is_none());
    assert!(v.handle(Input::Refresh).is_none());
    v.handle(Input::Tab(0));
    assert_eq!(v.tab, 5);
    v.handle(Input::CancelReview);
    assert!(v.apply_target().is_none());
    assert!(v.guarded_preview().is_some());
    v.handle(Input::Discard);
    assert!(!v.editing());
    assert_eq!(
        v.data.unwrap().agreement["InContract"]["weekly_salary"],
        json!(18710699.487178538)
    );
}
#[test]
fn pick_only_visible_clubs_and_reset_fee_when_switching_targets() {
    let mut v = screen();
    assert!(!v.accept_clubs(11, vec![]));
    assert!(v.accept_clubs(13, (0..21).map(|i| (i, format!("Club {i}"))).collect()));
    v.handle(Input::Destination(7));
    v.handle(Input::Destination(20));
    assert!(v.guarded_preview().is_none());
    v.handle(Input::SheetPage(true));
    v.movement.as_mut().unwrap().type_text("Club 20".into());
    v.handle(Input::Destination(20));
    assert_eq!(v.entry_text().unwrap(), "0");
    v.movement.as_mut().unwrap().type_text("-20".into());
    assert!(v.guarded_preview().is_none());
    v.movement.as_mut().unwrap().type_text("203".into());
    v.handle(Input::Restore);
    assert_eq!(v.entry_text().unwrap(), "Club 20");
    v.handle(Input::Destination(20));
    assert_eq!(v.entry_text().unwrap(), "0");
}
fn release_quote(v: &mut View) {
    let Some(Request::RosterMove { plan, .. }) = v.guarded_preview() else {
        panic!()
    };
    let changes = vec![Change {
        name: "Player".into(),
        label: "release_contract".into(),
        before: json!("First"),
        after: json!("FreeAgent"),
    }];
    assert!(!v.accept_quote(22, plan.clone(), vec![], None));
    let mut other = plan.clone();
    other.player = 1;
    assert!(!v.accept_quote(22, other, changes.clone(), None));
    assert!(v.accept_quote(22, plan, changes, None));
}
#[test]
fn cancelling_or_reopening_review_clears_irreversible_confirmation() {
    let mut v = screen();
    v.handle(Input::Release);
    release_quote(&mut v);
    assert!(v.confirmed_move().is_none());
    v.handle(Input::Arm);
    assert!(matches!(
        v.confirmed_move(),
        Some((13, Request::ConfirmMove { token: 22, .. }))
    ));
    assert!(v.apply_target().is_none());
    v.handle(Input::CancelReview);
    release_quote(&mut v);
    assert!(v.confirmed_move().is_none());
    v.handle(Input::Arm);
    v.handle(Input::Arm);
    assert!(v.confirmed_move().is_none());
}
fn layout(v: &View, armed: bool) {
    let s = v.data.as_ref().unwrap();
    for l in Locale::ALL {
        for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
            let mut u = Ui::new(View::scaling(w, h));
            v.frame(&mut u, l, s, 0);
            if let Some(m) = &v.movement {
                m.draw(&mut u, l, s)
            } else {
                v.contract_panel(&mut u, l, s)
            }
            assert!(u.buttons.len() <= SLOTS);
            assert_eq!(u.buttons.iter().any(|(_, k)| *k == Input::Confirm), armed);
            assert!(u
                .labels
                .iter()
                .all(|(_, v)| !v.starts_with("ct_") && !v.starts_with("field.")));
            if v.editing() {
                assert!(u.buttons.iter().all(|(_, k)| !matches!(
                    k,
                    Input::Player(_) | Input::Undo | Input::Refresh | Input::Back
                )))
            }
        }
    }
}
#[test]
fn all_locales_and_sizes_keep_move_and_edit_controls_separate() {
    let mut v = screen();
    layout(&v, false);
    v.handle(Input::Terms);
    stage(&mut v, 0, "500");
    layout(&v, false);
    let Some(Request::RosterDraft { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    v.verify_page(1, 0, 1, &edits).unwrap();
    layout(&v, false);
    v.handle(Input::CancelReview);
    v.handle(Input::Discard);
    v.accept_clubs(13, (1..55).map(|i| (i, format!("Club {i}"))).collect());
    layout(&v, false);
    v.handle(Input::Destination(3));
    layout(&v, false);
    v.handle(Input::Discard);
    v.handle(Input::Release);
    layout(&v, false);
    release_quote(&mut v);
    layout(&v, false);
    v.handle(Input::Arm);
    layout(&v, true);
}
fn advanced_screen() -> View {
    let mut v = screen();
    let p = v.data.as_mut().unwrap();
    p.agreement["InContract"]["incentives"] = json!([]);
    p.fields =
        crate::records::roster_fields(&json!({"contract":p.agreement,"squad_status":"General"}));
    v.handle(Input::Clauses);
    v
}
#[test]
fn status_uses_discrete_native_choices_without_absorbing_text_or_bonuses() {
    let mut v = advanced_screen();
    assert_eq!(v.entry_text(), None);
    assert!(!v.terms.as_mut().unwrap().type_text("Other".into()));
    v.handle(Input::NextRole);
    let Some(Request::RosterClauses { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    assert_eq!(edits[0].after, "Sub");
    stage(&mut v, 5, "10");
    assert!(v.guarded_preview().is_none());
    v.handle(Input::Restore);
    v.verify_page(42, 0, 1, &edits).unwrap();
    assert_eq!(v.apply_target(), Some((13, 42)));
    v.handle(Input::CancelReview);
    assert_eq!(v.apply_target(), None);
}
#[test]
fn blank_zero_and_fractional_bonus_are_different_and_exact_pages_are_required() {
    let mut v = advanced_screen();
    stage(&mut v, 5, "0");
    stage(&mut v, 9, "10.125");
    let Some(Request::RosterClauses { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    assert_eq!(edits[0].before, serde_json::Value::Null);
    assert_eq!(edits[0].after, json!(0.0));
    assert_eq!(edits[1].after, json!(10.125));
    let mut altered = edits.clone();
    altered[1].after = json!(10.13);
    assert!(v.verify_page(1, 0, 2, &altered).is_err());
    assert!(v.apply_target().is_none());
    stage(&mut v, 5, "");
    let Some(Request::RosterClauses { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    assert_eq!(edits.len(), 1);
    stage(&mut v, 5, "1.00000000000000001");
    assert!(v.guarded_preview().is_none());
}

#[test]
fn date_span_tracks_both_draft_dates_without_changing_the_terms() {
    let mut v = screen();
    v.handle(Input::Terms);
    stage(&mut v, 1, "2028-02-28");
    stage(&mut v, 2, "2028-03-01");
    let s = v.data.as_ref().unwrap();
    for l in Locale::ALL {
        let mut u = Ui::new(View::scaling(1280., 720.));
        v.contract_panel(&mut u, l, s);
        for t in [l.text("ct_span"), "1095", "2"] {
            assert!(u.labels.iter().any(|(_, text)| text == t), "{t}");
        }
    }
    let Some(Request::RosterDraft { edits, .. }) = v.guarded_preview() else {
        panic!()
    };
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].after, "2028-02-28T00:00:00");
    assert_eq!(edits[1].after, "2028-03-01T14:16:06");
    stage(&mut v, 2, "2028-02-27");
    assert!(v.guarded_preview().is_none());
    stage(&mut v, 2, "2028-02-");
    assert!(v.guarded_preview().is_none());
}

#[test]
fn spans_count_date_boundaries_and_validate_both_clocks() {
    use crate::economy::contract_span as span;
    assert_eq!(span("0001-01-01", "9999-12-31"), Some(3652058));
    assert_eq!(span("1900-02-28", "1900-03-01"), Some(1));
    assert_eq!(span("2000-02-28", "2000-03-01"), Some(2));
    assert_eq!(
        span("2027-12-31T23:59:59", "2028-12-31T23:59:59"),
        Some(366)
    );
    assert_eq!(
        span("2027-12-31T23:59:59.99", "2028-01-01T00:00:00"),
        Some(1)
    );
    assert_eq!(
        span("2026-01-01T09:30:00.100", "2026-01-01T09:30:00.10"),
        Some(0)
    );
    assert_eq!(
        span("2026-01-01T09:30:00.1", "2026-01-01T09:30:00.099"),
        None
    );
    for bad in [
        "0000-01-01",
        "2026-02-29",
        "2027-01-01T00:00:00Z",
        "2026-01",
        "🚫",
    ] {
        assert_eq!(span(bad, "2028-01-01"), None);
        assert_eq!(span("2025-01-01", bad), None);
    }
}

#[test]
fn day_span_covers_a_full_gregorian_cycle() {
    let mut days = 0;
    for year in 2000..2400 {
        let start = format!("{year}-01-01");
        let end = format!("{}-01-01", year + 1);
        let span = crate::economy::contract_span(&start, &end).unwrap();
        assert!([365, 366].contains(&span));
        days += span;
    }
    assert_eq!(days, 146097);
}
#[test]
fn protected_contract_shows_only_read_only_terms_and_clauses_in_every_locale() {
    for previous in [None, Some((0, false)), Some((3, true))] {
        let mut v = screen();
        v.data.as_mut().unwrap().contract_notice = Some(crate::roster::ContractNotice { previous });
        for action in [Input::Terms, Input::Release, Input::Clauses, Input::Clauses] {
            v.handle(action);
            assert!(v.terms.is_none() && v.movement.is_none());
            assert!(v.club_request().is_none());
            assert!(!v.accept_clubs(13, vec![(2, "Other".into())]));
            let s = v.data.as_ref().unwrap();
            for l in Locale::ALL {
                for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
                    let mut u = Ui::new(View::scaling(w, h));
                    v.contract_panel(&mut u, l, s);
                    assert!(u.buttons.len() <= SLOTS);
                    assert!(u.buttons.iter().all(|(_, i)| !matches!(
                        i,
                        Input::Terms
                            | Input::Release
                            | Input::Clubs
                            | Input::Preview
                            | Input::Confirm
                    )));
                    assert!(u.labels.iter().any(|(_, t)| t == l.text("guard_title")));
                    assert!(u.labels.iter().all(|(_, t)| !t.starts_with("guard_")));
                    if let Some((id, _)) = previous {
                        assert!(u
                            .labels
                            .iter()
                            .any(|(_, t)| t.contains(&format!("#{id}  →  #7"))));
                    }
                }
            }
        }
    }
}
#[test]
fn viewing_protected_bonuses_never_carries_a_draft_over_to_another_player() {
    let mut v = screen();
    v.data.as_mut().unwrap().contract_notice = Some(Default::default());
    v.handle(Input::Clauses);
    assert!(v.protected_clauses && !v.editing());
    let mut other = screen().data.unwrap();
    other.id = 14;
    other.members[0].id = 14;
    v.load(other, None);
    assert!(!v.protected_clauses);
    v.handle(Input::Tab(5));
    v.handle(Input::Terms);
    assert!(v.terms.is_some());
}
#[test]
fn fixture_picker_is_discrete_and_requires_both_values() {
    let mut v = advanced_screen();
    let games = serde_json::from_value(json!([
        {"id":0,"date":"2026-02-05T16:00:00","home":7,"away":4,"need":2},
        {"id":9,"date":"2026-02-08T16:00:00","home":3,"away":7,"need":2}]))
    .unwrap();
    assert!(!v.set_fixtures(11, vec![]));
    assert!(v.set_fixtures(13, games));
    stage(&mut v, 8, "52.875");
    assert!(v.guarded_preview().is_none());
    v.handle(Input::Select(10));
    v.handle(Input::CycleFixture(false));
    layout(&v, false);
    v.handle(Input::Select(10));
    assert!(v.entry_text().is_none());
    assert!(!v.terms.as_mut().unwrap().type_text("45".into()));
    v.handle(Input::CycleFixture(true));
    let Some(Request::RosterClauses {
        fixture: Some(g),
        edits,
        ..
    }) = v.guarded_preview()
    else {
        panic!()
    };
    assert_eq!(edits[1].after, 0);
    assert_eq!(g.id, 0);
    v.verify_page(9, 0, 2, &edits).unwrap();
    assert!(!v.set_fixtures(13, vec![]));
    v.handle(Input::CycleFixture(true));
    assert_eq!(v.apply_target(), Some((13, 9)));
    layout(&v, false);
    v.handle(Input::CancelReview);
    v.handle(Input::Restore);
    assert!(v.guarded_preview().is_none());
}

#[test]
fn paired_rank_review_has_exact_proposals_and_localized_shortcut_hints() {
    let mut v = advanced_screen();
    stage(&mut v, 7, "4");
    assert!(v.guarded_preview().is_none());
    stage(&mut v, 6, "100.25");
    let Some(Request::RosterClauses { edits, .. }) = v.guarded_preview() else { panic!() };
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[1].after, json!(4));
    let mut altered = edits.clone();
    altered[1].after = json!(1);
    assert!(v.verify_page(1, 0, 2, &altered).is_err());
    v.verify_page(2, 0, 2, &edits).unwrap();
    let p = v.data.as_ref().unwrap();
    for l in Locale::ALL {
        for (w,h) in [(1280.,720.),(1366.,768.),(1920.,1080.)] {
            let mut u = Ui::new(View::scaling(w,h));
            v.frame(&mut u,l,p,0);
            v.contract_panel(&mut u,l,p);
            for key in ["native_save", "native_advance"] {
                assert_ne!(l.text(key),key);
                assert!(u.labels.iter().any(|(_,s)| s==l.text(key)));
            }
            assert!(u.buttons.len()<=SLOTS);
        }
    }
    v.handle(Input::CancelReview);
    stage(&mut v, 7, "11");
    assert!(v.guarded_preview().is_none());
    stage(&mut v, 7, "");
    let Some(Request::RosterClauses{edits,..}) = v.guarded_preview() else { panic!() };
    assert_eq!(edits[1].after, json!(1));
}

#[test]
fn clearing_ranked_amount_shows_both_deletions_in_review() {
    let mut v = screen();
    let p = v.data.as_mut().unwrap();
    p.agreement["InContract"]["incentives"] = json!([{"OnLeagueRank":{"rank":7,"bonus":40.0}}]);
    p.fields = crate::records::roster_fields(&json!({"contract":p.agreement,"squad_status":"General"}));
    v.handle(Input::Clauses);
    stage(&mut v,6,"");
    let Some(Request::RosterClauses{edits,..}) = v.guarded_preview() else { panic!() };
    assert_eq!(edits.len(),2);
    assert_eq!(edits[1].before,json!(7));
    assert!(edits.iter().all(|e|e.after.is_null()));
    v.verify_page(8,0,2,&edits).unwrap();
    assert_eq!(v.apply_target(),Some((13,8)));
}
