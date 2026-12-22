use super::*;
use crate::protocol::{Reply, WriteKind};

fn preview(editor: &mut EditorState, ctx: &mut StableServerCtx<'_>, ids: Vec<usize>) -> u64 {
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
        page: 0,
        changes,
        ..
    } = response
    else {
        panic!()
    };
    assert!(changes[0].name.starts_with("#1 "));
    token
}

#[test]
fn original_max_all_requires_every_page_and_a_separate_confirmation() {
    let mut fixture = Fixture::with_full_attributes();
    let original = fixture.athletes.clone();
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        for (visit, ack) in [(false, false), (false, true), (true, false)] {
            let token = preview(&mut editor, ctx, vec![1, 2]);
            if visit {
                editor
                    .handle(ctx, Request::PreviewPage { token, page: 1 })
                    .unwrap();
            }
            let request = if ack {
                Request::ConfirmReview { token }
            } else {
                Request::Apply { token }
            };
            assert_eq!(
                editor.handle(ctx, request).unwrap_err(),
                "review_incomplete"
            );
            assert_eq!(
                editor
                    .handle(ctx, Request::ConfirmReview { token })
                    .unwrap_err(),
                "preview_expired"
            );
        }
    });
    assert_eq!(fixture.write_attempts, 0);
    assert_eq!(original, fixture.athletes);
    fixture.with_context(|ctx| {
        let token = preview(&mut editor, ctx, vec![1, 2]);
        let last = editor
            .handle(ctx, Request::PreviewPage { token, page: 1 })
            .unwrap();
        assert!(
            matches!(last, Response::Preview { page:1,pages:2,total:24,changes,.. }
            if changes.len()==8 && changes.iter().all(|row|row.name.starts_with("#2 ")))
        );
        let reply = editor.reply(ctx, Request::ConfirmReview { token }, None, 457);
        let wire = serde_json::to_vec(&reply).unwrap();
        let Reply {
            serial,
            response,
            report,
        } = serde_json::from_slice(&wire).unwrap();
        assert_eq!(serial, 457);
        assert!(matches!(response, Response::Applied { count: 24 }));
        let report = report.unwrap();
        assert_eq!((report.affected, report.subject), (2, None));
        assert_eq!(report.kind, WriteKind::Edit);
        assert_eq!(report.first.unwrap().after, 100);
        let repeated = editor.reply(ctx, Request::ConfirmReview { token }, None, 458);
        assert!(matches!(repeated.response, Response::Error(_)) && repeated.report.is_none());
        let undo = editor.reply(ctx, Request::Undo, None, 459);
        assert!(matches!(undo.response, Response::Applied { count: 24 }));
        assert_eq!(undo.report.unwrap().kind, WriteKind::Undo);
    });
    assert_eq!(original, fixture.athletes);
}

#[test]
fn original_review_cannot_skip_wrap_reuse_or_confirm_after_going_back() {
    let mut fixture = Fixture::with_full_attributes();
    fixture.athletes.insert(3, fixture.athletes[&2].clone());
    let mut editor = EditorState::default();
    fixture.with_context(|ctx| {
        let old = preview(&mut editor, ctx, vec![1, 2]);
        let token = preview(&mut editor, ctx, vec![1, 2, 3]);
        assert!(editor
            .handle(
                ctx,
                Request::PreviewPage {
                    token: old,
                    page: 1
                }
            )
            .is_err());
        for page in [0, 2, usize::MAX] {
            assert!(editor
                .handle(ctx, Request::PreviewPage { token, page })
                .is_err());
        }
        for page in [1, 2, 1] {
            editor
                .handle(ctx, Request::PreviewPage { token, page })
                .unwrap();
        }
        assert_eq!(
            editor
                .handle(ctx, Request::ConfirmReview { token })
                .unwrap_err(),
            "review_incomplete"
        );
    });
    assert_eq!(fixture.write_attempts, 0);
}

#[test]
fn one_way_transfer_requires_explicit_consent_and_reports_actual_employer_once() {
    let mut f = transfer_fixture();
    let mut editor = EditorState::default();
    let Response::Preview { token, .. } = paid_preview(&mut f, &mut editor) else {
        panic!()
    };
    f.with_context(|ctx| {
        assert_eq!(
            editor.handle(ctx, Request::Apply { token }).unwrap_err(),
            "review_incomplete"
        );
    });
    assert_eq!(f.write_attempts, 0);
    assert!(f.transfers.is_empty());
    let Response::Preview { token, .. } = paid_preview(&mut f, &mut editor) else {
        panic!()
    };
    f.with_context(|ctx| {
        let r = editor
            .reply(ctx, Request::ConfirmReview { token }, None, 99)
            .report
            .unwrap();
        assert_eq!(r.kind, WriteKind::Transfer);
        assert_eq!(r.subject, Some((RecordKind::Athlete, 1)));
        assert_eq!((r.destination, r.quoted_fee), (Some(8), Some(120_000_000.)));
        assert!(r.employer_checked);
        assert!(editor
            .reply(ctx, Request::ConfirmReview { token }, None, 100)
            .report
            .is_none());
    });
    assert_eq!(f.transfers.len(), 1);
}

#[test]
fn wage_policy_review_spans_pages_and_preserves_intervening_changes() {
    let mut f = Fixture::with_players();
    for id in 3..=20 {
        f.athletes.insert(id, f.athletes[&1].clone());
    }
    let mut e = EditorState::default();
    let token = f.with_context(|ctx| {
        let req = Request::SalaryPreview {
            min: Some(200),
            max: None,
        };
        let token = preview_token(e.handle(ctx, req).unwrap(), 20);
        assert!(e.handle(ctx, Request::ConfirmReview { token }).is_err());
        let token = preview_token(
            e.handle(
                ctx,
                Request::SalaryPreview {
                    min: Some(200),
                    max: None,
                },
            )
            .unwrap(),
            20,
        );
        e.handle(ctx, Request::PreviewPage { token, page: 1 })
            .unwrap();
        token
    });
    f.athletes.get_mut(&19).unwrap()["contract"]["InContract"]["weekly_salary"] = json!(400);
    let before = f.athletes.clone();
    f.with_context(|ctx| {
        let reply = e.reply(ctx, Request::ConfirmReview { token }, None, 74);
        assert!(matches!(reply.response, Response::Error(_)) && reply.report.is_none());
    });
    assert_eq!(f.athletes, before);
}

#[test]
fn explicit_refresh_rescans_the_game_without_waiting_for_index_expiry() {
    let mut f = Fixture::with_full_attributes();
    let mut e = EditorState::default();
    let get = |e: &mut EditorState, f: &mut Fixture, refresh| {
        let browse = Request::Browse {
            kind: RecordKind::Athlete,
            refresh,
            query: "Player".into(),
            page: 0,
            page_size: None,
            filters: Default::default(),
            sort: BrowseSort::Salary,
            selected: vec![1, 2],
        };
        let Response::Browse {
            total,
            hidden_selected,
            ..
        } = f.with_context(|ctx| e.handle(ctx, browse).unwrap())
        else {
            panic!()
        };
        (total, hidden_selected)
    };
    assert_eq!(get(&mut e, &mut f, false), (2, 0));
    f.athletes.get_mut(&1).unwrap()["name"] = json!("Changed");
    assert_eq!(get(&mut e, &mut f, false), (2, 0));
    assert_eq!(get(&mut e, &mut f, true), (1, 1));
}
