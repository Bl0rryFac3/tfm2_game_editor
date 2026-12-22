use super::*;

fn value(l: Locale, n: Option<i64>) -> String {
    n.map(|v| l.format_integer(v)).unwrap_or_else(|| "—".into())
}
pub(in crate::client::roster_view) fn policy_text(l: Locale, p: Option<Policy>) -> String {
    p.map(|p| {
        format!(
            "{}   {}      /      {}   {}",
            l.text("minimum"),
            value(l, p.min),
            l.text("maximum"),
            value(l, p.max)
        )
    })
    .unwrap_or_else(|| l.text("disabled").into())
}
impl State {
    pub(in crate::client) fn draw_market(
        &mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.roster.scale = self.roster.fitted(w, h);
        let mut u = Ui::new(self.roster.scale);
        if self.pending.is_some() {
            u.logo();
            u.panel(400, 400, 1080, 240);
            u.mid(450, 480, 980, 80, 32, MINT, self.locale.text("loading"));
        } else {
            self.market_panel(&mut u);
        }
        self.market.as_mut().unwrap().visible = !u.fields.is_empty();
        self.roster.slots = u.buttons.iter().map(|(_, a)| *a).collect();
        u.mount(ctx, actions, None, false)
    }
    pub(super) fn market_panel(&self, u: &mut Ui) {
        let d = self.market.as_ref().unwrap();
        let l = self.locale;
        let t = |k| l.text(k);
        let wages = self.review.is_none() && d.mode == Mode::Home && d.loaded && !d.offers;
        if wages {
            u.chrome();
            u.tool_rail(l, Port::Page(Tool::Economy), self.staged.len(), |p| {
                if !self.staged.is_empty()
                    || p == Port::Club && self.rail_club().is_none()
                    || p == Port::Page(Tool::Economy)
                {
                    None
                } else {
                    Some(M(Go(p)))
                }
            });
            self.rail_footer(u);
        } else {
            u.logo();
        }
        if let Some(r) = &self.review {
            d.review(u, l, r);
            return;
        }
        if matches!(d.mode, Mode::Policy(_) | Mode::Undo(..)) {
            d.confirm(u, l, self.signing_policy);
            return;
        }
        u.return_to(
            t(if self.scout.originates_here() {
                "sc_title"
            } else {
                "roster_source"
            }),
            M(Back),
        );
        if d.player.is_some() {
            u.section(466, 14, 235, 46, t("economy"), !d.offers, M(Tab(false)));
        } else {
            u.heading(477, 10, 440, 54, 27, t("economy"));
        }
        if d.player.is_some() {
            u.section(725, 17, 233, 44, t("mk_offers"), d.offers, M(Tab(true)));
            u.left(990, 17, 454, 44, 23, MINT, d.player_label());
        }
        u.button(1470, 17, 170, 44, l.native_name(), false, M(Language));
        u.button(1654, 17, 199, 44, t("rv_refresh"), false, M(Reload));
        let offset = if wages { 235 } else { 0 };
        u.panel(25 + offset, 940, 1830 - offset, 96);
        let msg = match self.status_key {
            "error" => self.status_message.as_str(),
            "ready" => t(if d.offers {
                "ct_news"
            } else if wages {
                "input_save_hint"
            } else {
                "mk_help"
            }),
            key => t(key),
        };
        let color = if self.status_key == "ready" && wages {
            GOLD
        } else if matches!(
            self.status_key,
            "ready" | "success" | "signing_policy_saved" | "undo_success"
        ) {
            MINT
        } else {
            GOLD
        };
        u.left(54 + offset, 961, 1444 - offset, 52, 22, color, msg);
        if let Some((_, n)) = self.wage_undo {
            u.button(
                1510,
                960,
                312,
                54,
                format!("{} · {n}", t("undo")),
                false,
                M(Undo),
            )
        }
        if !d.loaded {
            u.mid(120, 376, 1640, 90, 27, GOLD, t("mk_refresh"));
            return;
        }
        if d.offers {
            d.offers_panel(u, l, self.signing_policy);
            return;
        }
        u.panel(260, 96, 1594, 144);
        u.heading(291, 113, 881, 58, 36, t("mk_wages"));
        u.left(291, 171, 883, 45, 21, SOFT, t("mk_help"));
        for (i, k) in ["minimum", "maximum"].into_iter().enumerate() {
            let x = 1203 + 321 * i as i32;
            u.left(x, 106, 294, 42, 19, TEXT, t(k));
            u.scout_field(i, x, 151, 297, 60, &d.fields[i]);
        }
        u.panel(260, 260, 447, 389);
        u.heading(285, 274, 398, 56, 26, t("salary_scope"));
        let step = if d.pools.len() > 4 { 57 } else { 70 };
        for (i, p) in d.pools.iter().enumerate() {
            u.button(
                284,
                342 + i as i32 * step,
                399,
                step - 9,
                p.label(l),
                i == d.scope,
                M(Scope(i)),
            );
        }
        u.panel(728, 260, 1126, 389);
        u.heading(757, 274, 461, 56, 27, t("p49_wage_previews"));
        u.mid(1225, 280, 601, 47, 21, MINT, d.pools[d.scope].label(l));
        for (idx, (label, desc, action)) in [
            ("p49_signed", "p49_signed_help", "mk_preview"),
            ("p49_renew", "p49_renew_help", "preview_renewals"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 344 + idx as i32 * 115;
            u.block(757, y, 1069, 1, LINE, 0);
            u.left(757, y + 8, 630, 47, 22, TEXT, t(label));
            u.left(757, y + 54, 630, 42, 19, SOFT, t(desc));
            if idx == 0 {
                u.primary(1408, y + 25, 418, 59, t(action), M(Wages(false)));
            } else {
                u.button(1408, y + 25, 418, 59, t(action), false, M(Wages(true)));
            }
        }
        if let Some(EditScope::Ids(ids)) = &d.pools[d.scope].scope {
            let mut labels = ids
                .iter()
                .take(6)
                .map(|n| format!("#{n}"))
                .collect::<Vec<_>>()
                .join("   ");
            if ids.len() > 6 {
                labels.push_str(&format!("   +{}", ids.len() - 6));
            }
            u.left(
                757,
                581,
                1063,
                46,
                19,
                SOFT,
                format!("{}   {labels}", t("mk_selected")),
            );
        } else {
            u.left(757, 581, 1063, 46, 19, SOFT, t("p49_wage_no_write"));
        }
        u.panel(260, 668, 1594, 252);
        u.heading(291, 681, 540, 55, 27, t("signing_policy"));
        u.left(
            847,
            685,
            576,
            48,
            20,
            SOFT,
            policy_text(l, self.signing_policy),
        );
        u.mid(1433, 685, 392, 48, 20, GOLD, t("mk_global"));
        u.left(291, 744, 1506, 39, 20, TEXT, t("mk_policy"));
        u.left(291, 783, 1506, 39, 20, SOFT, t("mk_save"));
        u.button(
            291,
            842,
            508,
            55,
            t("save_signing_policy"),
            false,
            M(PolicyChange(false)),
        );
        if self.signing_policy.is_some() {
            u.button(
                819,
                842,
                509,
                55,
                t("clear_signing_policy"),
                false,
                M(PolicyChange(true)),
            );
        } else {
            u.passive(819, 842, 509, 55, t("clear_signing_policy"));
        }
    }
}
impl Desk {
    fn offers_panel(&self, u: &mut Ui, l: Locale, p: Option<Policy>) {
        let t = |k| l.text(k);
        let Some(s) = &self.player else { return };
        let options = Options::new(&s.agreement, self.owner, p);
        u.panel(25, 90, 634, 831);
        u.left(65, 127, 546, 56, 28, TEXT, t("mk_offers"));
        u.left(65, 230, 546, 61, 27, MINT, self.player_label());
        u.left(
            65,
            309,
            547,
            46,
            22,
            SOFT,
            s.team_id
                .map(|id| format!("#{id}   {}", s.team))
                .unwrap_or_else(|| t("rv_free").into()),
        );
        u.block(65, 405, 548, 1, LINE, 0);
        u.left(65, 450, 545, 46, 21, SOFT, t("mk_owner"));
        u.left(
            65,
            513,
            545,
            54,
            26,
            TEXT,
            self.owner
                .map(|id| format!("#{id}"))
                .unwrap_or_else(|| "—".into()),
        );
        u.left(65, 645, 545, 46, 21, SOFT, t("signing_policy"));
        u.left(65, 713, 545, 56, 22, VIOLET, policy_text(l, p));
        u.button(65, 811, 546, 63, t("economy"), false, M(Tab(false)));
        u.panel(682, 90, 1173, 831);
        u.left(731, 126, 1064, 58, 28, TEXT, t("review_no_undo"));
        let accent = if options.message == "ct_news" {
            MINT
        } else {
            GOLD
        };
        u.block(731, 190, 1065, 66, INK, 8);
        u.left(753, 192, 1019, 61, 23, accent, t(options.message));
        for (i, (action, k)) in [
            (OfferAction::Accept, "accept_offer_notice"),
            (OfferAction::ClearCooldown, "clear_cooldown_notice"),
            (OfferAction::LimitWage, "mk_outgoing"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 291 + 196 * i as i32;
            let needs = action == OfferAction::LimitWage && p.is_none();
            if options.allows(action) {
                u.button(
                    731,
                    y,
                    1065,
                    71,
                    t(offer_key(action)),
                    false,
                    M(Offer(action)),
                )
            } else {
                u.passive(731, y, 1065, 71, t(offer_key(action)))
            }
            u.left(
                731,
                y + 86,
                1065,
                50,
                20,
                SOFT,
                t(if options.message != "ct_news" {
                    k
                } else if needs {
                    "set_offer_limits_first"
                } else if !options.allows(action) {
                    match action {
                        OfferAction::Accept => "offer_no_waiting",
                        OfferAction::ClearCooldown => "offer_no_cooldown",
                        OfferAction::LimitWage => "offer_no_clamp",
                    }
                } else {
                    k
                }),
            );
        }
    }
    fn confirm(&self, u: &mut Ui, l: Locale, p: Option<Policy>) {
        let t = |k| l.text(k);
        u.panel(194, 168, 1492, 707);
        match self.mode {
            Mode::Policy(next) => {
                u.left(261, 212, 1356, 60, 32, TEXT, t("signing_policy"));
                u.left(261, 303, 1356, 51, 21, GOLD, t("mk_policy"));
                for (i, (k, v)) in [("current", p), ("proposed", next)].into_iter().enumerate() {
                    let y = 393 + i as i32 * 83;
                    u.left(261, y, 301, 55, 23, SOFT, t(k));
                    u.left(
                        581,
                        y,
                        1015,
                        55,
                        25,
                        if i == 0 { TEXT } else { VIOLET },
                        policy_text(l, v),
                    );
                }
                u.left(261, 579, 1338, 45, 20, SOFT, t("mk_save"));
            }
            Mode::Undo(_, n) => {
                u.left(261, 212, 1356, 60, 32, TEXT, t("undo"));
                u.left(
                    261,
                    369,
                    1356,
                    57,
                    26,
                    VIOLET,
                    format!("{}   ·   {n}", t("reviewed_records")),
                );
                u.left(261, 470, 1356, 53, 23, GOLD, t("mk_restore"));
            }
            _ => return,
        }
        consent(
            u,
            652,
            l,
            Some(self.armed),
            if matches!(self.mode, Mode::Undo(..)) {
                "mk_undo"
            } else {
                "mk_global"
            },
            true,
        )
    }
    fn review(&self, u: &mut Ui, l: Locale, r: &Review) {
        let t = |k| l.text(k);
        let title = match self.mode {
            Mode::Wages(renew) => format!(
                "{}    /    {}",
                t(if renew { "renewal_wage" } else { "mk_wages" }),
                self.pools[self.scope].label(l)
            ),
            Mode::Offer(a) => format!("{}    /    {}", t(offer_key(a)), self.player_label()),
            _ => return,
        };
        u.left(268, 14, 1086, 52, 25, TEXT, title);
        u.mid(
            1374,
            14,
            480,
            52,
            20,
            MINT,
            format!(
                "{}   {}      ·      {}   {}",
                t("reviewed_records"),
                r.affected,
                t("reviewed_changes"),
                r.total
            ),
        );
        u.panel(25, 88, 1830, 771);
        for (x, w, k) in [
            (65, 691, "players"),
            (812, 480, "current"),
            (1345, 457, "proposed"),
        ] {
            u.left(x, 101, w, 44, 20, SOFT, t(k));
        }
        for (i, c) in r.changes.iter().enumerate() {
            let y = 152 + 43 * i as i32;
            if i % 2 == 0 {
                u.block(46, y, 1788, 42, INK, 5)
            }
            u.left(65, y, 710, 42, 20, TEXT, &c.name);
            for (x, v, col) in [(812, &c.before, SOFT), (1345, &c.after, VIOLET)] {
                let s = if v.is_number() {
                    contracts::display(l, v)
                } else {
                    super::super::super::input_value(v)
                };
                u.left(x, y, 466, 42, 20, col, s);
            }
        }
        let note = match self.mode {
            Mode::Offer(OfferAction::Accept) => t("accept_offer_notice"),
            Mode::Offer(OfferAction::ClearCooldown) => t("clear_cooldown_notice"),
            Mode::Offer(OfferAction::LimitWage) => t("mk_outgoing"),
            _ => t(if r.last() {
                "rv_save_hint"
            } else {
                "bx_review_hint"
            }),
        };
        u.left(
            50,
            872,
            1124,
            50,
            21,
            if r.irreversible() { GOLD } else { SOFT },
            note,
        );
        if r.page > 0 {
            u.button(1241, 872, 175, 50, t("previous"), false, M(Page(false)))
        }
        u.mid(
            1426,
            872,
            218,
            50,
            21,
            TEXT,
            format!("{} / {}", r.page + 1, r.pages),
        );
        if !r.last() {
            u.button(1657, 872, 175, 50, t("next"), false, M(Page(true)))
        }
        consent(
            u,
            950,
            l,
            (r.last() && r.needs_ack()).then_some(r.acknowledged),
            if r.irreversible() {
                "ack_move"
            } else {
                "ack_pages"
            },
            r.last(),
        )
    }
}
fn consent(u: &mut Ui, y: i32, l: Locale, ack: Option<bool>, key: &str, last: bool) {
    u.button(263, y, 256, 68, l.text("cancel"), false, M(Cancel));
    if let Some(v) = ack {
        u.button(
            547,
            y,
            774,
            68,
            format!("[{}]   {}", if v { "x" } else { " " }, l.text(key)),
            v,
            M(Ack),
        )
    }
    if last && ack != Some(false) {
        u.primary(1348, y, 270, 68, l.text("apply"), M(Apply))
    } else {
        u.passive(1348, y, 270, 68, l.text("apply"))
    }
}
