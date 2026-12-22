//! Session-local routing. Only IDs and view preferences survive a round trip.
//! A browser highlight is never an implicit instruction to edit that record.
use super::super::{PendingKind, State};
use super::*;
use crate::protocol::Request;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Target {
    Player(usize),
    Squad(usize),
    Unassigned,
}

impl Target {
    fn choose(player: Option<usize>, club: Option<usize>) -> Self {
        player
            .map(Self::Player)
            .or_else(|| club.map(Self::Squad))
            .unwrap_or(Self::Unassigned)
    }

    fn matches(self, data: &Snapshot) -> bool {
        match self {
            Self::Player(id) => data.id == id,
            Self::Squad(team) => data.team_id == Some(team),
            Self::Unassigned => false,
        }
    }

    fn request(self) -> Option<(PendingKind, Request)> {
        let (player, club) = match self {
            Self::Player(id) => (Some(id), None),
            Self::Squad(team) => (None, Some(team)),
            Self::Unassigned => return None,
        };
        Some((
            PendingKind::Roster(player),
            Request::Roster {
                player,
                club,
                navigating: false,
            },
        ))
    }
}

struct Bookmark {
    player: usize,
    team: Option<usize>,
    club_label: String,
    crest: Option<String>,
    tab: usize,
    page: usize,
    compare: Option<usize>,
    peers: comparison::Peers,
}

#[derive(Default)]
pub(in crate::client) struct Navigation {
    saved: Option<Bookmark>,
    discard: Option<usize>,
    arrival: Option<Target>,
    pub(in crate::client) suspended: bool,
    pub(in crate::client) alert: bool,
}

impl View {
    fn bookmark(&mut self) -> Option<Bookmark> {
        if self.editing() {
            return None;
        }
        let data = self.data.as_ref()?;
        Some(Bookmark {
            player: data.id,
            team: data.team_id,
            club_label: data.team.clone(),
            crest: data.crest.clone(),
            tab: self.tab,
            page: self.page,
            compare: self.compare,
            peers: std::mem::take(&mut self.peers),
        })
    }
    pub(in crate::client) fn conceal(&mut self, ctx: &mut StableClient<'_>) {
        self.cover_hints(ctx, false);
        self.focus = None;
        self.tip_rects.clear();
        self.slots.clear();
        if ctx.ui_exists(ROOT) {
            ctx.ui_set_visible(ROOT, false);
            ctx.ui_remove_node(BASE);
        }
    }

    // On a rejected review preserve the proposed values, never its authority.
    pub(in crate::client) fn cancel_authority(&mut self) {
        if let Some(p) = self.group.as_mut() {
            p.local(Input::CancelReview)
        } else if let Some(p) = self.staff.as_mut() {
            p.local(Input::CancelReview)
        } else if let Some(d) = self.desk.as_mut() {
            d.local(Input::CancelReview)
        } else {
            self.handle(Input::CancelReview);
        }
    }
}

impl State {
    pub(in crate::client) fn gate(&self) -> bool {
        self.nav.arrival.is_some() || self.nav.alert || self.nav.discard.is_some()
    }

    pub(in crate::client) fn locked(&self) -> bool {
        self.studio.confirm.is_some()
            || self.office_locked()
            || self.market_locked()
            || self.roster.editing()
            || self.performance_review
            || self.review.is_some()
            || self.receipt.is_some()
            || !self.staged.is_empty()
            || self.nav.alert
            || self
                .pending
                .as_ref()
                .is_some_and(|p| !matches!(p.kind, PendingKind::Roster(_)))
    }

    pub(in crate::client) fn cancel_read(&mut self) {
        self.nav.arrival = None;
        self.nav.discard = None;
        self.nav.alert = false;
        if matches!(
            self.pending.as_ref().map(|p| p.kind),
            Some(PendingKind::Roster(_))
        ) {
            self.pending = None;
        }
    }
    pub(in crate::client) fn failed_profile(&mut self, player: usize) {
        // A normal rail switch can race a retirement. A stale snapshot must
        // never reappear as an editable profile after the failed read.
        if !self.roster.editing() {
            self.remember();
            self.roster.reset_workspace();
            self.nav.arrival = Some(Target::Player(player));
        }
    }

    pub(in crate::client) fn remember(&mut self) {
        if let Some(saved) = self.roster.bookmark() {
            self.nav.saved = Some(saved)
        }
    }

    pub(in crate::client) fn dashboard(
        &mut self,
        ctx: &mut StableClient<'_>,
        player: Option<usize>,
    ) {
        if self.pending.is_some()
            || self.roster.active()
            || self.performance_review
            || self.receipt.is_some()
            || self.review.is_some()
        {
            return;
        }
        let id = player.or_else(|| self.nav.saved.as_ref().map(|s| s.player));
        let target = Target::choose(id, ctx.player_team_id());
        self.nav.arrival = Some(target);
        self.status("ready");
        if let Some((kind, request)) = target.request() {
            self.request(ctx, kind, request)
        }
    }

    pub(in crate::client) fn accept_profile(
        &mut self,
        data: Box<Snapshot>,
        date: Option<Date>,
    ) -> bool {
        if !self.open
            || self.nav.arrival.is_some_and(|t| !t.matches(&data))
            || !data.members.iter().any(|m| m.id == data.id)
        {
            return false;
        }
        self.nav.arrival = None;
        let saved = self
            .nav
            .saved
            .take()
            .filter(|s| s.player == data.id && s.team == data.team_id);
        self.plan.observe(&data,date);
        self.roster.load(data, date);
        if let Some(saved) = saved {
            let v = &mut self.roster;
            let data = v.data.as_ref().unwrap();
            v.peers = saved.peers;
            v.peers.reconcile(data);
            v.compare = saved
                .compare
                .filter(|&id| id != data.id && data.members.iter().any(|m| m.id == id));
            v.tab = if saved.tab == 3 && data.members.len() < 2 {
                0
            } else {
                saved.tab
            };
            v.page = saved.page.min(data.champs.len().saturating_sub(1) / 10);
        }
        true
    }

    pub(super) fn workspace_home(&mut self, ctx: &mut StableClient<'_>) {
        self.remember();
        self.nav.arrival = None;
        self.roster.hide(ctx);
        self.studio = Default::default();
        self.transfer_source = None;
        self.transfer_destination = None;
        self.status("ready");
    }

    fn discard_prompt(&mut self, input: Input) -> bool {
        if let Some(owner) = self.nav.discard {
            if input == Input::ConfirmDiscard
                && self.roster.data.as_ref().is_some_and(|d| d.id == owner)
            {
                self.roster.handle(Input::Discard);
            } else if input != Input::Resume {
                return true;
            }
            self.nav.discard = None;
            self.status("ready");
            return true;
        }
        if input == Input::Discard && (self.roster.draft.is_some() || self.roster.terms.is_some()) {
            self.nav.discard = self.roster.data.as_ref().map(|d| d.id);
            self.dirty = true;
            return true;
        }
        input == Input::ConfirmDiscard
    }

    pub(in crate::client) fn navigate(&mut self, ctx: &mut StableClient<'_>, input: Input) -> bool {
        if self.nav.alert {
            if input == Input::Resume {
                self.nav.alert = false;
                self.status("ready")
            }
            return true;
        }
        if input == Input::Scouting
            && (self.nav.arrival.is_some() || self.roster.active())
            && !self.roster.editing()
            && self.nav.discard.is_none()
        {
            self.start_scout(ctx);
            return true;
        }
        if self.nav.arrival.is_some() {
            match input {
                Input::Back => self.workspace_home(ctx),
                Input::Leave => self.close(ctx),
                Input::Language => self.act(ctx, Action::Locale),
                Input::HomeTeam => {
                    self.nav.saved = None;
                    self.dashboard(ctx, None)
                }
                Input::Retry => {
                    let player = match self.nav.arrival {
                        Some(Target::Player(id)) => Some(id),
                        _ => None,
                    };
                    self.dashboard(ctx, player)
                }
                _ => {}
            }
            return true;
        }
        if self.discard_prompt(input) {
            return true;
        }
        if let Input::Tool(tool) = input {
            // A stale shortcut must not escape another page, edit or receipt.
            if self.open && self.pending.is_none() && !self.locked()
                && self.roster.allows_tool(tool) {
                self.workspace_home(ctx);
                self.open_tool(ctx, tool);
            }
            return true;
        }
        match input {
            Input::Back if self.roster.active() && !self.roster.editing() => {
                self.workspace_home(ctx)
            }
            Input::Leave if !self.locked() => self.close(ctx),
            Input::Leave => {}
            _ => return false,
        }
        true
    }

    pub(in crate::client) fn draw_gate(
        &mut self,
        ctx: &mut StableClient<'_>,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.roster.scale = self.roster.fitted(w, h);
        let mut u = Ui::new(self.roster.scale);
        self.gate_card(&mut u, ctx.player_team_id().is_some());
        self.roster.slots = u.buttons.iter().map(|(_, key)| *key).collect();
        u.mount(ctx, actions, None, false)
    }

    fn gate_card(&self, u: &mut Ui, club: bool) {
        let l = self.locale;
        let t = |k| l.text(k);
        u.logo();
        u.panel(318, 267, 1244, 506);
    
        u.left(386, 315, 1000, 42, 21, MINT, t("nav_dashboard"));
        if let Some(id) = self.nav.discard {
            u.left(
                386,
                378,
                1100,
                76,
                34,
                GOLD,
                format!("{}   #{}", t("nav_discard"), id),
            );
            u.left(386, 475, 1100, 54, 24, SOFT, t("nav_local"));
            u.left(386, 533, 1100, 48, 23, GOLD, t("native_shortcuts"));
            u.primary(386, 603, 385, 63, t("rv_resume"), Input::Resume);
            u.button(
                1096,
                603,
                390,
                63,
                t("rv_discard"),
                false,
                Input::ConfirmDiscard,
            );
            return;
        }
        if self.nav.alert {
            u.left(386, 384, 1100, 74, 27, GOLD, &self.status_message);
            u.primary(386, 604, 412, 65, t("nav_resume"), Input::Resume);
            return;
        }
        if self.pending.is_some() {
            u.left(386, 380, 1070, 68, 36, TEXT, t("nav_loading"));
            return;
        }
        let message = match self.nav.arrival {
            Some(Target::Player(id)) => format!("{}   #{}", t("nav_missing"), id),
            Some(Target::Squad(id)) => format!("{}   #{}", t("nav_empty"), id),
            _ => t("nav_unassigned").to_owned(),
        };
        u.left(386, 367, 1106, 70, 35, TEXT, message);
        if !self.status_message.is_empty() {
            u.left(386, 447, 1106, 48, 21, GOLD, &self.status_message);
        }
        u.left(386, 508, 1110, 56, 24, SOFT, t("nav_help"));
        u.button(386, 603, 332, 63, t("ws_title"), false, Input::Back);
        u.primary(999, 306, 250, 51, t("sc_title"), Input::Scouting);
        u.button(735, 603, 234, 63, t("rv_refresh"), false, Input::Retry);
        if club && matches!(self.nav.arrival, Some(Target::Player(_))) {
            u.button(986, 603, 309, 63, t("nav_squad"), false, Input::HomeTeam);
        }
        u.button(1312, 603, 175, 63, t("close"), false, Input::Leave);
        u.button(1270, 306, 215, 51, l.native_name(), false, Input::Language);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Area, Pending};
    use super::*;
    fn state() -> State {
        State {
            open: true,
            ..State::default()
        }
    }
    fn profile(id: usize, team: Option<usize>) -> Box<Snapshot> {
        Box::new(Snapshot {
            id,
            team_id: team,
            members: (0..4)
                .map(|id| Member {
                    id,
                    name: "Twin".into(),
                    skills: [Some(60); 12],
                    ..Member::default()
                })
                .collect(),
            ..Snapshot::default()
        })
    }
    fn waiting(kind: PendingKind) -> Pending {
        Pending {
            serial: 91,
            elapsed_us: 0,
            kind,
        }
    }

    #[test]
    fn startup_is_one_fresh_squad_request_or_an_explicit_athlete() {
        assert!(matches!(
            Target::choose(None, Some(0)).request(),
            Some((
                PendingKind::Roster(None),
                Request::Roster {
                    player: None,
                    club: Some(0),
                    navigating: false
                }
            ))
        ));
        assert!(matches!(
            Target::choose(Some(2), Some(7)).request(),
            Some((
                PendingKind::Roster(Some(2)),
                Request::Roster {
                    player: Some(2),
                    club: None,
                    navigating: false
                }
            ))
        ));
        assert!(Target::choose(None, None).request().is_none());
    }
    #[test]
    fn wrong_team_player_or_absent_rail_member_cannot_open() {
        let mut s = state();
        s.nav.arrival = Some(Target::Squad(8));
        assert!(!s.accept_profile(profile(0, Some(9)), None));
        s.nav.arrival = Some(Target::Player(3));
        assert!(!s.accept_profile(profile(0, Some(8)), None));
        assert!(!s.accept_profile(profile(7, None), None));
        assert!(s.accept_profile(profile(3, None), None));
        assert!(!s.gate());
    }
    #[test]
    fn navigation_remembers_only_ids_and_restores_the_same_team() {
        let mut s = state();
        s.area = Area::Search;
        s.browse.query = "Twin".into();
        s.browse.page = 3;
        s.browse.selection.extend([1, 5, 99]);
        s.accept_profile(profile(2, Some(7)), None);
        s.roster.tab = 1;
        s.roster.compare = Some(3);
        s.remember();
        s.roster = View::default();
        assert_eq!(s.nav.saved.as_ref().unwrap().player, 2);
        let mut new = profile(2, Some(7));
        new.members[2].skills[0] = Some(0);
        assert!(s.accept_profile(new, None));
        assert_eq!(
            s.roster.data.as_ref().unwrap().members[2].skills[0],
            Some(0)
        );
        assert_eq!((s.roster.tab, s.roster.compare), (1, Some(3)));
        assert_eq!(
            (
                s.area,
                s.browse.page,
                s.browse.selection.len(),
                s.browse.query.as_str()
            ),
            (Area::Search, 3, 3, "Twin")
        );
        s.remember();
        s.roster = View::default();
        s.accept_profile(profile(2, Some(8)), None);
        assert_eq!((s.roster.tab, s.roster.compare), (0, None));
    }
    #[test]
    fn departed_peer_never_becomes_the_owner() {
        let mut s = state();
        s.accept_profile(profile(2, Some(7)), None);
        s.roster.compare = Some(3);
        s.remember();
        s.roster = View::default();
        let mut new = profile(2, Some(7));
        new.members.pop();
        s.accept_profile(new, None);
        assert_eq!(s.roster.compare, None);
        assert_eq!(s.roster.data.unwrap().id, 2);
    }
    #[test]
    fn cancelled_read_or_closed_window_rejects_late_profiles() {
        let mut s = state();
        s.pending = Some(waiting(PendingKind::Roster(Some(2))));
        s.nav.arrival = Some(Target::Player(2));
        assert!(s.accepts(91));
        s.cancel_read();
        s.open = false;
        assert!(!s.accepts(91));
        assert!(!s.accept_profile(profile(2, None), None));
        assert!(!s.gate());
        assert!(!s.roster.active());
    }
    #[test]
    fn closing_or_retargeting_a_draft_is_blocked_and_failure_keeps_values() {
        let mut s = state();
        s.accept_profile(profile(2, Some(7)), None);
        s.roster.handle(Input::Edit);
        s.roster.handle(Input::Step(0, true));
        assert!(s.locked());
        assert!(s.roster.bookmark().is_none());
        for k in [
            Input::Page(true),
            Input::Player(1),
            Input::Back,
            Input::Leave,
        ] {
            assert_eq!(s.roster.handle(k), None)
        }
        s.pending = Some(waiting(PendingKind::RosterPreview));
        s.request_failed("stale_preview");
        assert!(s.nav.alert && s.locked());
        assert!(s.roster.apply_target().is_none());
        let Some(Request::DraftPreview { drafts }) = s.roster.preview() else {
            panic!()
        };
        assert_eq!(
            (drafts[0].0.id, &drafts[0].0.after),
            (2, &serde_json::json!(61))
        );
    }
    #[test]
    fn no_late_write_or_undo_crosses_a_career_reset() {
        let mut s = state();
        s.accept_profile(profile(1, Some(7)), None);
        s.roster.undo = Some((1, 32));
        s.remember();
        s.pending = Some(waiting(PendingKind::RosterUndo(1)));
        assert!(s.locked());
        s.cancel_read();
        assert!(s.accepts(91));
        let fresh = State {
            locale_override: s.locale_override,
            compact: s.compact,
            ..Default::default()
        };
        assert!(!fresh.accepts(91));
        assert!(fresh.nav.saved.is_none() && fresh.roster.undo.is_none());
        assert!(!fresh.roster.active());
    }
    #[test]
    fn discard_requires_a_distinct_slot_bound_to_the_same_player() {
        let mut s = state();
        s.accept_profile(profile(2, None), None);
        s.roster.handle(Input::Edit);
        s.roster.handle(Input::Step(0, true));
        assert!(s.discard_prompt(Input::Discard));
        for input in [
            Input::Leave,
            Input::Back,
            Input::Discard,
            Input::Apply,
            Input::Undo,
        ] {
            assert!(s.discard_prompt(input));
            assert!(s.gate() && s.roster.draft.is_some());
        }
        let mut u = Ui::new(1.);
        s.gate_card(&mut u, true);
        assert_eq!(
            u.buttons.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
            [Input::Resume, Input::ConfirmDiscard]
        );
        s.discard_prompt(Input::Resume);
        assert!(s.roster.preview().is_some());
        s.discard_prompt(Input::Discard);
        s.discard_prompt(Input::ConfirmDiscard);
        assert!(!s.gate() && s.roster.draft.is_none() && s.roster.active());
    }
    #[test]
    fn a_failed_player_switch_offers_recovery_without_a_live_target() {
        let mut s = state();
        s.accept_profile(profile(2, Some(7)), None);
        s.pending = Some(waiting(PendingKind::Roster(Some(3))));
        s.request_failed("request_timeout");
        assert!(!s.roster.active() && !s.accepts(91));
        assert_eq!(s.nav.arrival, Some(Target::Player(3)));
        assert_eq!(s.nav.saved.unwrap().player, 2);
    }
    #[test]
    fn localized_loading_and_recovery_have_only_safe_slots() {
        for locale in Locale::ALL {
            let mut s = state();
            s.locale = locale;
            for target in [Target::Player(2), Target::Squad(0), Target::Unassigned] {
                s.nav.arrival = Some(target);
                for scale in [0.67, 0.71, 1.] {
                    let mut u = Ui::new(scale);
                    s.gate_card(&mut u, true);
                    for input in [
                        Input::Retry,
                        Input::Leave,
                        Input::Back,
                        Input::Scouting,
                        Input::Language,
                    ] {
                        assert!(u.buttons.iter().any(|(_, k)| *k == input))
                    }
                    assert_eq!(
                        u.buttons.len(),
                        5 + usize::from(matches!(target, Target::Player(_)))
                    );
                    let mut busy = Ui::new(scale);
                    s.pending = Some(waiting(PendingKind::Roster(None)));
                    s.gate_card(&mut busy, true);
                    assert!(busy.buttons.is_empty());
                    s.pending = None;
                }
            }
        }
    }
}

impl State {
    pub(super) fn rail_club(&self) -> Option<usize> {
        self.nav.saved.as_ref().and_then(|s| s.team)
    }
    pub(super) fn rail_footer(&self, u: &mut Ui) {
        if let Some(s)=self.nav.saved.as_ref() {
            if let Some(team)=s.team {
                u.club_foot(team,&s.club_label,s.crest.as_deref(),&date(self.roster.date));
            }
        }
    }
    pub(super) fn side_destination(&mut self,ctx:&mut StableClient<'_>,port:Port) {
        if !self.in_studio() || self.pending.is_some() || self.review.is_some()
            || self.performance_review || self.studio.confirm.is_some() || !self.staged.is_empty() {
            return;
        }
        self.status("ready");
        match port {
            Port::Roster=>self.dashboard(ctx,None),
            Port::Scout=>self.start_scout(ctx),
            Port::Overview=>self.workspace_home(ctx),
            Port::Club=>if let Some(id)=self.rail_club() {self.open_club(ctx,id)},
            Port::Page(tool)=>self.open_tool(ctx,tool),
        }
    }
}
