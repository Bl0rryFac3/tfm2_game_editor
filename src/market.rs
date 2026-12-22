//! Design A policy and negotiation controls. Reuse the same reviewed batches,
//! page cursor, receipts and write handlers as the workspace.
use super::super::{Area, PendingKind, PreviewKind, Review, State};
use super::*;
use crate::protocol::{EditScope, OfferAction, RecordKind, Request};
use crate::signing_policy::SigningPolicy as Policy;
use serde_json::Value;
use Cmd::*;
use Input::Market as M;
#[path = "market_panel.rs"]
pub(super) mod panel;
#[cfg(test)]
#[path = "market_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Cmd {
    Open(bool),
    Go(Port),
    Back,
    Tab(bool),
    Language,
    Reload,
    Scope(usize),
    Wages(bool),
    PolicyChange(bool),
    Offer(OfferAction),
    Undo,
    Cancel,
    Page(bool),
    Ack,
    Apply,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Home,
    Wages(bool),
    Offer(OfferAction),
    Policy(Option<Policy>),
    Undo(u64, usize),
}
struct Pool {
    key: &'static str,
    scope: Option<EditScope>,
}
impl Pool {
    fn label(&self, l: Locale) -> String {
        let key = l.text(self.key);
        match self.scope.as_ref() {
            Some(EditScope::Ids(v)) if v.len() == 1 => format!("{key}  ·  #{}", v[0]),
            Some(EditScope::Ids(v)) => format!("{key}  ·  {}", v.len()),
            Some(EditScope::Roster(team)) => format!("{key}  ·  #{team}"),
            None => key.into(),
        }
    }
}
pub(in crate::client) struct Desk {
    player: Option<Box<Snapshot>>,
    owner: Option<usize>,
    offers: bool,
    loaded: bool,
    fields: [String; 2],
    scope: usize,
    pools: Vec<Pool>,
    mode: Mode,
    armed: bool,
    visible: bool,
}
fn limits(fields: &[String; 2]) -> Option<Policy> {
    let parse = |s: &str| {
        if s.trim().is_empty() {
            Some(None)
        } else if s.trim().bytes().all(|v| v.is_ascii_digit()) {
            s.trim().parse::<i64>().ok().map(Some)
        } else {
            None
        }
    };
    let policy = Policy {
        min: parse(&fields[0])?,
        max: parse(&fields[1])?,
    };
    policy.bounds().ok()?;
    Some(policy)
}
pub(super) fn offer_key(action: OfferAction) -> &'static str {
    match action {
        OfferAction::Accept => "accept_offer",
        OfferAction::LimitWage => "limit_offer_wage",
        OfferAction::ClearCooldown => "clear_cooldown",
    }
}
// Use the same rules as the server. These probes operate on a local copy
// and never allocate a preview token or change any player data.
pub(super) fn notice(doc: &Value, owner: usize) -> Option<&'static str> {
    crate::server::negotiation::check_response(doc, owner)
        .err()
        .map(|reason| match reason.as_str() {
            "offer_final_approval" => "offer_final_approval",
            "offer_reply_in_news" => "offer_reply_in_news",
            _ => "unsupported_contract_shape",
        })
}

pub(super) const ACTIONS: [OfferAction; 3] = [
    OfferAction::Accept,
    OfferAction::ClearCooldown,
    OfferAction::LimitWage,
];

pub(super) struct Options {
    pub(super) message: &'static str,
    enabled: [bool; 3],
}

impl Options {
    pub(super) fn new(doc: &Value, owner: Option<usize>, policy: Option<Policy>) -> Self {
        let closed = |message| Self {
            message,
            enabled: [false; 3],
        };
        let Some(owner) = owner else {
            return closed("offer_no_club");
        };
        if let Some(reason) = notice(doc, owner) {
            return closed(reason);
        }
        let enabled = ACTIONS.map(|action| {
            crate::server::negotiation::propose(doc, owner, "", action, policy).is_ok()
        });
        let message = if enabled.iter().any(|&b| b) {
            "ct_news"
        } else {
            "no_matching_offer"
        };
        Self { message, enabled }
    }
    pub(super) fn allows(&self, action: OfferAction) -> bool {
        ACTIONS
            .iter()
            .zip(self.enabled)
            .any(|(&a, enabled)| a == action && enabled)
    }
}

impl State {
    pub(in crate::client) fn refresh_transfer(&mut self, ctx: &mut StableClient<'_>) {
        self.studio.offer = None;
        self.status("ready");
        if let Some(source) = self
            .transfer_source
            .as_ref()
            .filter(|s| s.kind == RecordKind::Athlete)
        {
            let athlete = source.id;
            self.request(
                ctx,
                PendingKind::OfferRead(athlete),
                Request::OfferRead { athlete },
            );
        }
    }
    // Identify the destination of a reply by both the active route and the
    // selected player. Never carry a fee over a change of employer.
    pub(in crate::client) fn offer_loaded(
        &mut self,
        basis: Box<crate::protocol::OfferContext>,
    ) -> bool {
        let team = basis.agreement["InContract"]["team_id"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok());
        if let Some(d) = self.market.as_mut() {
            let Some(player) = d.player.as_mut() else {
                return false;
            };
            if player.id != basis.athlete || d.owner != basis.owner || player.team_id != team {
                return false;
            }
            player.agreement = basis.agreement;
            self.signing_policy = basis.policy;
            return self.market_loaded(basis.policy, false);
        }
        let Some(s) = self.transfer_source.as_ref() else {
            return false;
        };
        if self.studio.page != studio::Page::Move
            || s.kind != RecordKind::Athlete
            || s.id != basis.athlete
            || s.team_id != team
            || s.free_agent != basis.agreement.get("FreeAgent").is_some()
        {
            return false;
        }
        self.studio.offer = Some(basis);
        true
    }
    pub(super) fn move_basis(&self) -> Option<&crate::protocol::OfferContext> {
        let s = self.transfer_source.as_ref()?;
        self.studio
            .offer
            .as_deref()
            .filter(|b| s.kind == RecordKind::Athlete && b.athlete == s.id)
    }
    pub(in crate::client) fn workspace_offer(&self, action: OfferAction) -> Option<Request> {
        let b = self.move_basis()?;
        if !Options::new(&b.agreement, b.owner, b.policy).allows(action) {
            return None;
        }
        Some(Request::ClubOffer {
            athlete: b.athlete,
            club: b.owner?,
            agreement: b.agreement.clone(),
            action,
            policy: b.policy,
        })
    }
    pub(super) fn transfer_block(&self) -> Option<&'static str> {
        let s = self.transfer_source.as_ref()?;
        if s.kind == RecordKind::Staff {
            return None;
        }
        let Some(b) = self.move_basis() else {
            return Some("ws_load_terms");
        };
        let team = self.transfer_destination.as_ref()?.id;
        if Some(team) == s.team_id {
            return Some("same_team");
        }
        notice(&b.agreement, team)
    }
    pub(in crate::client) fn workspace_transfer(&self, fee: f64) -> Option<Request> {
        if self.transfer_block().is_some() {
            return None;
        }
        let basis = Box::new(self.move_basis()?.clone());
        let team = self.transfer_destination.as_ref()?.id;
        Some(Request::WorkspaceTransfer {
            basis,
            team,
            fee: (fee > 0.).then_some(fee),
        })
    }
}

impl Desk {
    fn valid(&self, r: &Review) -> bool {
        match self.mode {
            Mode::Offer(a) => {
                r.kind == PreviewKind::Offer
                    && r.affected == 1
                    && r.total > 0
                    && r.changes
                        .iter()
                        .all(|c| c.label == offer_key(a) && c.before != c.after)
            }
            Mode::Wages(renew) => {
                let Some(b) = limits(&self.fields).and_then(|p| p.bounds().ok()) else {
                    return false;
                };
                let mut ids = std::collections::BTreeSet::new();
                r.kind == PreviewKind::Wages
                    && r.affected == r.total
                    && r.changes.iter().all(|c| {
                        let Some(id) = c
                            .name
                            .strip_prefix('#')
                            .and_then(|s| s.split_once(' '))
                            .and_then(|(s, _)| s.parse::<usize>().ok())
                        else {
                            return false;
                        };
                        let pool = &self.pools[self.scope].scope;
                        ids.insert(id)
                            && !matches!(pool,Some(EditScope::Ids(v)) if !v.contains(&id))
                            && c.label
                                == if renew {
                                    "renewal_wage"
                                } else {
                                    "field.contract.weekly_salary"
                                }
                            && c.before != c.after
                            && b.clamp(&c.before).ok().is_some_and(|expected| {
                                // SalaryBounds returns integer limits. Match the host's
                                // field storage type without introducing an epsilon.
                                if c.before.is_f64() {
                                    expected.as_f64().map(Value::from).as_ref() == Some(&c.after)
                                } else {
                                    expected == c.after
                                }
                            })
                    })
            }
            _ => false,
        }
    }
    fn clear(&mut self) {
        self.mode = Mode::Home;
        self.armed = false
    }
    fn player_label(&self) -> String {
        self.player
            .as_ref()
            .and_then(|p| p.members.iter().find(|m| m.id == p.id))
            .map(|p| format!("#{}   {}", p.id, p.name))
            .unwrap_or_default()
    }
}
impl State {
    pub(in crate::client) fn market_locked(&self) -> bool {
        self.market.as_ref().is_some_and(|d| d.mode != Mode::Home)
    }
    pub(in crate::client) fn revoke_market(&mut self) {
        if let Some(d) = &mut self.market {
            d.clear();
            self.review = None;
        }
    }
    pub(in crate::client) fn market_read(&mut self, ctx: &StableClient<'_>) {
        if let Some(d) = self
            .market
            .as_mut()
            .filter(|d| d.visible && d.mode == Mode::Home)
        {
            for (i, s) in d.fields.iter_mut().enumerate() {
                if let Some(text) = ctx.ui_text_edit_text(&scout::field_path(i)) {
                    *s = text;
                }
            }
        }
    }
    pub(in crate::client) fn start_market(&mut self, ctx: &mut StableClient<'_>, offers: bool) {
        if self.market.is_some()
            || self.review.is_some()
            || self.pending.is_some()
            || self.gate()
            || self.roster.editing()
            || self.receipt.is_some()
        {
            return;
        }
        if !self.staged.is_empty() {
            self.roster.queue_pending();
            self.status("rv_pending");
            return;
        }
        let scouting = self.scouting();
        if !scouting && (self.roster.data.is_none() || self.roster.tab != 5) {
            return;
        }
        self.remember();
        let player = self.roster.data.take();
        let owner = ctx.player_team_id();
        let mut pools = Vec::new();
        let mut roster = None;
        if let Some(p) = &player {
            pools.push(Pool {
                key: "scope_this",
                scope: Some(EditScope::Ids(vec![p.id])),
            });
            roster = p.team_id;
        }
        for (area, key) in [(Area::Search, "sc_title"), (Area::Players, "mk_tools")] {
            let b = if self.area == area && self.kind == RecordKind::Athlete {
                Some(&self.browse)
            } else {
                self.browser_cache.get(&(area, RecordKind::Athlete))
            };
            if let Some(b) = b.filter(|b| !b.selection.is_empty()) {
                pools.push(Pool {
                    key,
                    scope: Some(EditScope::Ids(b.selection.iter().copied().collect())),
                })
            }
        }
        if scouting {
            if let Some(id) = self.browse.filters.team {
                if Some(id) != owner {
                    pools.push(Pool {
                        key: "ws_filter",
                        scope: Some(EditScope::Roster(id)),
                    })
                }
            }
        }
        if let Some(team) = roster.or(owner) {
            pools.push(Pool {
                key: "scope_roster",
                scope: Some(EditScope::Roster(team)),
            })
        }
        pools.push(Pool {
            key: "scope_career",
            scope: None,
        });
        self.roster.hide(ctx);
        self.market = Some(Desk {
            offers: offers && player.is_some(),
            player,
            owner,
            loaded: false,
            fields: Default::default(),
            scope: 0,
            pools,
            mode: Mode::Home,
            armed: false,
            visible: false,
        });
        self.refresh_market(ctx);
    }
    fn refresh_market(&mut self, ctx: &mut StableClient<'_>) {
        let Some(d) = self.market.as_mut() else {
            return;
        };
        d.loaded = false;
        if d.offers {
            if let Some(player) = d.player.as_ref() {
                let athlete = player.id;
                self.request(
                    ctx,
                    PendingKind::OfferRead(athlete),
                    Request::OfferRead { athlete },
                );
                return;
            }
        }
        self.request(
            ctx,
            PendingKind::SigningPolicy { update: false },
            Request::GetSigningPolicy,
        )
    }
    pub(in crate::client) fn market_loaded(
        &mut self,
        policy: Option<Policy>,
        updated: bool,
    ) -> bool {
        if let Some(d) = &mut self.market {
            if updated && d.mode != Mode::Policy(policy) {
                return false;
            }
            d.loaded = true;
            d.fields = policy
                .map(|p| [p.min, p.max].map(|v| v.map(|n| n.to_string()).unwrap_or_default()))
                .unwrap_or_default();
            d.clear()
        }
        true
    }
    pub(in crate::client) fn market_check(&self, r: &Review) -> bool {
        self.market.as_ref().is_none_or(|d| d.valid(r))
    }
    pub(in crate::client) fn market_applied(&mut self, count: usize) {
        self.roster.invalidate_undo();
        self.browse.loaded = false;
        for b in self.browser_cache.values_mut() {
            b.loaded = false
        }
        let r = self.review.take();
        let d = self.market.as_mut().unwrap();
        self.wage_undo = r
            .filter(|r| r.kind == PreviewKind::Wages && r.total == count && count > 0)
            .map(|r| (r.token, count));
        let undo = matches!(d.mode, Mode::Undo(..));
        // A wage change or offer can change the entire agreement. Never
        // offer another operation using a snapshot taken before this write.
        d.player = None;
        d.offers = false;
        d.clear();
        self.status(if undo { "undo_success" } else { "success" });
    }
    pub(in crate::client) fn market_action(&mut self, ctx: &mut StableClient<'_>, input: Input) {
        if self.pending.is_some() || !self.roster.slots.contains(&input) {
            return;
        }
        let M(cmd) = input else { return };
        self.market_read(ctx);
        self.dirty = true;
        if let Some(r) = self.review.as_mut() {
            match cmd {
                Cancel => {
                    self.revoke_market();
                    self.status("ready")
                }
                Page(next) => {
                    let page = if next {
                        r.page + 1
                    } else {
                        r.page.saturating_sub(1)
                    };
                    if page != r.page && page < r.pages {
                        let (token, k) = (r.token, r.kind);
                        r.acknowledged = false;
                        self.request(
                            ctx,
                            PendingKind::PreviewPage(token, page, k),
                            Request::PreviewPage { token, page },
                        )
                    }
                }
                Ack if r.last() && r.needs_ack() => r.acknowledged = !r.acknowledged,
                Apply => {
                    if let Some(req) = r.apply_request() {
                        self.request(ctx, PendingKind::Apply, req)
                    }
                }
                _ => {}
            }
            return;
        }
        let d = self.market.as_mut().unwrap();
        if d.mode != Mode::Home {
            match cmd {
                Cancel => {
                    d.clear();
                    self.status("ready")
                }
                Ack => d.armed = !d.armed,
                Apply if d.armed => {
                    d.armed = false;
                    match d.mode {
                        Mode::Policy(next) => self.request(
                            ctx,
                            PendingKind::SigningPolicy { update: true },
                            Request::ComparePolicy {
                                expected: self.signing_policy,
                                next,
                            },
                        ),
                        Mode::Undo(token, n) if self.wage_undo == Some((token, n)) => {
                            self.request(ctx, PendingKind::Undo, Request::WageUndo { token })
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return;
        }
        if let Go(port) = cmd {
            if !d.loaded || d.offers || self.performance_review || self.receipt.is_some()
                || self.studio.confirm.is_some() || !self.staged.is_empty() {
                return;
            }
            self.market = None;
            self.roster.conceal(ctx);
            if port == Port::Scout && self.scouting() {
                self.browse_page(ctx, self.browse.page, true);
            } else {
                self.finish_scout(ctx, true);
                self.side_destination(ctx, port);
            }
            return;
        }
        self.status("ready");
        let d = self.market.as_mut().unwrap();
        match cmd {
            Back => {
                self.market = None;
                self.roster.conceal(ctx);
                if self.scouting() {
                    self.browse_page(ctx, self.browse.page, true)
                } else {
                    self.dashboard(ctx, None)
                }
            }
            Language => self.act(ctx, Action::Locale),
            Reload => self.refresh_market(ctx),
            _ if !d.loaded => {}
            Tab(offers) if !offers || d.player.is_some() => d.offers = offers,
            Scope(i) if i < d.pools.len() => d.scope = i,
            Wages(renew) => {
                let Some(Policy { min, max }) = limits(&d.fields) else {
                    return self.status("mk_invalid");
                };
                let scope = d.pools[d.scope].scope.clone();
                d.mode = Mode::Wages(renew);
                let req = if renew {
                    Request::RenewalPreview { min, max, scope }
                } else {
                    Request::ScopedSalaryPreview { min, max, scope }
                };
                self.request(ctx, PendingKind::Preview(PreviewKind::Wages), req)
            }
            PolicyChange(remove) => {
                let next = if remove {
                    None
                } else {
                    let Some(p) = limits(&d.fields) else {
                        return self.status("mk_invalid");
                    };
                    Some(p)
                };
                if next == self.signing_policy {
                    return self.status("no_change");
                }
                d.mode = Mode::Policy(next);
            }
            Offer(action) => {
                let (Some(p), Some(club)) = (&d.player, d.owner) else {
                    return;
                };
                let options = Options::new(&p.agreement, Some(club), self.signing_policy);
                if !options.allows(action) {
                    return self.status(options.message);
                }
                let req = Request::ClubOffer {
                    athlete: p.id,
                    club,
                    agreement: p.agreement.clone(),
                    action,
                    policy: self.signing_policy,
                };
                d.mode = Mode::Offer(action);
                self.request(ctx, PendingKind::Preview(PreviewKind::Offer), req)
            }
            Undo => {
                if let Some((token, n)) = self.wage_undo {
                    d.mode = Mode::Undo(token, n)
                }
            }
            _ => {}
        }
    }
}
impl View {
    pub(in crate::client) fn slots_contain(&self, i: Input) -> bool {
        self.slots.contains(&i)
    }
}
impl State {
    pub(in crate::client) fn market_failed(&mut self) {
        if let Some(d) = &mut self.market {
            d.loaded = false;
            d.player = None;
            d.offers = false;
        }
    }
}
