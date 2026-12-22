use super::*;
use crate::protocol::Change;
use serde_json::json;
fn desk() -> Desk {
    Desk {
        player: Some(Box::new(Snapshot::default())),
        owner: Some(0),
        offers: false,
        loaded: true,
        fields: ["20".into(), "100".into()],
        scope: 0,
        pools: vec![
            Pool {
                key: "sc_title",
                scope: Some(EditScope::Ids(vec![0, 2])),
            },
            Pool {
                key: "scope_roster",
                scope: Some(EditScope::Roster(0)),
            },
            Pool {
                key: "scope_career",
                scope: None,
            },
        ],
        mode: Mode::Home,
        armed: false,
        visible: false,
    }
}
fn wages() -> Review {
    Review {
        kind: PreviewKind::Wages,
        token: 41,
        page: 0,
        pages: 1,
        total: 1,
        affected: 1,
        acknowledged: false,
        changes: vec![Change {
            name: "#0 Duplicate".into(),
            label: "field.contract.weekly_salary".into(),
            before: json!(10.25),
            after: json!(20.0),
        }],
    }
}
#[test]
fn zero_and_one_sided_limits_remain_distinct_from_empty_or_reversed_ranges() {
    let p = |a: &str, b: &str| limits(&[a.into(), b.into()]);
    assert_eq!(p("0", "").unwrap().min, Some(0));
    assert_eq!(p("", "10").unwrap().min, None);
    assert_eq!(p("001", "1").unwrap().max, Some(1));
    assert!(p("", "1000000000000000").is_some());
    for (a, b) in [
        ("", ""),
        ("10", "9"),
        ("", "-1"),
        ("0.1", ""),
        ("1e6", ""),
        ("0", "1000000000000001"),
    ] {
        assert!(p(a, b).is_none())
    }
}
#[test]
fn wage_review_requires_expected_ids_operation_and_clamped_amount() {
    let mut d = desk();
    d.mode = Mode::Wages(false);
    let mut r = wages();
    assert!(d.valid(&r));
    r.changes[0].name = "#1 Duplicate".into();
    assert!(!d.valid(&r));
    r.changes[0].name = "#2 Duplicate".into();
    r.changes[0].after = json!(20.000001);
    assert!(!d.valid(&r));
    r.changes[0].after = json!(20.0);
    d.mode = Mode::Wages(true);
    assert!(!d.valid(&r));
    r.changes[0].label = "renewal_wage".into();
    assert!(d.valid(&r));
    r.changes.push(r.changes[0].clone());
    r.total = 2;
    r.affected = 2;
    assert!(!d.valid(&r));
}
#[test]
fn only_current_owner_rounds_can_block_in_news() {
    let mut agreement = json!({"FreeAgent":{"requests":[{"team_id":0,"phase":[{"state":"Waiting","is_ask":true,"is_draft":false}]}]}});
    assert_eq!(notice(&agreement, 0), Some("offer_reply_in_news"));
    assert_eq!(notice(&agreement, 1), None);
    agreement["FreeAgent"]["requests"][0]["phase"][0]["state"] = json!("PendingFinalApproval");
    assert_eq!(notice(&agreement, 0), Some("offer_final_approval"));
    agreement["FreeAgent"]["requests"][0]["phase"]
        .as_array_mut()
        .unwrap()
        .push(json!({"state":"Waiting","is_ask":false,"is_draft":false}));
    assert_eq!(notice(&agreement, 0), None);
}
#[test]
fn consent_is_lost_after_suspension_cancel_and_policy_mismatch() {
    let mut s = State {
        market: Some(desk()),
        ..Default::default()
    };
    let d = s.market.as_mut().unwrap();
    d.mode = Mode::Policy(None);
    d.armed = true;
    assert!(!s.market_loaded(
        Some(Policy {
            min: Some(100),
            max: None
        }),
        true
    ));
    s.revoke_market();
    assert!(!s.market_locked());
    assert!(!s.market.as_ref().unwrap().armed);
    assert!(!s.market_loaded(None, true));
    assert_eq!(s.market.as_ref().unwrap().fields, ["20", "100"]);
}
#[test]
fn policy_modal_has_no_input_fields_and_cannot_apply_before_ack() {
    let mut s = State {
        market: Some(desk()),
        ..Default::default()
    };
    for mode in [
        Mode::Policy(None),
        Mode::Policy(Some(Policy {
            min: Some(50),
            max: None,
        })),
        Mode::Undo(1, 3),
    ] {
        for armed in [false, true] {
            let d = s.market.as_mut().unwrap();
            d.mode = mode;
            d.armed = armed;
            let mut u = Ui::new(0.67);
            s.market_panel(&mut u);
            assert!(u.fields.is_empty());
            assert_eq!(u.buttons.iter().any(|(_, k)| *k == M(Apply)), armed);
            assert!(u
                .buttons
                .iter()
                .all(|(_, k)| matches!(k, M(Cancel | Ack | Apply))));
        }
    }
}
#[test]
fn all_market_views_fit_the_layer_with_no_overlapping_actions() {
    let mut s = State {
        market: Some(desk()),
        wage_undo: Some((1, 1)),
        signing_policy: Some(Policy {
            min: Some(0),
            max: Some(1000000000000000),
        }),
        ..Default::default()
    };
    for l in Locale::ALL {
        s.locale = l;
        for scale in [0.67, 0.71, 1.] {
            for page in 0..6 {
                let d = s.market.as_mut().unwrap();
                d.offers = page == 1;
                d.mode = match page {
                    0 | 1 => Mode::Home,
                    2 => Mode::Policy(None),
                    3 => Mode::Undo(1, 3),
                    4 => Mode::Wages(false),
                    _ => Mode::Offer(OfferAction::Accept),
                };
                s.review = if page >= 4 { Some(wages()) } else { None };
                if let Some(r) = s.review.as_mut() {
                    r.changes.resize_with(16, || wages().changes.pop().unwrap());
                    r.page = 1;
                    r.pages = 3;
                }
                let mut u = Ui::new(scale);
                s.market_panel(&mut u);
                assert!(u.buttons.len() <= SLOTS);
                assert_eq!(u.buttons.iter().any(|(_,action)|matches!(action,M(Go(_)))),page==0 && s.market.as_ref().unwrap().loaded);
                if page==0 {assert!(u.rects.contains(&[260,14,187,46]));}
                let rs: Vec<_> = u
                    .rects
                    .iter()
                    .copied()
                    .chain(u.fields.iter().map(|f| f.1))
                    .collect();
                for (i, &[x, y, w, h]) in rs.iter().enumerate() {
                    assert!(x >= 0 && x + w <= 1880 && y >= 0 && y + h <= 1040);
                    for &[a, b, c, e] in &rs[i + 1..] {
                        assert!(x >= a + c || a >= x + w || y >= b + e || b >= y + h)
                    }
                }
                for (_, label) in &u.labels {
                    assert!(!label.starts_with("mk_"));
                    assert!(!label.ends_with('…'), "{l:?} {page} {label}");
                }
            }
        }
    }
}

#[test]
fn market_controls_follow_proposal_rules_with_rounds_drafts_and_cooldowns() {
    let policy = Some(Policy {
        min: Some(150),
        max: None,
    });
    let mut doc = json!({"FreeAgent":{"requests":[{
        "team_id":7,"last_date":"2026-01-02","cooldown_until":"2026-01-05",
        "phase":[{"state":"Waiting","is_ask":false,"is_draft":false,"weekly_salary":20.125}]
    }]}});
    let original = doc.clone();
    let ready = Options::new(&doc, Some(7), policy);
    assert!(ACTIONS.iter().all(|&a| ready.allows(a)));
    assert_eq!(doc, original);
    assert!(!Options::new(&doc, Some(7), None).allows(OfferAction::LimitWage));
    assert_eq!(Options::new(&doc, None, policy).message, "offer_no_club");
    assert_eq!(
        Options::new(&doc, Some(8), policy).message,
        "no_matching_offer"
    );
    doc["FreeAgent"]["requests"][0]["phase"][0]["weekly_salary"] = json!(150.0);
    assert!(!Options::new(&doc, Some(7), policy).allows(OfferAction::LimitWage));
    doc["FreeAgent"]["requests"][0]["phase"][0]["is_draft"] = json!(true);
    let draft = Options::new(&doc, Some(7), policy);
    assert!(!draft.allows(OfferAction::Accept));
    assert!(draft.allows(OfferAction::ClearCooldown));
    assert_eq!(
        Options::new(&json!({}), Some(7), policy).message,
        "unsupported_contract_shape"
    );
}

#[test]
fn market_never_registers_hidden_offer_actions() {
    let mut s = State {
        market: Some(desk()),
        ..Default::default()
    };
    let d = s.market.as_mut().unwrap();
    d.offers = true;
    let p = d.player.as_mut().unwrap();
    p.agreement = json!({"FreeAgent":{"requests":[]}});
    for l in Locale::ALL {
        s.locale = l;
        for scale in [0.53, 0.67, 0.72, 1.] {
            let mut u = Ui::new(scale);
            s.market_panel(&mut u);
            assert!(!u.buttons.iter().any(|(_, cmd)| matches!(cmd, M(Offer(_)))));
            assert!(u
                .labels
                .iter()
                .any(|(_, v)| v == l.text("no_matching_offer")));
        }
    }
}

#[test]
fn p49_all_five_salary_scopes_share_the_bounds_but_never_the_approval() {
    let mut s=State{market:Some(desk()),..Default::default()};
    let d=s.market.as_mut().unwrap();
    for _ in 0..2 {
        d.pools.insert(0,Pool{key:"scope_roster",scope:Some(EditScope::Roster(7))});
    }
    for lang in Locale::ALL{
        s.locale=lang;
        for index in 0..5{
            s.market.as_mut().unwrap().scope=index;
            let mut u=Ui::new(0.67);
            s.market_panel(&mut u);
            let has=|x|u.buttons.iter().any(|(_,a)|*a==M(x));
            assert!((0..5).all(|idx|has(Scope(idx))));
            assert!(has(Wages(false)) && has(Wages(true)) && has(PolicyChange(false)));
            assert!(!has(Apply) && !has(PolicyChange(true)));
            assert_eq!(u.fields.len(),2);
            for (n,[x,y,w,h]) in u.rects.iter().copied().enumerate(){
                for [a,b,c,d] in u.rects[n+1..].iter().copied(){
                    assert!(x>=a+c || y>=b+d || a>=x+w || b>=y+h);
                }
            }
        }
    }
}
