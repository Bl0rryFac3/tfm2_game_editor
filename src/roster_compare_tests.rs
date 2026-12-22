use super::*;
use crate::protocol::Request;

fn sample(count: usize) -> Box<Snapshot> {
    let mut d = Snapshot {
        id: 10,
        team_id: Some(7),
        avatar: Some([4, 6, 1, 3, 0, 1]),
        ..Snapshot::default()
    };
    d.members = (0..count)
        .map(|i| Member {
            id: 10 + i * 2,
            name: if i == 1 || i == 2 {
                "Twin".into()
            } else {
                format!("Player {i}")
            },
            skills: [Some((30 + i % 70) as u8); 12],
            roles: [Some(50); 5],
        })
        .collect();
    d.champs = (0..81)
        .map(|n| Mastery {
            key: format!("m_{n}"),
            value: 123,
            sets: Some(0), floor: Some(80),
        })
        .collect();
    Box::new(d)
}
fn view(count: usize) -> View {
    let mut v = View::default();
    v.load(sample(count), None);
    v
}
fn local(v: &mut View, steps: &[Input]) {
    for &key in steps {
        assert_eq!(v.handle(key), None, "{key:?} must stay local");
    }
}

#[test]
fn nonadjacent_picks_preserve_order_limit_and_duplicates_by_name() {
    let mut v = view(12);
    local(&mut v, &[Input::Tab(3), Input::Pick(10), Input::Pick(50)]);
    assert!(v.peers.picks.is_empty());
    local(
        &mut v,
        &[
            Input::Pick(28),
            Input::Pick(14),
            Input::Pick(12),
            Input::Pick(16),
        ],
    );
    assert_eq!(v.peers.picks, [28, 14, 12]);
    local(&mut v, &[Input::Pick(14), Input::Pick(16)]);
    assert_eq!(v.peers.picks, [28, 12, 16]);
    local(&mut v, &[Input::ClearPeers, Input::Profile, Input::Tab(3)]);
    assert!(v.peers.picks.is_empty());
}
#[test]
fn references_are_explicit_and_return_to_the_correct_chart() {
    for tab in 0..3 {
        let mut v = view(12);
        local(
            &mut v,
            &[Input::Tab(tab), Input::Compare(true), Input::Tab(3)],
        );
        assert_eq!(v.peers.picks, [12]);
        local(
            &mut v,
            &[
                Input::Pick(20),
                Input::Overlay(Some(10)),
                Input::Overlay(Some(22)),
            ],
        );
        assert_eq!(v.tab, 3);
        local(&mut v, &[Input::Overlay(Some(20))]);
        assert_eq!((v.tab, v.compare), (tab, Some(20)));
        local(&mut v, &[Input::Tab(3), Input::Overlay(None)]);
        assert_eq!((v.tab, v.compare), (tab, None));
        assert_eq!(v.peers.picks, [12, 20]);
    }
}
#[test]
fn refresh_handles_reordering_departure_and_transfer() {
    let mut v = view(33);
    local(
        &mut v,
        &[
            Input::Tab(3),
            Input::Pick(26),
            Input::PeerPage(true),
            Input::Pick(38),
            Input::Overlay(Some(38)),
            Input::Tab(3),
        ],
    );
    let mut next = sample(33);
    next.members.reverse();
    v.load(next, None);
    assert_eq!(v.peers.picks, [26, 38]);
    v.load(sample(10), None);
    assert_eq!(v.peers.picks, [26]);
    assert_eq!(v.peers.page, 0);
    assert_eq!(v.compare, None);
    let mut same_player = sample(10);
    same_player.team_id = Some(91);
    v.load(same_player, None);
    assert!(v.peers.picks.is_empty());
    local(&mut v, &[Input::Pick(14)]);
    let mut other = sample(10);
    other.team_id = Some(91);
    other.id = 12;
    v.load(other, None);
    assert!(v.peers.picks.is_empty());
}
#[test]
fn rail_and_picker_page_independently_for_128_members() {
    let mut v = view(128);
    local(
        &mut v,
        &[
            Input::RailPage(false),
            Input::Tab(3),
            Input::PeerPage(false),
        ],
    );
    assert_eq!((v.rail_page, v.peers.page), (10, 11));
    let data = v.data.as_ref().unwrap();
    let mut u = Ui::new(1.);
    v.frame(&mut u, Locale::English, data, 0);
    v.compare_table(&mut u, Locale::English, data, 0);
    assert!(u.buttons.iter().any(|b| b.1 == Input::Pick(264)));
    assert!(!u.buttons.iter().any(|b| matches!(b.1, Input::Player(_))));
    v.handle(Input::Profile);
    let mut rail = Ui::new(1.);
    v.frame(&mut rail, Locale::English, v.data.as_ref().unwrap(), 0);
    assert!(rail.buttons.iter().any(|b| b.1 == Input::Player(264)));
    v.handle(Input::Tab(3));
    local(
        &mut v,
        &[
            Input::Pick(264),
            Input::PeerPage(true),
            Input::RailPage(true),
            Input::Pick(12),
        ],
    );
    assert_eq!((v.rail_page, v.peers.page), (0, 0));
    assert_eq!(v.peers.picks, [264, 12]);
    assert_eq!(v.data.as_ref().unwrap().id, 10);
}
#[test]
fn draft_comparison_preserves_exact_owner_and_uses_whole_squad_once() {
    let mut v = view(4);
    local(
        &mut v,
        &[
            Input::Edit,
            Input::Step(0, true),
            Input::Tab(3),
            Input::Pick(14),
            Input::Pick(16),
            Input::Player(14),
            Input::RailPage(true),
            Input::Refresh,
            Input::Page(false),
        ],
    );
    let data = v.data.as_ref().unwrap();
    let projected = v.draft.as_ref().unwrap().project(data, 0);
    assert_eq!(data.members[0].skills[0], Some(30));
    let mut u = Ui::new(1.);
    v.compare_table(&mut u, Locale::English, &projected, 0);
    for expected in ["30 → 31", "31.8", "Team avg · draft"] {
        assert!(u.labels.iter().any(|x| x.1 == expected), "{expected}");
    }
    local(
        &mut v,
        &[
            Input::Overlay(Some(16)),
            Input::Original,
            Input::Compare(true),
        ],
    );
    assert!(!v.show_original);
    let Some(Request::DraftPreview { drafts }) = v.preview() else {
        panic!()
    };
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].0.id, 10);
    assert_eq!(drafts[0].0.after, 31);
}
#[test]
fn simple_average_matches_range_statistics_without_sorting() {
    for n in 0..=128 {
        let values: Vec<_> = (0..n)
            .map(|i| {
                if i % 5 == 0 {
                    None
                } else {
                    Some((i * 7 % 101) as u8)
                }
            })
            .collect();
        assert_eq!(
            mean(values.iter().copied()),
            stats(values.iter().copied()).map(|a| a[1])
        );
    }
    assert_eq!(mean([None, Some(0)].into_iter()), None);
    assert_eq!(mean([None, Some(100), Some(0)].into_iter()), Some(50.));
}
#[test]
fn solo_original_is_independent_of_the_reference() {
    let mut v = view(1);
    local(
        &mut v,
        &[Input::Edit, Input::Original, Input::Tab(3), Input::Pick(10)],
    );
    assert_ne!(v.tab, 3);
    assert!(v.show_original);
    let data = v.data.as_ref().unwrap();
    let mut u = Ui::new(1.);
    v.profile(&mut u, Locale::English, data, &data.members[0]);
    assert!(u.labels.iter().any(|x| x.1 == "Original"));
    assert!(!u
        .buttons
        .iter()
        .any(|x| matches!(x.1, Input::Compare(_) | Input::Tab(3))));
    local(&mut v, &[Input::Discard, Input::Edit]);
    assert!(!v.show_original);
}
#[test]
fn tracker_pages_wrap_both_directions_without_repinning() {
    let mut v = view(2);
    local(
        &mut v,
        &[Input::Tab(4), Input::Pin, Input::TrackerPage(false)],
    );
    assert_eq!(v.page, 8);
    local(&mut v, &[Input::TrackerPage(true)]);
    assert_eq!(v.page, 0);
    assert_eq!(v.mark.as_ref().unwrap().rows.len(), 81);
    v.load(sample(1), None);
    v.data.as_mut().unwrap().champs.clear();
    local(&mut v, &[Input::TrackerPage(false)]);
    assert_eq!(v.page, 0);
}

fn hit_rectangles(u: &Ui) {
    assert!(u.buttons.len() <= SLOTS);
    let mut seen = vec![];
    for (rect, key) in &u.buttons {
        let nums: Vec<i32> = rect
            .split(';')
            .filter_map(|p| p.split_once(':'))
            .map(|(_, n)| n.trim_end_matches("px").parse::<i32>().unwrap())
            .collect();
        let [x, y, w, h]: [i32; 4] = nums.try_into().unwrap();
        assert!(
            x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= u.px(1880) && y + h <= u.px(1040),
            "{key:?}"
        );
        for &(a, b, right, bottom, other) in &seen {
            assert!(
                x >= right || x + w <= a || y >= bottom || y + h <= b,
                "{key:?} overlaps {other:?}"
            );
        }
        seen.push((x, y, x + w, y + h, *key));
    }
}

#[test]
fn responsive_controls_and_localized_headers_do_not_collide() {
    for l in Locale::ALL {
        let mut v = view(128);
        for (idx, m) in v.data.as_mut().unwrap().members.iter_mut().enumerate() {
            m.name = format!("{idx}김선수名前の長い選手名ベトナム語WMWMWM");
        }
        for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.), (1024., 600.)] {
            for draft in [false, true] {
                if draft {
                    v.handle(Input::Edit);
                }
                local(&mut v, &[Input::Tab(3), Input::ClearPeers]);
                for count in 0..=3 {
                    if count > 0 {
                        v.handle(Input::Pick(10 + 2 * count));
                    }
                    let d = v.data.as_ref().unwrap();
                    let mut u = Ui::new(View::scaling(w, h));
                    v.frame(&mut u, l, d, 0);
                    v.compare_table(&mut u, l, d, 0);
                    hit_rectangles(&u);
                    for k in [
                        "rv_overlay_hint",
                        "rv_clear_peers",
                        if count == 3 {
                            "rv_replace_peer"
                        } else {
                            "rv_pick_peers"
                        },
                    ] {
                        assert!(u.labels.iter().any(|x| x.1 == l.text(k)), "{l:?} {k} {w}");
                    }
                    assert_eq!(
                        u.buttons
                            .iter()
                            .filter(|b| matches!(b.1, Input::Overlay(Some(_))))
                            .count(),
                        count
                    );
                    assert!(!u.labels.iter().any(|x| x.1.starts_with("rv_")));
                }
                v.handle(Input::Profile);
                if draft {
                    v.handle(Input::Discard);
                }
            }
        }
    }
}

#[test]
fn compact_radar_has_bounded_cost_and_actionable_cards_only_outside_edits() {
    let mut v = view(12);
    for mode in 0..=2 {
        v.handle(Input::Tab(mode));
        for editing in [false, true] {
            if editing {
                v.handle(Input::Edit);
            }
            let d = v.data.as_ref().unwrap();
            let mut u = Ui::new(1.);
            v.frame(&mut u, Locale::English, d, 0);
            v.profile(&mut u, Locale::English, d, &d.members[0]);
            hit_rectangles(&u);
            assert!(
                u.id + u.labels.len() < 1700,
                "{} nodes",
                u.id + u.labels.len()
            );
            assert_eq!(u.buttons.iter().any(|x| x.1 == Input::Original), editing);
            assert_eq!(u.buttons.iter().any(|x| x.1 == Input::Tab(5)), !editing);
            assert_eq!(u.buttons.iter().any(|x| x.1 == Input::Tab(4)), !editing);
            if editing {
                v.handle(Input::Discard);
            }
        }
    }
}

#[test]
fn label_width_respects_full_width_text_and_numeric_suffixes() {
    for name in [
        "金選手田中太郎の選手名",
        "선수명이아주긴사람입니다",
        "WWWWWWWWWWWWWWW",
        "Đặng Trần Việt Nam",
    ] {
        let (title, size) = fit_text(name, 101, 18, 15);
        assert_eq!(size, 15);
        assert!(title.ends_with('…'));
        assert!(name.starts_with(title.trim_end_matches('…')));
    }
    assert_eq!(fit_text("0 → 100", 114, 20, 15).0, "0 → 100");
}

#[test]
fn original_portrait_uses_appearance_or_safe_initials() {
    let mut d = sample(1);
    for hair in 0..=4 {
        d.avatar = Some([hair, 255, 1, 255, 3, 1]);
        let mut u = Ui::new(0.67);
        u.portrait(&d, &d.members[0]);
        assert!(u.id < 130);
        assert!(u.images.is_empty());
    }
    d.avatar = None;
    let mut u = Ui::new(1.);
    u.portrait(&d, &d.members[0]);
    assert_eq!(u.labels[0].1, "Pl");
}

#[test]
fn comparison_rejects_hidden_numeric_controls_even_if_called_directly() {
    let mut v = view(12);
    local(&mut v, &[Input::Edit, Input::Step(2, false), Input::Tab(3)]);
    local(
        &mut v,
        &[
            Input::Select(7),
            Input::StepMax,
            Input::Step(2, true),
            Input::Erase,
            Input::Restore,
            Input::Digit(0),
        ],
    );
    let Some(Request::DraftPreview { drafts }) = v.preview() else {
        panic!()
    };
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].0.after, 29);
}

#[test]
fn matching_handles_show_ids_and_removing_the_overlay_restores_the_mean() {
    let mut v = view(5);
    local(&mut v, &[Input::Tab(3), Input::Pick(12), Input::Pick(14)]);
    let d = v.data.as_ref().unwrap();
    let mut u = Ui::new(1.);
    v.compare_table(&mut u, Locale::English, d, 0);
    for name in ["#12  Twin", "#14  Twin"] {
        assert!(u.labels.iter().any(|x| x.1.contains(name)));
    }
    local(
        &mut v,
        &[Input::Overlay(Some(14)), Input::Tab(3), Input::Pick(14)],
    );
    assert_eq!(v.compare, None);
    local(
        &mut v,
        &[Input::Overlay(Some(12)), Input::Tab(3), Input::ClearPeers],
    );
    assert_eq!(v.compare, None);
    assert!(v.peers.picks.is_empty());
}

// Release regression cases. Vary the position of the active player as well
// as the page length. Choosing a reference must never become a player edit.
#[test]
fn picker_visits_every_other_id_once_at_page_boundaries() {
    for count in [2, 11, 12, 13, 22, 23, 24, 25, 64, 127, 128] {
        for mine in [0, count / 2, count - 1] {
            let mut v = View::default();
            let mut data = sample(count);
            data.id = data.members[mine].id;
            let expected: Vec<_> = data
                .members
                .iter()
                .filter(|m| m.id != data.id)
                .map(|m| m.id)
                .collect();
            v.load(data, None);
            local(&mut v, &[Input::Tab(3)]);
            let mut visited = Vec::new();
            for _ in 0..expected.len().div_ceil(11) {
                let mut u = Ui::new(View::scaling(1280., 720.));
                v.draw_picker(&mut u, Locale::English, v.data.as_ref().unwrap());
                hit_rectangles(&u);
                for (_, k) in u.buttons {
                    if let Input::Pick(id) = k {
                        visited.push(id);
                    }
                }
                local(&mut v, &[Input::PeerPage(true)]);
            }
            assert_eq!(visited, expected);
            assert_eq!(v.peers.page, 0);
        }
    }
}

#[test]
fn comparison_preserves_zero_and_maximum_for_nonfirst_draft_owner() {
    let mut v = View::default();
    let mut d = sample(13);
    d.id = d.members[11].id;
    let owner = d.id;
    v.load(d, None);
    local(
        &mut v,
        &[
            Input::Edit,
            Input::Select(0),
            Input::Digit(0),
            Input::Select(1),
            Input::StepMax,
        ],
    );
    for _ in 0..4 {
        local(
            &mut v,
            &[
                Input::Tab(3),
                Input::ClearPeers,
                Input::Pick(10),
                Input::Pick(12),
                Input::Pick(14),
                Input::Pick(16),
                Input::Player(12),
                Input::Overlay(Some(14)),
                Input::Original,
            ],
        );
        let Some(Request::DraftPreview { drafts }) = v.preview() else {
            panic!()
        };
        assert_eq!(drafts.len(), 2);
        for (n, (edit, team)) in drafts.iter().enumerate() {
            assert_eq!((edit.id, *team), (owner, Some(7)));
            assert_eq!(edit.before, 41);
            assert_eq!(edit.after, [0, 100][n]);
        }
    }
    local(&mut v, &[Input::Tab(3), Input::Discard]);
    assert!(v.preview().is_none());
    assert_eq!(v.data.as_ref().unwrap().members[11].skills, [Some(41); 12]);
}

#[test]
fn last_teammate_leaving_clears_picker_and_blocks_stale_reference() {
    let mut v = view(2);
    local(
        &mut v,
        &[
            Input::Tab(3),
            Input::Pick(12),
            Input::Overlay(Some(12)),
            Input::Tab(3),
        ],
    );
    v.load(sample(1), None);
    local(
        &mut v,
        &[Input::Tab(3), Input::Pick(12), Input::Overlay(Some(12))],
    );
    assert_eq!(v.tab, 0);
    assert!(v.peers.picks.is_empty());
    assert_eq!(v.compare, None);
    v.load(sample(2), None);
    local(&mut v, &[Input::Tab(3), Input::Overlay(Some(12))]);
    assert_eq!(v.tab, 3);
    assert!(v.peers.picks.is_empty());
}

#[test]
fn active_help_keeps_all_routes_unobstructed_at_live_scales() {
    for l in Locale::ALL {
        let mut v = view(128);
        for tab in 0..6 {
            v.handle(Input::Tab(tab));
            v.focus = Some(Input::Tab(2));
            for (w, h) in [(1280., 720.), (1366., 768.), (1920., 1080.), (1024., 600.)] {
                let d = v.data.as_ref().unwrap();
                let mut u = Ui::new(View::scaling(w, h));
                v.frame(&mut u, l, d, 0);
                match tab {
                    3 => v.compare_table(&mut u, l, d, 0),
                    4 => v.mastery(&mut u, l, d),
                    5 => v.contract_panel(&mut u, l, d),
                    _ => v.profile(&mut u, l, d, &d.members[0]),
                }
                v.add_tip_controls(&mut u);
                hit_rectangles(&u);
                assert_eq!(u.buttons.len(), u.rects.len());
                assert_eq!(
                    u.buttons
                        .iter()
                        .filter(|b| b.1 == Input::Tips(true))
                        .count(),
                    1
                );
                assert!(u.buttons.iter().any(|b| b.1 == Input::Back));
                assert!(!u.buttons.iter().any(|b| b.1 == Input::Apply));
            }
        }
    }
}

#[test]
fn framed_controls_have_a_physical_pixel_on_every_edge() {
    for scale in [0.53, 0.67, 0.72, 0.875, 1.0] {
        for (x, y, w, h) in [(24, 88, 418, 872), (424, 316, 38, 35), (547, 17, 231, 45)] {
            let mut u = Ui::new(scale);
            u.frame(x, y, w, h, LINE, PANEL, 8);
            let [a, b, c, d] = [x, y, x + w, y + h].map(|v| u.px(v));
            for inset in [0, 1] {
                let expected = format!(
                    "#b{}:color {{x:{}px;y:{}px;width:{}px;height:{}px;",
                    inset + 1,
                    a + inset,
                    b + inset,
                    c - a - 2 * inset,
                    d - b - 2 * inset
                );
                assert!(u.src.contains(&expected), "{expected} at {scale}");
            }
            assert_eq!(u.id, 2);
            assert!(u.buttons.is_empty() && u.rects.is_empty());
        }
    }
}

#[test]
fn a_heading_uses_no_action_and_button_scaling_keeps_native_geometry() {
    for scale in [0.53, 0.67, 0.72, 1.0] {
        let mut u = Ui::new(scale);
        let before=u.id;
        u.heading(125, 68, 380, 56, 27, "Skill Profile");
        assert_eq!(u.id,before,"Plain headings must not draw a stripe");
        assert_eq!(u.labels[0].1, "Skill Profile");
        assert!(u.rects.is_empty());
        u.button(576, 352, 244, 39, "Squad", false, Input::Toggle);
        assert_eq!(u.rects, vec![[576, 352, 244, 39]]);
        assert_eq!(u.buttons.len(), 1);
        assert_eq!(Ui::action_size(244, 39), 20);
        assert_eq!(Ui::action_size(220, 45), 22);
        assert_eq!(Ui::action_size(350, 65), 23);
    }
}

#[test]
fn grouped_tools_and_quick_list_preserve_identity_and_reject_hidden_destinations() {
    let mut v = view(12);
    v.queued = 9;
    let draw = |v: &mut View| {
        let d = v.data.as_ref().unwrap();
        let mut u = Ui::new(1.);
        v.frame(&mut u, Locale::English, d, 0);
        hit_rectangles(&u);
        v.slots = u.buttons.iter().map(|b| b.1).collect();
        u
    };
    let tools = draw(&mut v);
    assert!(tools.labels.iter().any(|(_, text)| text == "9"));
    assert!(v.allows_tool(Tool::Transfers));
    assert!(v.allows_tool(Tool::Graphics));
    assert!(!v.slots.iter().any(|a| matches!(a, Input::Player(_))));
    v.handle(Input::Sidebar(true));
    assert!(!v.allows_tool(Tool::Graphics));
    draw(&mut v);
    assert_eq!(
        v.slots
            .iter()
            .filter(|a| matches!(a, Input::Player(_)))
            .count(),
        12
    );
    v.handle(Input::Sidebar(false));
    draw(&mut v);
    v.handle(Input::Edit);
    assert!(!v.allows_tool(Tool::Queue));
    v.handle(Input::Step(3, true));
    let before = v
        .draft
        .as_ref()
        .unwrap()
        .project(v.data.as_ref().unwrap(), 0)
        .members[0]
        .skills;
    draw(&mut v);
    assert!(!v
        .slots
        .iter()
        .any(|a| matches!(a, Input::Tool(_) | Input::Sidebar(_) | Input::Player(_))));
    for action in [
        Input::Sidebar(true),
        Input::Tool(Tool::Graphics),
        Input::Tool(Tool::Transfers),
    ] {
        assert!(v.handle(action).is_none());
    }
    assert_eq!(
        before,
        v.draft
            .as_ref()
            .unwrap()
            .project(v.data.as_ref().unwrap(), 0)
            .members[0]
            .skills
    );
    assert_eq!(v.data.as_ref().unwrap().id, 10);
}

#[test]
fn single_pick_gap_tracks_proposal_without_retargeting_or_mutating_reference() {
    for l in Locale::ALL {
        for scale in [0.67, 0.72, 1.] {
            let mut v = view(12);
            v.data.as_mut().unwrap().members[1].skills[3] = Some(80);
            local(
                &mut v,
                &[
                    Input::Edit,
                    Input::Step(3, true),
                    Input::Tab(3),
                    Input::Pick(12),
                ],
            );
            let d = v
                .draft
                .as_ref()
                .unwrap()
                .project(v.data.as_ref().unwrap(), 0);
            let mut u = Ui::new(scale);
            v.frame(&mut u, l, &d, 0);
            v.compare_table(&mut u, l, &d, 0);
            hit_rectangles(&u);
            assert!(u.labels.iter().any(|row| row.1 == "-49"));
            assert!(u.labels.iter().any(|row| row.1 == "30 → 31"));
            assert!(u.labels.iter().any(|row| row.1 == l.text("rv_difference")));
            assert_eq!(v.compare, None);
            assert_eq!(v.data.as_ref().unwrap().members[0].skills[3], Some(30));
            let mut wide = Ui::new(scale);
            v.handle(Input::Pick(14));
            v.compare_table(&mut wide, l, &d, 0);
            assert!(!wide
                .labels
                .iter()
                .any(|row| row.1 == l.text("rv_difference")));
            hit_rectangles(&wide);
        }
    }
}

#[test]
fn full_quick_list_retains_native_slot_and_visual_budgets() {
    let mut v = view(12);
    let d = v.data.as_mut().unwrap();
    d.teammate_badges = d
        .members
        .iter()
        .skip(1)
        .map(|m| (m.id, [4, 2, 1, 12, 7, 1]))
        .collect();
    v.handle(Input::Sidebar(true));
    for l in Locale::ALL {
        for tab in 0..3 {
            v.handle(Input::Tab(tab));
            let d = v.data.as_deref().unwrap();
            let mut u = Ui::new(0.67);
            v.frame(&mut u, l, d, 0);
            v.profile(&mut u, l, d, &d.members[0]);
            hit_rectangles(&u);
            assert!(
                u.id + u.labels.len() < 1700,
                "{} nodes",
                u.id + u.labels.len()
            );
            assert!(u.labels.iter().any(|(_, v)| v == l.text("rv_value")));
            assert!(!u.labels.iter().any(|(_, v)| v.contains("rv_")));
        }
    }
}
