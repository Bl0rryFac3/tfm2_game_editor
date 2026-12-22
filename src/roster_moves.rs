//! One-way operations have no shared Apply/Undo route with ordinary drafts.
use super::contracts::{display, money};
use super::*;
use crate::{
    economy::TransferQuote,
    protocol::{Change, MovePlan, Request},
    signing_policy::SigningPolicy,
};
use serde_json::{json, Value};

type Club = (usize, String);
const PAGE: usize = 8;
struct Quote {
    plan: MovePlan,
    token: u64,
    changes: Vec<Change>,
    policy: Option<SigningPolicy>,
    armed: bool,
}
pub(super) struct Movement {
    clubs: Vec<Club>,
    page: usize,
    query: String,
    pick: Option<Club>,
    fee: String,
    release: bool,
    signed: bool,
    quote: Option<Quote>,
}
pub(super) fn releasable(s: &Snapshot) -> bool {
    s.team_id.is_some() && s.contract_notice.is_none()
        && ["transfer_requests", "recruit_requests"].iter().all(|&k| {
            s.agreement["InContract"][k]
                .as_array()
                .is_some_and(Vec::is_empty)
        })
}
impl Movement {
    fn new(clubs: Vec<Club>, signed: bool, release: bool) -> Self {
        Self {
            clubs,
            page: 0,
            query: String::new(),
            pick: None,
            fee: "0".into(),
            release,
            signed,
            quote: None,
        }
    }
    fn choosing(&self) -> bool {
        !self.release && self.pick.is_none()
    }
    fn matches(&self) -> impl Iterator<Item = &Club> {
        let q = self.query.trim().to_lowercase();
        self.clubs
            .iter()
            .filter(move |(id, name)| name.to_lowercase().contains(&q) || id.to_string() == q)
    }
    pub(super) fn entry(&self) -> Option<String> {
        if self.quote.is_some() || self.release {
            None
        } else if self.choosing() {
            Some(self.query.clone())
        } else {
            self.signed.then(|| self.fee.clone())
        }
    }
    pub(super) fn type_text(&mut self, s: String) -> bool {
        if self.entry().is_none_or(|old| old == s) {
            return false;
        }
        if self.choosing() {
            self.page = 0;
            self.query = s;
        } else {
            self.fee = s;
        }
        true
    }
    fn plan(&self, s: &Snapshot) -> Option<MovePlan> {
        if self.choosing() {
            return None;
        }
        let fee = if self.signed && !self.release {
            money(self.fee.trim())?
        } else {
            0.
        };
        Some(MovePlan {
            player: s.id,
            source: s.team_id,
            destination: self.pick.clone(),
            fee,
        })
    }
    pub(super) fn request(&self, s: &Snapshot) -> Option<Request> {
        if self.quote.is_some() {
            return None;
        }
        Some(Request::RosterMove {
            plan: self.plan(s)?,
            agreement: s.agreement.clone(),
        })
    }
    fn action(&self) -> &'static str {
        if self.release {
            "release_contract"
        } else {
            "transfer"
        }
    }
    pub(super) fn header(&self, u: &mut Ui, l: Locale, p: &Member) {
        u.left(265, 14, 355, 48, 24, GOLD, l.text(self.action()));
        u.left(625, 17, 386, 41, 21, MINT, super::super::short(&p.name, 16));
        if self.quote.is_some() {
            u.button(
                1461,
                17,
                392,
                41,
                l.text("rv_resume"),
                false,
                Input::CancelReview,
            )
        } else {
            u.button(
                1461,
                17,
                392,
                41,
                l.text("rv_discard"),
                false,
                Input::Discard,
            )
        }
    }
    pub(super) fn draw(&self, u: &mut Ui, l: Locale, s: &Snapshot) {
        u.panel(260, 328, 962, 690);
        u.panel(1242, 328, 614, 690);
        if self.choosing() {
            let pages = self.matches().count().div_ceil(PAGE).max(1);
            u.left(296, 356, 666, 44, 26, TEXT, l.text("destination_team"));
            u.mid(
                978,
                356,
                205,
                44,
                21,
                MINT,
                format!("{}   /   {}", self.page + 1, pages),
            );
            for (i, (id, name)) in self.matches().skip(self.page * PAGE).take(PAGE).enumerate() {
                let y = 421 + i as i32 * 63;
                u.button(
                    287,
                    y,
                    906,
                    54,
                    format!("{name}    ·    #{id}"),
                    false,
                    Input::Destination(*id),
                );
            }
            if self.matches().next().is_none() {
                u.mid(289, 600, 890, 60, 24, SOFT, l.text("no_results"))
            }
            if self.page > 0 {
                u.button(288, 945, 182, 49, "<", false, Input::SheetPage(false))
            }
            if self.page + 1 < pages {
                u.button(1010, 945, 182, 49, ">", false, Input::SheetPage(true))
            }
            u.left(1280, 365, 530, 44, 23, MINT, l.text("ct_clubs"));
            u.left(1280, 433, 530, 41, 20, SOFT, l.text("transfer_pick_team"));
            u.button(1280, 594, 538, 50, l.text("reset"), false, Input::Restore);
            u.left(1280, 780, 538, 47, 20, GOLD, l.text("ct_direct"));
            u.left(1280, 850, 538, 47, 19, SOFT, l.text("ct_news"));
            return;
        }
        let destination = self
            .pick
            .as_ref()
            .map(|(i, n)| format!("{n}  ·  #{i}"))
            .unwrap_or_else(|| l.text("rv_free").into());
        u.left(296, 355, 880, 50, 26, TEXT, l.text(self.action()));
        u.left(296, 436, 417, 37, 18, SOFT, l.text("current"));
        u.left(744, 436, 443, 37, 18, VIOLET, l.text("proposed"));
        u.left(
            296,
            479,
            418,
            51,
            24,
            TEXT,
            s.team_id
                .map(|id| format!("{}  ·  #{id}", s.team))
                .unwrap_or_else(|| l.text("rv_free").into()),
        );
        u.left(744, 479, 443, 51, 24, MINT, destination);
        u.block(296, 557, 889, 1, LINE, 0);
        if let Some(q) = &self.quote {
            for (i, c) in q.changes.iter().skip(1).enumerate() {
                let y = 580 + i as i32 * 65;
                let name = l.text(&c.label);
                if c.label == "transfer_fair_salary" {
                    u.left(296, y, 882, 54, 20, SOFT, name);
                    continue;
                }
                u.left(296, y, 283, 54, 19, SOFT, name);
                u.left(590, y, 264, 54, 20, TEXT, display(l, &c.before));
                u.left(876, y, 305, 54, 20, VIOLET, display(l, &c.after));
            }
            if let Some(p) = q.policy.filter(|_| !self.release) {
                let lim = |x: Option<i64>| x.map_or_else(|| "—".into(), |x| l.format_integer(x));
                u.left(
                    296,
                    923,
                    885,
                    52,
                    18,
                    SOFT,
                    format!(
                        "{}    {}  /  {}",
                        l.text("signing_policy"),
                        lim(p.min),
                        lim(p.max)
                    ),
                );
            }
        } else {
            if !self.release {
                u.button(
                    296,
                    600,
                    505,
                    56,
                    l.text("destination_team"),
                    false,
                    Input::Restore,
                )
            }
            let label = if self.release {
                "release_notice"
            } else if self.signed {
                "transfer_fee_note"
            } else {
                "transfer_fair_salary"
            };
            u.left(296, 709, 890, 54, 21, GOLD, l.text(label));
            u.left(296, 796, 890, 52, 20, SOFT, l.text("ct_news"));
            u.left(296, 886, 890, 52, 20, SOFT, l.text("rv_review_hint"));
        }
        u.left(1280, 364, 538, 48, 24, GOLD, l.text("review_no_undo"));
        if let Some(q) = &self.quote {
            u.left(
                1280,
                449,
                538,
                50,
                19,
                TEXT,
                l.text(if self.release {
                    "release_notice"
                } else {
                    "ct_direct"
                }),
            );
            if !self.release {
                u.left(
                    1280,
                    515,
                    538,
                    43,
                    19,
                    GOLD,
                    l.text(if self.signed {
                        "ct_debt"
                    } else {
                        "transfer_no_fee"
                    }),
                );
                u.left(1280, 567, 538, 43, 19, GOLD, l.text("ct_drop"));
            }
            u.left(1280, 622, 538, 43, 19, SOFT, l.text("ct_lost"));
            u.button(1280, 704, 538, 63, l.text("ct_ack"), q.armed, Input::Arm);
            let action = l.text(if self.release { "ct_end" } else { "ct_confirm" });
            if q.armed {
                u.block(1280, 806, 538, 66, GOLD, 8);
                u.mid(1288, 806, 522, 66, 21, INK, action);
                u.hit(1280, 806, 538, 66, Input::Confirm);
            } else {
                u.passive(1280, 806, 538, 66, action)
            }
            u.button(
                1280,
                908,
                538,
                57,
                l.text("cancel"),
                false,
                Input::CancelReview,
            );
        } else {
            if self.signed && !self.release {
                u.left(1280, 430, 538, 40, 19, VIOLET, l.text("ct_fee"));
                if self.plan(s).is_none() {
                    u.left(1280, 570, 538, 47, 19, GOLD, l.text("invalid_transfer_fee"))
                }
            }
            u.left(
                1280,
                674,
                538,
                45,
                20,
                SOFT,
                l.text(if self.release { "ct_lost" } else { "ct_direct" }),
            );
            if !self.release {
                u.left(1280, 745, 538, 45, 20, GOLD, l.text("ct_drop"))
            }
            if self.plan(s).is_some() {
                u.primary(1280, 892, 538, 72, l.text("preview"), Input::Preview)
            } else {
                u.passive(1280, 892, 538, 72, l.text("preview"))
            }
        }
    }
}

// The SDK decides whether a starting slot exists. All other effects must
// match the specific transfer or release and the returned signing policy.
fn valid_changes(
    s: &Snapshot,
    plan: &MovePlan,
    changes: &[Change],
    policy: Option<SigningPolicy>,
) -> bool {
    let Some((first, mut rest)) = changes.split_first() else {
        return false;
    };
    let from = s.team_id.map(|_| json!(s.team)).unwrap_or(Value::Null);
    if first.before != from {
        return false;
    }
    if rest.first().is_some_and(|c| c.label == "release_lineup") {
        if s.team_id.is_none() || !rest[0].after.is_null() || rest[0].before != json!(first.name) {
            return false;
        }
        rest = &rest[1..];
    }
    let Some((team, ref name)) = plan.destination else {
        return first.label == "release_contract" && first.after == "FreeAgent" && rest.is_empty();
    };
    if first.label != "transfer" || first.after != json!(name) {
        return false;
    }
    let Ok(quote) = TransferQuote::new(s.agreement.clone(), team, Some(plan.fee)) else {
        return false;
    };
    let mut expect = Vec::new();
    if let Some(flow) = quote.cash_flow() {
        expect.push(("transfer_fee_paid", json!(0), json!(flow.buyer)));
        expect.push(("transfer_fee_received", json!(0), json!(flow.seller)));
        if let Some(w) = quote.weekly_salary() {
            let proposed = match policy {
                Some(p) => match p.bounds().and_then(|b| b.clamp(w)) {
                    Ok(v) => v,
                    Err(_) => return false,
                },
                None => w.clone(),
            };
            expect.push(("field.contract.weekly_salary", w.clone(), proposed));
        }
        if let Some(end) = quote.end_date() {
            expect.push(("field.contract.end_date", json!(end), json!(end)))
        }
    } else {
        expect.push(("transfer_fair_salary", Value::Null, Value::Null))
    }
    rest.len() == expect.len()
        && rest
            .iter()
            .zip(expect)
            .all(|(c, (key, b, a))| c.label == key && c.before == b && c.after == a)
}

impl View {
    pub(in crate::client) fn club_request(&self) -> Option<usize> {
        (self.tab == 5 && !self.editing() && self.data.as_ref()?.contract_notice.is_none()).then_some(self.data.as_ref()?.id)
    }
    pub(in crate::client) fn accept_clubs(&mut self, player: usize, mut clubs: Vec<Club>) -> bool {
        if self.club_request() != Some(player) {
            return false;
        }
        let team = self.data.as_ref().unwrap().team_id;
        clubs.retain(|(id, _)| Some(*id) != team);
        self.movement = Some(Movement::new(clubs, team.is_some(), false));
        self.notice = None;
        true
    }
    pub(super) fn move_input(&mut self, input: Input) {
        let Some(s) = self.data.as_ref() else { return };
        let Some(m) = &mut self.movement else {
            if input == Input::Release && releasable(s) {
                self.movement = Some(Movement::new(vec![], true, true));
                self.notice = None;
            }
            return;
        };
        if let Some(q) = &mut m.quote {
            match input {
                Input::CancelReview => m.quote = None,
                Input::Arm => q.armed = !q.armed,
                _ => {}
            }
            return;
        }
        match input {
            Input::Discard => self.movement = None,
            Input::Destination(id) if m.choosing() => {
                let picked = m
                    .matches()
                    .skip(m.page * PAGE)
                    .take(PAGE)
                    .find(|c| c.0 == id)
                    .cloned();
                if picked.is_some() {
                    m.pick = picked;
                    m.fee = "0".into();
                }
            }
            Input::SheetPage(next) if m.choosing() => {
                let pages = m.matches().count().div_ceil(PAGE).max(1);
                m.page = step(m.page, pages, next)
            }
            Input::Restore if m.choosing() => {
                m.page = 0;
                m.query.clear()
            }
            Input::Restore => m.pick = None,
            _ => {}
        }
    }
    pub(in crate::client) fn accept_quote(
        &mut self,
        token: u64,
        plan: MovePlan,
        changes: Vec<Change>,
        policy: Option<SigningPolicy>,
    ) -> bool {
        let (Some(s), Some(m)) = (&self.data, &mut self.movement) else {
            return false;
        };
        if token == 0
            || m.quote.is_some()
            || m.plan(s).as_ref() != Some(&plan)
            || !valid_changes(s, &plan, &changes, policy)
        {
            return false;
        }
        m.quote = Some(Quote {
            token,
            plan,
            changes,
            policy,
            armed: false,
        });
        true
    }
    pub(in crate::client) fn confirmed_move(&self) -> Option<(usize, Request)> {
        let q = self.movement.as_ref()?.quote.as_ref()?;
        if !q.armed || self.data.as_ref()?.id != q.plan.player {
            return None;
        }
        Some((
            q.plan.player,
            Request::ConfirmMove {
                token: q.token,
                plan: q.plan.clone(),
            },
        ))
    }
    pub(in crate::client) fn moved(&mut self) {
        self.group_undo = None;
        self.staff_undo = None;
        self.club_undo = None;
        self.undo = None;
        self.notice = Some(if self.movement.take().is_some_and(|m| m.release) {
            "ct_ended"
        } else {
            "ct_moved"
        });
    }
}
