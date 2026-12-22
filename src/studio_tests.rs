use super::super::super::{Draft, PreviewKind};
use super::*;
use crate::performance::{PresetChange, PresetField, PresetStatus};
use crate::protocol::{Change, Edit, Field, RecordDetail, RecordSummary};
use serde_json::json;

fn subject(kind: RecordKind, id: usize) -> RecordSummary {
    RecordSummary {
        kind,
        id,
        name: "Twin".into(),
        subtitle: "Comets".into(),
        team_id: Some(7),
        region_id: None,
        age: Some(25),
        rating: None,
        potential: None,
        salary: None,
        contract_end: None,
        positions: vec![],
        free_agent: false,
    }
}
fn state() -> State {
    State {
        open: true,
        ..Default::default()
    }
}
fn render(s: &State) -> Vec<Command> {
    let mut result = vec![];
    for scale in [0.53, 0.67, 0.72, 1.0] {
        let mut u = Ui::new(scale);
        s.studio_panel(&mut u);
        assert!(u.buttons.len() <= SLOTS);
        let rects: Vec<_> = u
            .rects
            .iter()
            .copied()
            .chain(u.fields.iter().map(|f| f.1))
            .collect();
        for (i, &[x, y, w, h]) in rects.iter().enumerate() {
            assert!(x >= 0 && x + w <= 1880 && y >= 0 && y + h <= 1040 && w > 0 && h > 0);
            for &[a, b, c, d] in &rects[i + 1..] {
                assert!(
                    x >= a + c || a >= x + w || y >= b + d || b >= y + h,
                    "{:?} {:?}",
                    rects[i],
                    [a, b, c, d]
                );
            }
        }
        result = u
            .buttons
            .iter()
            .map(|(_, i)| {
                if let W(c) = i {
                    *c
                } else {
                    panic!("unexpected route")
                }
            })
            .collect();
    }
    result
}
pub(in crate::client) fn check_layout() {
    let mut s = state();
    for lang in Locale::ALL {
        s.locale = lang;
        for k in [Athlete, Staff, Team] {
            s.kind = k;
            s.studio.page = Page::Fields;
            s.browse.selection.insert(1);
            for (i, &section) in s.sections().iter().enumerate() {
                s.browse.section_index = i;
                s.browse.active_field = Some("a0".into());
                let fields = (0..13)
                    .map(|n| Field {
                        section,
                        key: if section == Section::Mastery {
                            format!("mastery.c{n}")
                        } else {
                            format!("a{n}")
                        },
                        label: "Long field".into(),
                        value: json!(70),
                        min: Some(0),
                        max: Some(100),
                        editable: true,
                    })
                    .collect();
                s.browse.detail = Some(RecordDetail {
                    summary: subject(k, 1),
                    fields,
                    communication: None,
                    retirement_year: None,
                });
                if section == Section::Mastery {
                    s.browse.active_field = Some("mastery.c0".into())
                }
                let a = render(&s);
                assert!(
                    a.contains(&Command::Field(0)) && a.contains(&Stage) && a.contains(&Next(true))
                );
                assert_eq!(a.contains(&Check(0)), section == Section::Mastery);
                assert_eq!(a.contains(&Region), section == Section::Languages);
                assert_eq!(
                    a.contains(&Set),
                    matches!(
                        section,
                        Section::Stats | Section::Mastery | Section::Team | Section::Staff
                    )
                );
                assert_eq!(a.contains(&Release), section == Section::Contracts);
                assert_eq!(a.contains(&Roster), k == Team);
            }
        }
    }
}
#[test]
fn graphics_requires_preview_and_has_no_alternate_exit_during_review() {
    let mut s = state();
    s.studio.page = Page::Graphics;
    assert!(!render(&s).contains(&Schedule));
    for step in [
        PresetState::Off,
        PresetState::On,
        PresetState::PendingRestore,
        PresetState::PendingEnable,
    ] {
        s.performance = Some(PresetStatus {
            state: step,
            changes: vec![],
            preserved: 1,
            last_error: None,
        });
        assert_eq!(render(&s).contains(&ShowPreset), step == PresetState::On);
        s.performance.as_mut().unwrap().changes = vec![
            PresetChange {
                field: PresetField::Width,
                before: json!(1920),
                after: json!(1280)
            };
            5
        ];
        let allowed = matches!(step, PresetState::Off | PresetState::On);
        assert_eq!(render(&s).contains(&ShowPreset), allowed);
        if allowed {
            s.performance_review = true;
            assert_eq!(render(&s), vec![Cancel, Schedule]);
            s.performance_review = false
        }
    }
}
#[test]
fn transfer_picker_hides_fee_and_offers_for_staff() {
    let mut s = state();
    s.studio.page = Page::Move;
    assert!(!render(&s).contains(&Destination));
    for k in [Staff, Athlete] {
        s.transfer_source = Some(subject(k, 1));
        s.transfer_destination = None;
        if k == Athlete {
            // Use a live outgoing transfer round, not an uninitialized screen.
            assert!(s.offer_loaded(Box::new(crate::protocol::OfferContext {
                athlete: 1,
                owner: Some(9),
                policy: None,
                agreement: json!({"InContract":{"team_id":7,"transfer_requests":[
                    {"team_id":9,"phase":[{"state":"Waiting"}]}],"recruit_requests":[]}}),
            })));
        }
        let a = render(&s);
        assert!(a.contains(&Destination) && !a.contains(&Preview));
        assert_eq!(a.contains(&Offer(OfferAction::Accept)), k == Athlete);
        let mut u = Ui::new(1.);
        s.studio_panel(&mut u);
        assert_eq!(u.fields.len(), usize::from(k == Athlete));
        s.transfer_destination = Some(subject(Team, 9));
        assert!(render(&s).contains(&Preview));
        s.transfer_source.as_mut().unwrap().free_agent = true;
        let mut u = Ui::new(1.);
        s.studio_panel(&mut u);
        assert!(u.fields.is_empty())
    }
}
#[test]
fn workspace_routes_and_confirmations_have_no_cross_page_actions() {
    let mut s = state();
    let home = render(&s);
    for cmd in [
        Browse(Athlete),
        Browse(Staff),
        Browse(Team),
        Move,
        Economy,
        Graphics,
        Queue,
        Dashboard,
        Resize,
        LocaleNext,
        Close,
        Ask(Question::Undo),
    ] {
        assert!(home.contains(&cmd))
    }
    s.wage_undo = Some((38, 2));
    let wages = render(&s);
    assert!(!wages.contains(&Ask(Question::Undo)));
    // Tile, sidebar, plus the dedicated Undo redirect.
    assert_eq!(wages.iter().filter(|c| **c == Economy).count(), 3);
    s.wage_undo = None;
    s.staged = p50_queue(2).staged;
    for q in [
        Question::Clear,
        Question::Undo,
        Question::Remove(1),
        Question::Scope,
    ] {
        s.studio.confirm = Some(q);
        assert!(s.locked());
        assert_eq!(render(&s), vec![Cancel, Confirm])
    }
}
#[test]
fn mixed_queue_separates_shared_ids_and_clamps_after_last_removal() {
    let mut s = state();
    s.studio.page = Page::Queue;
    for n in 0..11 {
        let kind = [Athlete, Staff, Team][n % 3];
        s.staged.push(Draft {
            name_at_stage: "Twin".into(),
            edit: Edit {
                kind,
                id: n / 3,
                key: "name".into(),
                before: json!("Twin"),
                after: json!("Changed"),
            },
            section: Section::Stats,
            team: Some(7),
        })
    }
    let a = render(&s);
    assert!(s.locked() && a.contains(&QueuePage(true)) && !a.contains(&Load(10)));
    for k in [Athlete, Staff, Team] {
        s.kind = k;
        s.browse.section_index = 0;
        assert_eq!(
            s.staged
                .iter()
                .filter(|d| d.in_scope(
                    k,
                    Section::Stats,
                    &crate::protocol::EditScope::Ids(vec![0])
                ))
                .count(),
            1
        )
    }
    s.studio.queue_page = 1;
    assert!(render(&s).contains(&Ask(Question::Remove(10))));
    s.staged.pop();
    assert_eq!(s.queue_slice(), 0);
    assert!(render(&s).contains(&Load(9)));
    assert!(!render(&s).contains(&QueuePage(true)));
}
#[test]
fn workspace_reviews_require_last_page_and_irreversible_ack() {
    let mut s = state();
    let c = Change {
        name: "#1 Twin".into(),
        label: "field.name".into(),
        before: json!("A"),
        after: json!("B"),
    };
    for kind in [
        PreviewKind::Transfer,
        PreviewKind::Release,
        PreviewKind::Offer,
        PreviewKind::Staged,
    ] {
        s.review = Some(Review {
            kind,
            acknowledged: false,
            page: 0,
            pages: 2,
            total: 17,
            affected: 1,
            token: 3,
            changes: vec![c.clone(); 16],
        });
        assert_eq!(render(&s), vec![Cancel, Next(true)]);
        let r = s.review.as_mut().unwrap();
        r.page = 1;
        r.changes.truncate(1);
        let a = render(&s);
        assert!(a.contains(&Ack) && !a.contains(&Apply));
        s.review.as_mut().unwrap().acknowledged = true;
        assert!(render(&s).contains(&Apply));
        let r = s.review.as_mut().unwrap();
        r.acknowledged = false;
        r.page = 0;
        r.pages = 1;
        r.total = 1;
        assert_eq!(render(&s).contains(&Apply), kind == PreviewKind::Staged);
    }
}

#[test]
fn workspace_entry_and_lock_are_consistent_with_unsaved_changes() {
    let mut s = state();
    assert!(s.in_studio());
    s.staged.push(Draft {
        name_at_stage: "Twin".into(),
        edit: Edit {
            kind: Athlete,
            id: 1,
            key: "stat.last_hit".into(),
            before: json!(90),
            after: json!(91),
        },
        section: Section::Stats,
        team: Some(7),
    });
    assert!(s.locked() && s.in_studio());
    s.studio.page = Page::Queue;
    assert!(render(&s).contains(&Load(0)));
    s.performance_review = true;
    s.staged.clear();
    assert!(s.locked());
    s.performance_review = false;
    assert!(!s.locked());
    s.open = false;
    assert!(!s.in_studio());
}

fn offer_state(owner: Option<usize>, phase: serde_json::Value) -> State {
    let mut s = state();
    s.studio.page = Page::Move;
    let mut a = subject(Athlete, 1);
    a.free_agent = true;
    a.team_id = None;
    s.transfer_source = Some(a);
    s.transfer_destination = Some(subject(Team, 0));
    assert!(s.offer_loaded(Box::new(crate::protocol::OfferContext {
        athlete: 1,
        owner,
        policy: None,
        agreement: json!({"FreeAgent":{"requests":[{"team_id":0,"phase":[phase]}]}}),
    })));
    s
}

#[test]
fn offer_permissions_and_news_decisions_are_distinct_from_the_destination() {
    for (state, reason) in [
        ("Waiting", "offer_reply_in_news"),
        ("PendingFinalApproval", "offer_final_approval"),
    ] {
        let mut s = offer_state(
            Some(0),
            json!({"state":state,"is_ask":true,"is_draft":false}),
        );
        for lang in Locale::ALL {
            s.locale = lang;
            let actions = render(&s);
            assert!(!actions.contains(&Preview));
            assert!(s.workspace_transfer(0.).is_none());
            for a in market::ACTIONS {
                assert!(!actions.contains(&Offer(a)));
                assert!(s.workspace_offer(a).is_none());
            }
            assert_eq!(s.transfer_block(), Some(reason));
        }
        s.transfer_destination = Some(subject(Team, 4));
        assert!(render(&s).contains(&Preview));
        assert!(s.workspace_offer(OfferAction::Accept).is_none());
    }
}

#[test]
fn only_the_reviewed_outgoing_offer_can_be_submitted() {
    use crate::protocol::Request;
    let mut s = offer_state(
        Some(0),
        json!({"state":"Waiting","is_ask":false,"is_draft":false,"weekly_salary":255.25}),
    );
    let enabled = render(&s);
    assert!(enabled.contains(&Offer(OfferAction::Accept)));
    assert!(!enabled.contains(&Offer(OfferAction::ClearCooldown)));
    assert!(!enabled.contains(&Offer(OfferAction::LimitWage)));
    let b = s.studio.offer.as_mut().unwrap();
    b.policy = Some(crate::signing_policy::SigningPolicy {
        min: None,
        max: Some(200),
    });
    let agreement = b.agreement.clone();
    assert!(render(&s).contains(&Offer(OfferAction::LimitWage)));
    assert!(matches!(s.workspace_offer(OfferAction::LimitWage),
        Some(Request::ClubOffer{athlete:1, club:0, agreement: current, policy: Some(p),..})
        if current==agreement && p.max==Some(200)));
    s.transfer_source.as_mut().unwrap().id = 2;
    assert!(s.workspace_offer(OfferAction::Accept).is_none());
    assert!(s.workspace_transfer(0.).is_none());
    assert!(!render(&s).contains(&Preview));
}

#[test]
fn stale_or_missing_read_cannot_arm_the_wrong_player() {
    let mut s = offer_state(
        None,
        json!({"state":"Waiting","is_ask":false,"is_draft":false}),
    );
    assert!(render(&s).contains(&Preview));
    assert!(s.workspace_offer(OfferAction::Accept).is_none());
    let mut basis = s.studio.offer.take().unwrap();
    assert!(!render(&s).contains(&Preview));
    assert!(render(&s).contains(&Refresh));
    basis.athlete = 2;
    assert!(!s.offer_loaded(basis.clone()));
    basis.athlete = 1;
    basis.agreement = json!({"InContract":{"team_id":2}});
    assert!(!s.offer_loaded(basis));
    assert!(s.move_basis().is_none());
}

#[test]
fn staff_picker_has_its_own_source_and_rejects_a_same_team_preview() {
    let mut s = state();
    s.studio.page = Page::Move;
    assert!(render(&s).contains(&StaffSource));
    s.transfer_source = Some(subject(Staff, 3));
    s.transfer_destination = Some(subject(Team, 7));
    assert!(!render(&s).contains(&Preview));
    s.transfer_destination = Some(subject(Team, 0));
    let actions = render(&s);
    assert!(actions.contains(&Preview));
    assert!(actions.iter().all(|c| !matches!(c, Offer(_))));
}

#[test]
fn workspace_icons_and_queue_counts_fit_in_every_language() {
    let mut s = state();
    for kind in [Athlete, Staff, Staff, Team, Team, Team] {
        s.staged.push(Draft {
            name_at_stage: "Twin".into(),
            edit: Edit {
                kind,
                id: s.staged.len(),
                key: "name".into(),
                before: json!("A"),
                after: json!("B"),
            },
            section: Section::Stats,
            team: Some(7),
        });
    }
    for l in Locale::ALL {
        s.locale = l;
        render(&s);
        for scale in [0.53, 0.67, 0.72, 1.] {
            let mut u = Ui::new(scale);
            s.studio_panel(&mut u);
            assert!(u.id < 300);
            for t in ["1", "2", "3", "6", "v1.2"] {
                assert!(u.labels.iter().any(|(_, v)| v == t), "{t}");
            }
            for key in [
                "players",
                "staff",
                "teams",
                "transfers",
                "economy",
                "performance",
            ] {
                assert!(u.labels.iter().any(|(_, v)| v == l.text(key)), "{key}");
            }
        }
    }
}

#[test]
fn staff_terms_are_informational_and_names_have_no_dangling_separator() {
    let mut s = state();
    s.studio.page = Page::Move;
    let mut person = subject(Staff, 312);
    person.age = Some(42);
    person.salary = Some(90421.75);
    person.contract_end = Some("2028-12-31".into());
    s.transfer_source = Some(person);
    let mut dest = subject(Team, 7);
    dest.subtitle.clear();
    s.transfer_destination = Some(dest);
    for l in Locale::ALL {
        s.locale = l;
        let mut u = Ui::new(0.67);
        s.studio_panel(&mut u);
        assert!(u.fields.is_empty());
        assert!(u
            .labels
            .iter()
            .any(|(_, v)| v == &l.format_decimal(90421.75)));
        assert!(u.labels.iter().any(|(_, v)| v == l.text("ws_already_here")));
        assert!(u.labels.iter().all(|(_, v)| !v.trim_end().ends_with('·')));
        s.transfer_source.as_mut().unwrap().subtitle.clear();
    }
}

#[test]
fn workspace_resume_retains_direct_routes_and_fits_every_locale() {
    let mut s = state();
    for l in Locale::ALL {
        s.locale = l;
        let commands = render(&s);
        assert_eq!(commands.iter().filter(|c| **c == ResumeScout).count(), 2);
        for k in [Athlete, Staff, Team] {
            assert_eq!(commands.iter().filter(|c| **c == Browse(k)).count(), 2);
        }
        for scale in [0.53, 0.67, 0.72, 1.0] {
            let mut u = Ui::new(scale);
            s.studio_panel(&mut u);
            for text in [
                l.text("ws_open_scout").to_owned(),
                format!("{}  ·  {}", l.text("players"), l.text("search")),
                format!("{}  ·  0", l.text("selected")),
            ] {
                assert!(u.labels.iter().any(|(_, v)| v == &text), "{text}");
            }
        }
    }
}

#[test]
fn navigation_never_overrides_field_return_or_a_modal() {
    let mut s = state();
    for page in [Page::Graphics, Page::Queue, Page::Move] {
        s.studio.page = page;
        let commands = render(&s);
        assert!(commands.contains(&ResumeScout));
        assert!(!commands.contains(&BackToList));
    }
    s.studio.page = Page::Fields;
    let commands = render(&s);
    assert!(commands.contains(&BackToList));
    assert!(!commands.contains(&ResumeScout));
    s.studio.page = Page::Home;
    s.studio.confirm = Some(Question::Undo);
    assert_eq!(render(&s), vec![Cancel, Confirm]);
}

fn panel_text(s: &State, scale: f32) -> Vec<String> {
    let mut u = Ui::new(scale);
    s.studio_panel(&mut u);
    u.labels.into_iter().map(|(_, t)| t).collect()
}

fn display_fixture(state: PresetState) -> PresetStatus {
    use PresetField::*;
    PresetStatus {
        state,
        changes: [
            (ScreenMode, json!("Borderless"), json!("Windowed")),
            (Width, json!(1920), json!(1280)),
            (Height, json!(1080), json!(720)),
            (FrameLimit, json!(0), json!(30)),
            (VerticalSync, json!(true), json!(false)),
        ].into_iter().map(|(field, before, after)| PresetChange { field, before, after }).collect(),
        preserved: 0,
        last_error: None,
    }
}

#[test]
fn graphics_inspection_shows_actual_values_before_the_exclusive_review() {
    let mut s = state();
    s.studio.page = Page::Graphics;
    s.performance = Some(display_fixture(PresetState::Off));
    for l in Locale::ALL {
        s.locale = l;
        s.performance_review = false;
        let commands = render(&s);
        assert!(commands.contains(&ShowPreset) && commands.contains(&Refresh));
        assert!(!commands.contains(&Schedule));
        for scale in [0.53, 0.67, 0.72, 1.] {
            let text = panel_text(&s, scale);
            for c in &s.performance.as_ref().unwrap().changes {
                for v in [&c.before, &c.after] {
                    assert!(text.contains(&display_preset(l, c.field, v)));
                }
                assert!(text.iter().any(|v| v == l.text(c.field.label_key())));
            }
            assert!(!text.iter().any(|v| v == l.text("performance_restart")));
        }
        s.performance_review = true;
        assert_eq!(render(&s), vec![Cancel, Schedule]);
        assert!(panel_text(&s, 0.53).iter().any(|v| v == l.text("performance_enable")));
    }
}

#[test]
fn no_changes_off_and_restoring_a_fully_preserved_preset_are_distinct() {
    let mut s = state();
    s.studio.page = Page::Graphics;
    for step in [PresetState::Off, PresetState::On] {
        let mut p = display_fixture(step);
        p.changes.clear();
        if step == PresetState::On { p.preserved = 5; }
        s.performance = Some(p);
        let labels = panel_text(&s, 0.67);
        assert!(labels.iter().any(|v| v == s.locale.text("ws_none")));
        assert_eq!(labels.iter().any(|v| v == "5"), step == PresetState::On);
        assert_eq!(render(&s).contains(&ShowPreset), step == PresetState::On);
    }
    s.performance_review = true;
    assert_eq!(render(&s), vec![Cancel, Schedule]);
    assert!(panel_text(&s, 0.67).iter().any(|v| v == s.locale.text("performance_restore")));
}

#[test]
fn pending_graphics_show_restart_guidance_and_cannot_be_queued_twice() {
    let mut s = state();
    s.studio.page = Page::Graphics;
    for step in [PresetState::PendingEnable, PresetState::PendingRestore] {
        s.performance = Some(display_fixture(step));
        for l in Locale::ALL {
            s.locale = l;
            let actions = render(&s);
            assert!(actions.contains(&Refresh));
            assert!(!actions.contains(&Schedule) && !actions.contains(&ShowPreset));
            assert!(panel_text(&s, 0.53).iter().any(|v| v == l.text("performance_restart")));
        }
    }
}

#[test]
fn graphics_read_errors_and_preserved_count_can_both_be_seen() {
    let mut s = state();
    s.studio.page = Page::Graphics;
    assert!(!render(&s).contains(&ShowPreset));
    let mut p = display_fixture(PresetState::On);
    p.changes.truncate(2);
    p.preserved = 3;
    p.last_error = Some(crate::performance::PresetError::Stale);
    s.performance = Some(p);
    for l in Locale::ALL {
        s.locale = l;
        let labels = panel_text(&s, 0.53);
        for key in ["perf_stale", "performance_preserved"] {
            assert!(labels.iter().any(|v| v == l.text(key)));
        }
        assert!(labels.iter().any(|v| v == "3"));
        assert!(!render(&s).contains(&Schedule));
    }
}

#[test]
fn empty_queue_offers_a_safe_route_and_only_a_populated_queue_has_row_actions() {
    let mut s = state();
    s.studio.page = Page::Queue;
    for l in Locale::ALL {
        s.locale = l;
        let actions = render(&s);
        assert_eq!(actions.iter().filter(|a| **a == ResumeScout).count(), 2);
        assert!(!actions.iter().any(|a| matches!(a, Load(_) | Stage | Apply | Preview | Ask(_))));
        for scale in [0.53, 0.67, 0.72, 1.0] {
            let labels = panel_text(&s, scale);
            for key in ["ws_empty", "ws_start", "ws_find", "ws_enter", "ws_inspect", "ws_open_scout"] {
                assert!(labels.iter().any(|v| v == l.text(key)), "{key} {scale} {l:?}");
            }
            assert!(!labels.iter().any(|v| v == l.text("ws_return")));
        }
    }
    s.staged.push(Draft {
        name_at_stage: "Twin".into(),
        edit: Edit {kind: Athlete, id: 14, key: "name".into(), before: json!("Old"), after: json!("New")},
        section: Section::Stats, team: Some(7),
    });
    let actions = render(&s);
    assert!(actions.contains(&Load(0)) && actions.contains(&Ask(Question::Remove(0))));
    assert_eq!(actions.iter().filter(|a| **a == ResumeScout).count(), 1);
    let labels = panel_text(&s, 0.67);
    assert!(labels.iter().any(|v| v == s.locale.text("ws_value_pair")));
    assert!(!labels.iter().any(|v| v == s.locale.text("ws_empty")));
}

#[test]
fn transfer_cards_only_open_the_matching_source_picker() {
    let mut s = state();
    s.studio.page = Page::Move;
    for l in Locale::ALL {
        s.locale = l;
        let actions = render(&s);
        for (cmd, y) in [(Source, 467), (StaffSource, 631)] {
            assert_eq!(actions.iter().filter(|a| **a == cmd).count(), 1);
            let mut u = Ui::new(0.67);
            s.studio_panel(&mut u);
            let n = u.rects.iter().position(|r| *r == [291, y, 814, 143]).unwrap();
            assert_eq!(u.buttons[n].1, W(cmd));
        }
        assert!(!actions.iter().any(|a| matches!(a, Destination | Preview | Apply | Offer(_))));
    }
    s.transfer_source = Some(subject(Staff, 356));
    let actions = render(&s);
    assert_eq!(actions.iter().filter(|a| **a == StaffSource).count(), 1);
    assert!(actions.contains(&Destination) && !actions.contains(&Preview));
}

#[test]
fn queue_removal_repeats_the_exact_subject_translated_field_and_value_pair() {
    let mut s = state();
    s.studio.page = Page::Queue;
    s.staged.push(Draft {
        name_at_stage: "Twin".into(),
        edit: Edit { kind: Athlete, id: 1081, key: "stat.last_hit".into(), before: json!(57), after: json!(60) },
        section: Section::Stats,
        team: Some(34),
    });
    for l in Locale::ALL {
        s.locale = l;
        for scale in [0.53, 0.67, 0.72, 1.0] {
            s.studio.confirm = None;
            let row = panel_text(&s, scale);
            for key in ["ws_record", "ws_section", "ws_field", "field.stat.last_hit"] {
                assert!(row.iter().any(|v| v == l.text(key)), "{key}");
            }
            s.studio.confirm = Some(Question::Remove(0));
            let dialog = panel_text(&s, scale);
            assert!(dialog.iter().any(|v| v.contains("#1081") && v.contains(l.text("players"))));
            assert!(!dialog.iter().any(|v| v.contains("stat.last_hit")));
            for key in ["field.stat.last_hit", "ws_remove_title", "ws_remove_note"] {
                assert!(dialog.iter().any(|v| v == l.text(key)), "{key}");
            }
            assert!(dialog.iter().any(|v| v == "57") && dialog.iter().any(|v| v == "60"));
        }
        assert_eq!(render(&s), vec![Cancel, Confirm]);
        assert_eq!(s.staged.len(), 1);
    }
}

#[test]
fn champion_keys_share_the_same_label_in_the_queue_and_removal_dialog() {
    let mut s = state();
    s.studio.page = Page::Queue;
    s.staged.push(Draft {
        name_at_stage: "Twin".into(),
        edit: Edit { kind: Athlete, id: 0, key: "mastery.Ice Mage".into(), before: json!(857), after: json!(900) },
        section: Section::Mastery,
        team: None,
    });
    for confirmation in [None, Some(Question::Remove(0))] {
        s.studio.confirm = confirmation;
        let labels = panel_text(&s, 0.67);
        assert!(labels.iter().any(|v| v == "Ice Mage"));
        assert!(!labels.iter().any(|v| v.contains("mastery.")));
    }
}

fn p43_salary() -> State {
    let mut s = state();
    let key = "contract.weekly_salary";
    let before = json!(8497930.075718243);
    s.staged.push(Draft {
        name_at_stage: "Twin".into(),
        edit: Edit { kind: Athlete, id: 1081, key: key.into(), before: before.clone(), after: json!(8497930.081) },
        section: Section::Contracts, team: Some(7),
    });
    s.studio.page = Page::Fields;
    s.browse.section_index = s.sections().iter().position(|v| *v == Section::Contracts).unwrap();
    s.browse.detail = Some(RecordDetail {
        summary: subject(Athlete, 1081), communication: None, retirement_year: None,
        fields: vec![Field { section: Section::Contracts, key: key.into(), label: format!("field.{key}"),
            value: before, editable: true, min: Some(0), max: None }],
    });
    s
}

#[test]
fn p43_tiny_wage_delta_survives_every_draft_surface() {
    let mut s = p43_salary();
    for l in Locale::ALL {
        s.locale = l;
        for scale in [0.53, 0.67, 0.72, 1.0] {
            for (page, dialog) in [(Page::Fields, None), (Page::Queue, None), (Page::Queue, Some(Question::Remove(0)))] {
                s.studio.page = page;
                s.studio.confirm = dialog;
                let text = panel_text(&s, scale).join(" ");
                for value in ["8497930.075718243", "8497930.081"] {
                    assert!(text.contains(value), "{value} missing at {scale} in {text}");
                }
            }
        }
    }
}

#[test]
fn p43_lineup_review_never_prefixes_the_club_with_a_player_id() {
    for kind in [PreviewKind::Release, PreviewKind::Transfer] {
        let mut s = p43_salary();
        s.transfer_source = Some(subject(Athlete, 1081));
        s.review = Some(Review {
            kind, token: 23, page: 0, pages: 1, acknowledged: false, total: 2, affected: 2,
            changes: vec![
                Change { name: "Twin".into(), label: "release_contract".into(), before: json!("Comets"), after: json!("FreeAgent") },
                Change { name: "#7 Comets".into(), label: "release_lineup".into(), before: json!("Twin"), after: json!(null) },
            ],
        });
        for scale in [0.53, 0.67, 0.72, 1.0] {
            let labels = panel_text(&s, scale);
            assert!(labels.iter().any(|v| v == "#1081  Twin"));
            assert!(labels.iter().any(|v| v == "#7 Comets"));
        }
        let actions = render(&s);
        assert!(!actions.contains(&Apply) && actions.contains(&Ack));
    }
}

#[test]
fn p43_shortcut_reminder_never_replaces_an_error() {
    let mut s = p43_salary();
    s.browse.active_field = Some("contract.weekly_salary".into());
    for locale in Locale::ALL {
        s.locale = locale;
        s.status("ready");
        let hint = locale.text("input_save_hint");
        assert!(panel_text(&s, 0.67).iter().any(|t| t == hint));
        s.status("error");
        s.status_message = "Keep this diagnostic".into();
        let labels = panel_text(&s, 0.67);
        assert!(labels.iter().any(|t| t == "Keep this diagnostic"));
        assert!(!labels.iter().any(|t| t == hint));
    }
}

#[test]
fn p49_rail_uses_native_destinations_and_isolates_confirmation() {
    let mut s = state();
    for lang in Locale::ALL {
        s.locale=lang;
        for page in [Page::Home, Page::Queue, Page::Graphics, Page::Move] {
            s.studio.page=page;
            let mut u=Ui::new(0.67);
            s.studio_panel(&mut u);
            let index=u.rects.iter().position(|r|*r==[260,14,187,46]).unwrap();
            assert_eq!(u.buttons[index].1,W(Dashboard));
            assert!(u.buttons.iter().any(|(_,a)|*a==W(ResumeScout)));
            assert!(!u.buttons.iter().any(|(_,a)|matches!(a,W(Apply|Schedule|ClubPage))));
            assert!(!u.labels.iter().any(|(_,v)|v.starts_with("p49_")));
            // An empty queue must not offer a destructive confirmation, even
            // when a stale modal is injected on another page. Valid batches
            // retain the isolated Cancel and Confirm actions.
            s.studio.confirm=Some(Question::Clear);
            assert_eq!(render(&s),vec![Cancel]);
            s.studio.confirm=Some(Question::Undo);
            assert_eq!(render(&s),vec![Cancel,Confirm]);
            s.studio.confirm=None;
        }
    }
}

#[test]
fn p49_partial_graphics_restore_never_assumes_a_resolution() {
    let mut s=state();
    s.studio.page=Page::Graphics;
    let mut preset=display_fixture(PresetState::On);
    preset.changes.retain(|c|c.field != PresetField::Width && c.field != PresetField::Height);
    s.performance=Some(preset);
    for phase in [false,true] {
        s.performance_review=phase;
        assert!(panel_text(&s,0.67).iter().any(|s|s=="— × —"));
        if phase {assert_eq!(render(&s),vec![Cancel,Schedule]);}
    }
}

fn p50_queue(n: usize) -> State {
    let mut s = state();
    s.studio.page = Page::Queue;
    for i in 0..n {
        s.staged.push(Draft {
            name_at_stage: "Đặng · 이름이매우긴선수 · 選手の長い名前 · Twin".repeat(3),
            edit: Edit {
                kind: [Athlete, Staff, Team][i % 3],
                id: 1081,
                key: format!("mastery.Test {i}"),
                before: json!(33),
                after: json!(55),
            },
            section: Section::Mastery,
            team: Some(0),
        });
    }
    s
}

#[test]
fn p50_shared_ids_long_names_and_every_queue_page_keep_the_right_targets() {
    let mut s = p50_queue(21);
    assert_eq!(s.queue_counts(), [1, 1, 1]);
    for l in Locale::ALL {
        s.locale = l;
        for (page, first, last) in [(0, 0, 10), (1, 10, 20), (2, 20, 21)] {
            s.studio.queue_page = page;
            let buttons = render(&s);
            assert!(!buttons
                .iter()
                .any(|x| matches!(x, Preview | Apply | Confirm)));
            for i in 0..21 {
                assert_eq!(buttons.contains(&Load(i)), (first..last).contains(&i));
                assert_eq!(
                    buttons.contains(&Ask(Question::Remove(i))),
                    (first..last).contains(&i)
                );
            }
            for scale in [0.53, 0.67, 0.72, 1.0] {
                let labels = panel_text(&s, scale);
                for key in [
                    "players",
                    "staff",
                    "teams",
                    "ws_record",
                    "ws_section",
                    "ws_field",
                    "ws_value_pair",
                    "q_guide",
                ] {
                    assert!(labels.iter().any(|v| v == l.text(key)), "{l:?} {key}");
                }
                for key in ["#1081", "33", "55"] {
                    assert_eq!(
                        labels.iter().filter(|v| v.as_str() == key).count(),
                        last - first
                    );
                }
                assert!(labels
                    .iter()
                    .any(|x| x.starts_with("Đặng") && x.ends_with('…')));
            }
        }
    }
}

#[test]
fn p50_changed_reordered_and_replayed_confirmations_never_remove_another_draft() {
    for q in [Question::Clear, Question::Remove(0)] {
        for operation in 0..5 {
            let mut s = p50_queue(3);
            s.ask_studio(q);
            assert_eq!(render(&s), [Cancel, Confirm]);
            match operation {
                0 => s.staged.swap(0, 1),
                1 => s.staged[0].edit.after = json!(77),
                2 => s.staged[0].edit.id = 1082,
                3 => s.staged[0].team = None,
                _ => s.studio.page = Page::Home,
            }
            assert_eq!(render(&s), vec![Cancel]);
            assert!(!s.commit_queue_removal(q));
            assert_eq!(s.staged.len(), 3);
        }
    }
    let mut s = p50_queue(11);
    s.ask_studio(Question::Remove(10));
    assert!(s.studio.confirm.is_none());
    s.studio.queue_page = 1;
    s.ask_studio(Question::Remove(10));
    assert!(!s.commit_queue_removal(Question::Clear));
    assert_eq!(s.staged.len(), 11);
    s.ask_studio(Question::Remove(10));
    assert!(s.commit_queue_removal(Question::Remove(10)));
    assert_eq!(s.studio.queue_page, 0);
    assert!(!s.commit_queue_removal(Question::Remove(10)));
    assert_eq!(s.staged.len(), 10);
    s.ask_studio(Question::Clear);
    assert!(s.commit_queue_removal(Question::Clear));
    assert!(s.staged.is_empty());
}

#[test]
fn p50_clear_confirmation_counts_records_and_drafts_separately() {
    let mut s = p50_queue(13);
    s.ask_studio(Question::Clear);
    for lang in Locale::ALL {
        s.locale = lang;
        assert_eq!(render(&s), vec![Cancel, Confirm]);
        for z in [0.53, 0.67, 0.72, 1.0] {
            let labels = panel_text(&s, z);
            assert!(labels.contains(&format!("{}  ·  13", lang.text("q_items"))));
            assert!(labels.contains(&format!("{}  ·  3", lang.text("reviewed_records"))));
            for key in ["q_clear_all", "q_clear_note"] {
                assert!(labels.iter().any(|v| v == lang.text(key)), "{lang:?} {key}");
            }
        }
    }
}

#[test]
fn p50_preview_distinguishes_a_staged_scope_from_unrelated_drafts() {
    let mut s = p50_queue(3);
    s.reviewed_drafts
        .insert((Athlete, 1081, "mastery.Test 0".into()));
    s.review = Some(Review {
        kind: PreviewKind::Staged,
        acknowledged: false,
        page: 0,
        pages: 1,
        total: 1,
        affected: 1,
        token: 9,
        changes: vec![Change {
            name: "#1081 Twin".into(),
            label: "M".into(),
            before: json!(33),
            after: json!(55),
        }],
    });
    for lang in Locale::ALL {
        s.locale = lang;
        assert_eq!(render(&s), vec![Cancel, Apply]);
        for scale in [0.53, 0.67, 0.72, 1.0] {
            let values = panel_text(&s, scale);
            assert!(values.contains(&format!("{}  ·  2", lang.text("q_remaining"))));
            assert!(values.iter().any(|k| k == lang.text("q_untouched")));
        }
    }
    s.review.as_mut().unwrap().kind = PreviewKind::Release;
    assert!(!render(&s).contains(&Apply));
    assert!(!panel_text(&s, 1.)
        .iter()
        .any(|v| v.contains(s.locale.text("q_remaining"))));
}
