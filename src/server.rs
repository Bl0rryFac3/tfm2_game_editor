mod support;
mod roster_review;
mod club_review;
mod continuity;
use continuity::{Parties, WageRule};
mod office;
mod bulk_review;
mod staff_review;
pub(crate) mod negotiation;
mod timing;
mod receipt;
mod renewals;
pub(crate) mod employment;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use mod_api_stable::{CommandResultV1, RecordKindV1, StableCommand, StableServerCtx, StableServerExtension};
use serde_json::{Value, json};

use crate::protocol::{
    decode_request, MovePlan, BrowseFilters, BrowseSort, Change, Edit, EditScope, RecordId, RecordKind,
    RecordSummary, Request, Response, Section, SectionBatchAction, COMMAND, EVENT, PAGE_SIZE,
    PREVIEW_PAGE_SIZE,
};
use crate::economy::{SalaryBounds, TransferQuote};
use crate::records;
use crate::roster_browse::{BrowsePage, RosterIndex};
use crate::signing_policy::{self, SigningPolicy};

const MAX_EDITS: usize = 40_000;
const INDEX_MAX_AGE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct EditorServer {
    state: Mutex<EditorState>,
    roster_index_stale: AtomicBool,
    watching: AtomicBool,
    signing_policy_active: AtomicBool,
}

#[derive(Default)]
struct EditorState {
    assist:support::Engine,
    office: Option<office::Anchor>,
    group: Option<bulk_review::Snapshot>,
    next_token: u64,
    signing_policy: Option<SigningPolicy>,
    event_cursor: u64,
    preview: Option<Preview>,
    undo: Option<EditBatch>,
    undo_token: u64,
    members: Option<crate::roster::Membership>,
    index: BTreeMap<RecordKind, RosterIndex>,
}

struct Preview {
    employment: Option<employment::History>,
    pay: Option<WageRule>,
    review_page: usize,
    staff: Option<Box<crate::staff::Plan>>,
    movement: Option<(MovePlan, Option<SigningPolicy>)>,
    token: u64,
    changes: Vec<Change>,
    operation: Operation,
    affected: usize,
}

type StoredZeros = BTreeSet<(RecordId, String)>;

enum ScopeGuard {
    Office(office::Guard),
    Group(bulk_review::Guard),
    Club(club_review::Guard),
    Staff { before: crate::staff::Profile, after: crate::staff::Profile },
}
impl ScopeGuard {
    fn check(&self, ctx: &StableServerCtx<'_>, undo: bool) -> Result<(),String> {
        match self {
            Self::Group(g) => g.check(ctx, undo),
            Self::Club(g) => g.check(ctx, undo),
            Self::Office(g) => g.check(ctx,undo),
            Self::Staff { before, after } => {
                let expected = if undo { after } else { before };
                let current = staff_review::read(ctx, crate::staff::Selection::Person(expected.id))?;
                if current.profile != *expected { return Err("stale_preview".into()); }
                Ok(())
            }
        }
    }
}
// The same wage field is editable by several screens. Preserve the origin
// across Apply instead of inferring the Undo route from the field names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BatchSource { General, Economy }

struct EditBatch {
    source: BatchSource,
    scope: Option<Box<ScopeGuard>>,
    zeros: StoredZeros,
    roster: Option<roster_review::Guard>,
    edits: Vec<Edit>,
    renewals: Vec<renewals::Renewal>,
    targets: Vec<Target>,
}

// Keep the employer for each athlete or staff member and the exact reviewed
// contract for term edits. Identical wages alone cannot identify a signing.
struct Target {
    employment: Option<employment::History>,
    pay_name: Option<String>,
    floors: BTreeMap<String, Option<Value>>,
    kind: RecordKind,
    id: RecordId,
    team: Option<RecordId>,
    contract: Option<(Value, Value)>,
}

impl Target {
    fn check(&self, ctx: &StableServerCtx<'_>, undo: bool) -> Result<(), String> {
        let document = records::read_document(ctx, self.kind, self.id)?;
        if let Some(history) = &self.employment { history.check(&document)?; }
        if let Some(name) = &self.pay_name {
            let current = records::display_name(document["name"].as_str().map(str::to_owned), self.id);
            if current != *name { return Err("stale_preview".into()); }
        }
        for (champ, floor) in &self.floors {
            if document["champion_proficiency"][champ].get("floor") != floor.as_ref() {
                return Err("stale_preview".into());
            }
        }
        let current = &document["contract"];
        let team = current["InContract"]["team_id"].as_u64().and_then(|n| n.try_into().ok());
        if team != self.team || self.contract.as_ref().is_some_and(|(before, after)| {
            current != if undo { after } else { before }
        }) {
            return Err("stale_preview".into());
        }
        Ok(())
    }
}

enum Operation {
    Edits(EditBatch),
    Offer { athlete: RecordId, team: RecordId, before: Value, after: Value },
    Release { kind: RecordKind, id: RecordId, contract: Value, lineup: Option<LineupChange> },
    StaffMove { staff: RecordId, team: RecordId, contract: Value, role: String },
    Transfer { athlete: RecordId, team: RecordId, quote: TransferQuote, parties: Box<Parties>, lineup: Option<LineupChange> },
}

impl StableServerExtension for EditorServer {
    fn on_server_start(&self, ctx: &mut StableServerCtx<'_>) {
        if let Ok(mut state) = self.state.lock() {
            state.assist = support::Engine::default();
            self.watching.store(false, Ordering::Release);
            state.preview = None;
            state.group = None;
            state.office = None;
            state.undo = None;
            state.clear_browse();
            state.signing_policy = signing_policy::load(ctx);
            state.event_cursor = if state.signing_policy.is_some() {
                ctx.management_events_after(0).last().map_or(0, |event| event.seq)
            } else {
                0
            };
            self.signing_policy_active.store(state.signing_policy.is_some(), Ordering::Release);
        }
    }

    fn before_management_tick(&self,ctx:&mut StableServerCtx<'_>){
        if self.watching.load(Ordering::Acquire) {
            if let Ok(mut state)=self.state.lock(){ state.assist.before(ctx); }
        }
    }

    fn after_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
        self.roster_index_stale.store(true, Ordering::Release);
        if self.watching.load(Ordering::Acquire) {
            if let Ok(mut state)=self.state.lock(){
                match state.assist.after(ctx){
                    Ok(false)=>{},
                    Ok(true)=>{state.preview=None;state.clear_browse();}
                    Err(e)=>{state.preview=None;state.clear_browse();if e=="rollback_failed_restore_backup"{state.undo=None;}}
                }
                self.watching.store(state.assist.running(), Ordering::Release);
            }
        }
        if !self.signing_policy_active.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut state) = self.state.lock() {
            state.apply_signing_policy(ctx);
        }
    }

    fn handle_command(
        &self,
        ctx: &mut StableServerCtx<'_>,
        command: &StableCommand<'_>,
    ) -> CommandResultV1 {
        if command.command != COMMAND {
            return CommandResultV1::Pass;
        }
        let Some((serial, request)) = decode_request(command.payload) else {
            return CommandResultV1::Handled;
        };

        let timer = timing::Timer::begin(&request);
        let owner = command.sender_team_id.or_else(|| {
            command.sender_player_id.and_then(|actor| ctx.player_team_id(actor))
        });
        let reply = self.state.lock().map(|mut state| {
                if self.roster_index_stale.swap(false, Ordering::AcqRel) {
                    state.time_advanced();
                }
                let response = state.reply(ctx, request, owner, serial);
                self.watching.store(state.assist.running(), Ordering::Release);
                self.signing_policy_active.store(state.signing_policy.is_some(), Ordering::Release);
                response
            }).unwrap_or_else(|_| crate::protocol::Reply {
                serial, report: None, response: Response::Error("editor_unavailable".into()),
            });
        if let Ok(bytes) = serde_json::to_vec(&reply) {
            ctx.emit_event(command.reply_target(), EVENT, &bytes);
        }
        drop(timer);
        CommandResultV1::Handled
    }
}

impl EditorState {
    #[cfg(test)]
    fn handle(&mut self, ctx: &mut StableServerCtx<'_>, request: Request) -> Result<Response, String> {
        self.handle_owned(ctx, request, None)
    }

    fn handle_owned(&mut self, ctx: &mut StableServerCtx<'_>, request: Request, owner: Option<RecordId>) -> Result<Response, String> {
        let result = self.dispatch(ctx, request, owner);
        if let Err(reason) = &result {
            if matches!(reason.as_str(), "rollback_failed_restore_backup" | "readback_mismatch_restore_failed") {
                self.assist.lock_after_failure();
                // Never let an older undo overwrite a career of uncertain state.
                self.preview = None;
                self.undo = None;
                self.clear_browse();
            }
        }
        result
    }

    fn dispatch(&mut self, ctx: &mut StableServerCtx<'_>, request: Request, owner: Option<RecordId>) -> Result<Response, String> {
        match request {
            Request::Support(id,cmd)=>self.support(ctx,id,owner,cmd),
            Request::OfficeRead(subject)=>self.office_read(ctx,subject,owner),
            Request::OfficePreview(plan)=>self.office_preview(ctx,*plan,owner),
            Request::OfficePage{token,page}=>self.office_page(token,page),
            Request::OfficeConfirm{token,plan,acknowledged}=>self.office_confirm(ctx,token,*plan,acknowledged,owner),
            Request::OfficeUndo{token,subject,count}=>self.office_undo(ctx,token,subject,count,owner),
            Request::Group(ids) => self.group_open(ctx,ids),
            Request::GroupPreview(plan) => self.group_preview(ctx,plan),
            Request::GroupPage {token,page} => self.group_page(token,page),
            Request::GroupConfirm {token,plan} => self.group_confirm(ctx,token,plan,owner),
            Request::GroupUndo {token,ids} => self.group_undo(ctx,token,ids,owner),
            Request::StaffCard(selection) => staff_review::read(ctx, selection).map(|r| Response::StaffCard(Box::new(r))),
            Request::StaffDestinations { staff } => self.staff_destinations(ctx, staff),
            Request::StaffPreview(plan) => self.staff_preview(ctx, plan, owner),
            Request::StaffConfirm { token, plan } => {
                let p = self.preview.as_ref().filter(|p| p.token == token).ok_or("preview_expired")?;
                if p.staff.as_ref() != Some(&plan) { return Err("stale_preview".into()); }
                if let Err(error) = staff_review::check(ctx, &plan) {
                    self.preview = None;
                    return Err(error);
                }
                self.apply(ctx, token, owner)
            }
            Request::StaffUndo { staff, token } => {
                if self.undo_token != token || !matches!(self.undo.as_ref().and_then(|b| b.scope.as_deref()),
                    Some(ScopeGuard::Staff { before, .. }) if before.id == staff) {
                    return Err("nothing_to_undo".into());
                }
                self.undo(ctx, owner)
            }
            Request::Club { team } => club_review::read(ctx, team).map(|r| Response::Club(Box::new(r))),
            Request::ClubDraft { baseline, inputs } => self.club_preview(ctx, baseline, inputs),
            Request::ClubUndo { team, token } => {
                if self.undo_token != token || !matches!(self.undo.as_ref().and_then(|b| b.scope.as_deref()), Some(ScopeGuard::Club(g)) if g.team == team) {
                    return Err("nothing_to_undo".into());
                }
                self.undo(ctx, owner)
            }
            Request::Archive { league } => crate::archive::read(ctx, league).map(Response::Archive),
            Request::Fixtures {player} => Ok(Response::Fixtures { player,games:crate::fixtures::list(ctx,player)? }),
            Request::RosterClubs {player} => {
                let mut clubs:Vec<_>=self.roster_index(ctx,RecordKind::Team)?.records.iter()
                    .map(|r|(r.id,r.name.clone())).collect();
                clubs.sort_by_cached_key(|(_,name)|name.to_lowercase());
                Ok(Response::RosterClubs {player,clubs})
            }
            Request::RosterMove {plan,agreement} => self.roster_move(ctx,plan,agreement),
            Request::ConfirmMove {token,plan} => {
                let preview=self.preview.as_ref().filter(|p|p.token==token).ok_or("preview_expired")?;
                if preview.movement.as_ref()!=Some(&(plan.clone(),self.signing_policy)){
                    return Err("stale_preview".into())
                }
                if let Some((team,ref name))=plan.destination{
                    if &records::detail(ctx,RecordKind::Team,team)?.summary.name!=name{
                        return Err("stale_preview".into())
                    }
                }
                self.apply(ctx,token,owner)
            }
            Request::RosterClauses { player, club, agreement, edits, fixture } => {
                self.preview = None;
                // Status lives on the player. Incentives live inside the signed
                // agreement and must be restored in their original array order.
                let status = edits.len()==1 && edits[0].key=="contract.squad_status";
                if !status && edits.iter().any(|e| crate::economy::BonusClause::for_key(&e.key).is_none()) {
                    return Err("field_unavailable".into());
                }
                self.roster_preview(ctx, player, Some(club), agreement, edits, Vec::new(), fixture)
            }
            Request::RosterDraft { edits, .. } if edits.iter().any(|e| e.key=="contract.squad_status" || crate::economy::BonusClause::for_key(&e.key).is_some()) => {
                self.preview = None;
                Err("field_unavailable".into())
            }
            Request::RosterDraft { player, club, agreement, edits, floors } =>
                self.roster_preview(ctx, player, club, agreement, edits, floors, None),
            Request::RosterPage { token, page } => self.roster_page(token, page),
            Request::Roster { player, club, navigating } => {
                if !navigating { self.members = None; }
                crate::roster::snapshot(ctx, player, club.or(owner), &mut self.members).map(|data| Response::Roster(Box::new(data)))
            }
            Request::List { kind, query, page } => {
                let index = self.roster_index(ctx, kind)?;
                let BrowsePage { page, pages, total, records, .. } = index.page(
                    &query, &BrowseFilters::default(), BrowseSort::Name, page, PAGE_SIZE, &BTreeSet::new(),
                );
                Ok(Response::List { kind, query, page, pages, total, records })
            }
            Request::Browse { refresh, kind, query, page, page_size, filters, sort, selected } => {
                // Explicit Refresh bypasses the editor's 15-second snapshot.
                // It does not invalidate any screens owned by the game.
                if refresh { self.clear_browse(); }
                let index = self.roster_index(ctx, kind)?;
                let selected: BTreeSet<_> = selected.into_iter().collect();
                let BrowsePage { page, pages, total, records, hidden_selected } = index.page(
                    &query, &filters, sort, page, page_size.unwrap_or(PAGE_SIZE), &selected,
                );
                Ok(Response::Browse { kind, query, page, pages, total, records, hidden_selected })
            }
            Request::Detail { kind, id } => {
                let mut detail = records::detail(ctx, kind, id)?;
                if kind == RecordKind::Team {
                    let roster: Vec<_> = self.roster_index(ctx, RecordKind::Athlete)?.records.iter()
                        .filter(|row| row.team_id == Some(id)).map(|row| row.id).collect();
                    detail.fields.extend(team_averages(ctx, &roster));
                    if owner != Some(id) {
                        for field in &mut detail.fields {
                            if owner_only_field(&field.key) {
                                field.editable = false;
                            }
                        }
                    }
                    let payroll = |index: &RosterIndex| index.records.iter()
                        .filter(|row| row.team_id == Some(id))
                        .filter_map(|row| row.salary)
                        .sum::<f64>() * 52.0;
                    let players = payroll(self.roster_index(ctx, RecordKind::Athlete)?);
                    let staff = payroll(self.roster_index(ctx, RecordKind::Staff)?);
                    let combined = players + staff;
                    let budget = detail.fields.iter().find(|field| field.key == "team.salary_budget")
                        .and_then(|field| field.value.as_f64()).filter(|amount| *amount > 0.0);
                    for (key, value) in [("team.player_payroll", Some(players)), ("team.staff_payroll", Some(staff)),
                        ("team.combined_payroll", Some(combined)),
                        ("team.payroll_budget_percent", budget.map(|budget| 100.0 * combined / budget))]
                    {
                        if let Some(value) = value.filter(|value| value.is_finite()) {
                            detail.fields.push(records::read_only_field(Section::Team, key, json!(value)));
                        }
                    }
                }
                Ok(Response::Detail(detail))
            }
            Request::Preview { edits } => {
                self.preview = None;
                check_owner(&edits, owner)?;
                self.preview_edits(ctx, edits)
            }
            Request::DraftPreview { drafts } => {
                self.preview = None;
                let mut expected = BTreeMap::new();
                let mut edits = Vec::with_capacity(drafts.len());
                for (edit, team) in drafts {
                    if expected.insert((edit.kind, edit.id), team).is_some_and(|old| old != team) {
                        return Err("stale_preview".into());
                    }
                    edits.push(edit);
                }
                check_owner(&edits, owner)?;
                self.preview_batch(ctx, edits, Vec::new(), Some(&expected), BatchSource::General, false)
            }
            Request::BulkPreview { kind, ids, key, after } => {
                self.preview = None;
                let ids = ids.into_iter().collect::<BTreeSet<_>>();
                if owner_only_field(&key) && (kind != RecordKind::Team || ids.iter().any(|id| Some(*id) != owner)) {
                    return Err("owner_team_required".into());
                }
                if ids.len() > MAX_EDITS {
                    return Err("too_many_edits".into());
                }
                let mut edits = Vec::with_capacity(ids.len());
                for id in ids {
                    let record = records::detail_for_edits(ctx, kind, id, key.starts_with("language."))?;
                    let field = record.fields.into_iter()
                        .find(|field| field.key == key && field.editable)
                        .ok_or("bulk_field_unavailable")?;
                    edits.push(Edit { kind, id, key: key.clone(), before: field.value, after: after.clone() });
                }
                self.preview_edits(ctx, edits)
            }
            Request::SectionPreview { kind, scope, section, action } => {
                self.preview_section(ctx, kind, scope, section, action, None)
            }
            Request::MasteryPreview { scope, keys, action } => {
                self.preview = None;
                let keys: BTreeSet<_> = keys.into_iter().collect();
                if keys.is_empty() || keys.iter().any(|key| !key.starts_with("mastery.")) {
                    return Err("bulk_field_unavailable".into());
                }
                self.preview_section(ctx, RecordKind::Athlete, scope, Section::Mastery, action, Some(&keys))
            }
            Request::SalaryPreview { min, max } => self.preview_pay(ctx,
                WageRule { scope: None, min, max, renewals_only: false }, BatchSource::General),
            Request::ScopedSalaryPreview { min, max, scope } => self.preview_pay(ctx,
                WageRule { scope, min, max, renewals_only: false }, BatchSource::Economy),
            Request::RenewalPreview { min, max, scope } => self.preview_pay(ctx,
                WageRule { scope, min, max, renewals_only: true }, BatchSource::Economy),
            Request::OfferRead { athlete } => {
                let agreement = records::player_contract(ctx, athlete)?;
                Ok(Response::OfferInfo(Box::new(crate::protocol::OfferContext {
                    athlete, owner, agreement, policy: self.signing_policy,
                })))
            }
            Request::WorkspaceTransfer { basis, team, fee } => {
                self.preview = None;
                if basis.owner != owner || basis.policy != self.signing_policy
                    || basis.agreement != records::player_contract(ctx, basis.athlete)? {
                    return Err("stale_preview".into());
                }
                self.preview_transfer(ctx, basis.athlete, team, fee)
            }
            Request::TransferPreview { athlete, team } => self.preview_transfer(ctx, athlete, team, None),
            Request::ClubOffer { athlete, club, agreement, action, policy } => {
                self.preview = None;
                if Some(club)!=owner || policy!=self.signing_policy || records::player_contract(ctx,athlete)? != agreement {
                    return Err("stale_preview".into());
                }
                self.handle_owned(ctx,Request::OfferPreview { athlete, action },owner)
            }
            Request::OfferPreview { athlete, action } => {
                self.preview = None;
                let team = owner.ok_or("owner_team_required")?;
                let before = records::player_contract(ctx, athlete)?;
                let player = records::detail(ctx, RecordKind::Athlete, athlete)?.summary;
                let (after, changes) = negotiation::propose(&before, team, &player.name, action, self.signing_policy)?;
                self.review_employment(ctx, athlete, Operation::Offer { athlete, team, before, after }, changes)
            }
            Request::ReleasePreview { kind, id } => {
                self.preview = None;
                let contract = roster_contract(ctx, kind, id)?;
                let team = releasable_team(&contract)?;
                let member = records::detail(ctx, kind, id)?.summary;
                let club = records::detail(ctx, RecordKind::Team, team)?.summary;
                let lineup = outgoing_lineup(ctx, team, kind, id)?;
                let mut changes = vec![Change { name: member.name.clone(), label: "release_contract".into(),
                    before: json!(club.name), after: json!("FreeAgent") }];
                if let Some(slot) = &lineup {
                    changes.push(Change { name: format!("#{} {}", slot.team, club.name), label: "release_lineup".into(),
                        before: json!(member.name), after: Value::Null });
                }
                let op = Operation::Release { kind, id, contract, lineup };
                if kind == RecordKind::Athlete { self.review_employment(ctx, id, op, changes) }
                else { Ok(self.store_preview(op, changes)) }
            }
            Request::WorkspaceStaff { staff, employer, team } => {
                self.preview = None;
                if staff_contract(ctx,staff)?["InContract"]["team_id"].as_u64() != Some(employer as u64) {
                    return Err("stale_preview".into());
                }
                self.handle_owned(ctx,Request::StaffMovePreview { staff, team },owner)
            }
            Request::StaffMovePreview { staff, team } => {
                self.preview = None;
                let member = records::detail(ctx, RecordKind::Staff, staff)?.summary;
                let destination = records::detail(ctx, RecordKind::Team, team)?.summary;
                let contract = staff_contract(ctx, staff)?;
                let (previous, _) = moved_staff_contract(&contract, team)?;
                let role = staff_role(ctx, staff)?;
                check_staff_destination(ctx, staff, team, &role)?;
                let source = records::detail(ctx, RecordKind::Team, previous)?.summary;
                // Assignments belong to the club. Report the role being moved
                // without cancelling a dispatch or changing training or tiers.
                let label = match role.as_str() {
                    "Scouter" => "transfer_scout",
                    "Analyst" => "transfer_analyst",
                    "TrainingCoach" => "transfer_training_coach",
                    _ => "transfer",
                };
                let change = Change { name: member.name, label: label.into(),
                    before: json!(source.name), after: json!(destination.name) };
                Ok(self.store_preview(Operation::StaffMove { staff, team, contract, role }, vec![change]))
            }
            Request::PaidTransferPreview { athlete, team, fee } => self.preview_transfer(ctx, athlete, team, Some(fee)),
            Request::PreviewPage { token, page } => {
                let preview = self.preview.as_mut().filter(|p| p.token == token)
                    .ok_or("preview_expired")?;
                if !preview.paged_review() || page >= preview.page_count()
                    || page.abs_diff(preview.review_page) != 1
                {
                    return Err("review_incomplete".into());
                }
                preview.review_page = page;
                Ok(preview.response(page))
            }
            Request::Apply { token } => self.reviewed_apply(ctx, token, owner, false),
            Request::ConfirmReview { token } => self.reviewed_apply(ctx, token, owner, true),
            // The roster button must never reverse another player's edit or a
            // more recent batch from the workspace, even for the same ID.
            Request::RosterUndo { player, token } => {
                let batch = self.undo.as_ref().ok_or("nothing_to_undo")?;
                if token != self.undo_token || batch.scope.is_some() || batch.edits.is_empty() || !batch.edits.iter().all(|e| {
                    e.kind == RecordKind::Athlete && e.id == player &&
                    (batch.roster.is_some() || e.key.strip_prefix("stat.").is_some_and(|k| records::PLAYER_STATS.contains(&k)))
                }) {
                    return Err("nothing_to_undo".into());
                }
                self.undo(ctx, owner)
            }
            Request::WageUndo {token} => {
                let b = self.undo.as_ref().ok_or("nothing_to_undo")?;
                if b.source != BatchSource::Economy || self.undo_token != token || b.scope.is_some() || b.roster.is_some() || b.edits.is_empty() ||
                    b.edits.iter().any(|e| e.kind != RecordKind::Athlete || e.key != records::WAGE_KEY) {
                    return Err("nothing_to_undo".into());
                }
                self.undo(ctx,owner)
            }
            Request::ComparePolicy {expected,next} => {
                if expected != self.signing_policy {return Err("stale_preview".into())}
                self.handle_owned(ctx,Request::SetSigningPolicy(next),owner)
            }
            Request::Undo => {
                // Subject- and token-bound history must use its owning screen.
                if self.undo.as_ref().is_some_and(|b| b.source == BatchSource::Economy || b.roster.is_some() || b.scope.is_some()) {
                    return Err("nothing_to_undo".into());
                }
                self.undo(ctx, owner)
            }
            Request::GetSigningPolicy => Ok(Response::SigningPolicy(self.signing_policy)),
            Request::SetSigningPolicy(policy) => {
                signing_policy::save(ctx, policy)?;
                // A setting change applies only to events emitted after this command.
                if policy.is_some() {
                    self.event_cursor = ctx.management_events_after(self.event_cursor)
                        .last().map_or(self.event_cursor, |event| event.seq);
                }
                self.signing_policy = policy;
                // The wage shown in an outstanding transfer review is now out of date.
                if matches!(self.preview.as_ref().map(|p| &p.operation), Some(Operation::Transfer { .. } | Operation::Offer { .. })) {
                    self.preview = None;
                }
                Ok(Response::SigningPolicy(policy))
            }
        }
    }

    fn apply_signing_policy(&mut self, ctx: &mut StableServerCtx<'_>) {
        let Some(policy) = self.signing_policy else { return; };
        for event in ctx.management_events_after(self.event_cursor) {
            self.event_cursor = event.seq;
            if let Some(edit) = policy.edit_for_event(ctx, &event) {
                if let Err(error) = apply_edits(ctx, &[edit]) {
                    eprintln!("[Game Editor] Post-transfer wage adjustment failed: {error}");
                }
            }
        }
    }

    // Consume the tick flag before dispatch, even when no watched field moved.
    // Keep exact Undo, recovery and active rules, including their Stop action.
    fn time_advanced(&mut self) {
        self.preview = None;
        self.assist.expire_start();
        self.clear_browse();
    }

    fn clear_browse(&mut self) {
        self.members = None;
        self.index.clear();
    }

    fn roster_index(&mut self, ctx: &StableServerCtx<'_>, kind: RecordKind) -> Result<&mut RosterIndex, String> {
        if self.index.get(&kind).is_none_or(|index| index.read_at.elapsed() >= INDEX_MAX_AGE) {
            self.index.insert(kind, RosterIndex::new(records::list(ctx, kind)?));
        }
        self.index.get_mut(&kind).ok_or_else(|| "record_unavailable".into())
    }

    fn preview_section(&mut self, ctx: &StableServerCtx<'_>, kind: RecordKind, scope: EditScope,
        section: Section, action: SectionBatchAction, keys: Option<&BTreeSet<String>>) -> Result<Response, String>
    {
        self.preview = None;
        if !matches!((kind, section), (RecordKind::Athlete, Section::Stats | Section::Mastery)
            | (RecordKind::Staff, Section::Staff) | (RecordKind::Team, Section::Team))
            || matches!((section, action), (Section::Team, SectionBatchAction::Max | SectionBatchAction::Adjust(_)))
        {
            return Err("unsupported_bulk_group".into());
        }
        let mut edits = Vec::new();
        for id in scope_ids(ctx, kind, scope)? {
            let mut fields = records::batch_fields(ctx, kind, id, section)?;
            if let Some(keys) = keys {
                fields.retain(|field| keys.contains(&field.key));
                if fields.len() != keys.len() { return Err("bulk_field_unavailable".into()); }
            }
            if fields.is_empty() {
                return Err("bulk_field_unavailable".into());
            }
            for field in fields {
                let (min, max) = field.min.zip(field.max).ok_or("bulk_field_unavailable")?;
                let value = match action {
                    SectionBatchAction::Max => max,
                    SectionBatchAction::Set(value) if (min..=max).contains(&value) => value,
                    SectionBatchAction::Set(_) => return Err("bulk_value_out_of_range".into()),
                    SectionBatchAction::Adjust(delta) => {
                        let current = field.value.as_i64().ok_or("bulk_field_unavailable")?;
                        if !(min..=max).contains(&current) {
                            return Err("bulk_value_out_of_range".into());
                        }
                        current.saturating_add(delta).clamp(min, max)
                    }
                };
                edits.push(Edit { kind, id, key: field.key, before: field.value, after: json!(value) });
                if edits.len() > MAX_EDITS {
                    return Err("too_many_edits".into());
                }
            }
        }
        self.preview_edits(ctx, edits)
    }

    fn review_employment(&mut self, ctx: &StableServerCtx<'_>, player: RecordId,
        operation: Operation, changes: Vec<Change>) -> Result<Response, String> {
        let history = employment::History::review(ctx, player)?;
        let reply = self.store_preview(operation, changes);
        self.preview.as_mut().ok_or("preview_expired")?.employment = Some(history);
        Ok(reply)
    }

    fn store_preview(&mut self, operation: Operation, changes: Vec<Change>) -> Response {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let affected = match &operation {
            Operation::Edits(batch) => batch.edits.iter().map(|edit| (edit.kind, edit.id)).collect::<BTreeSet<_>>().len(),
            Operation::Release { lineup: Some(_), .. } | Operation::Transfer { lineup: Some(_), .. } => 2,
            Operation::Offer { .. } | Operation::Release { .. } | Operation::Transfer { .. } | Operation::StaffMove { .. } => 1,
        };
        let preview = Preview { employment: None, pay: None, review_page: 0, staff: None, movement: None, token: self.next_token, changes, operation, affected };
        let response = preview.response(0);
        self.preview = Some(preview);
        response
    }

    fn preview_edits(
        &mut self,
        ctx: &StableServerCtx<'_>,
        edits: Vec<Edit>,
    ) -> Result<Response, String> {
        self.preview_batch(ctx, edits, Vec::new(), None, BatchSource::General, false)
    }

    fn preview_batch(
        &mut self,
        ctx: &StableServerCtx<'_>,
        mut edits: Vec<Edit>,
        renewals: Vec<renewals::Renewal>,
        expected: Option<&BTreeMap<(RecordKind, RecordId), Option<RecordId>>>,
        source: BatchSource,
        reviewed_clauses: bool,
    ) -> Result<Response, String> {
        self.preview = None;
        if !reviewed_clauses && (crate::fixtures::touched(&edits)
            || edits.iter().any(|e| matches!(e.key.as_str(), crate::economy::LEAGUE | crate::economy::RANK)
                && (e.before.is_null() || e.after.is_null()))) {
            return Err("field_unavailable".into());
        }
        edits.retain(|edit| edit.before != edit.after);
        if edits.len() > MAX_EDITS {
            return Err("too_many_edits".into());
        }

        let mut targets = Vec::new();
        let mut changes = Vec::with_capacity(edits.len());
        // Group keys by record so a player's complete data is only read once in preview.
        edits.sort_by_key(|edit| (edit.kind, edit.id, records::write_order(edit)));
        for batch in edits.chunk_by_mut(|first, second| (first.kind, first.id) == (second.kind, second.id)) {
            let first = &batch[0];
            let with_communication = batch.iter().any(|entry| entry.key.starts_with("language."));
            let record = records::detail_for_edits(ctx, first.kind, first.id, with_communication)?;
            if expected.and_then(|map| map.get(&(first.kind, first.id))).is_some_and(|t| *t != record.summary.team_id) {
                return Err("stale_preview".into());
            }
            let mut floors = BTreeMap::new();
            let mastery = batch.iter().any(|e| e.key.starts_with("mastery."))
                .then(|| records::read_document(ctx, first.kind, first.id)).transpose()?;
            let start = changes.len();
            let mut keys = BTreeSet::new();
            for edit in &mut *batch {
                if !keys.insert(records::canonical_key(&edit.key)) {
                    return Err("duplicate_edit".into());
                }
                let field = record.fields.iter().find(|field| field.key == edit.key)
                    .ok_or("field_unavailable")?;
                if let (Some(doc), Some(champ)) = (&mastery, edit.key.strip_prefix("mastery.")) {
                    let floor = doc["champion_proficiency"][champ].get("floor").cloned();
                    if floor.as_ref().map_or(Some(0), Value::as_i64) != field.min {return Err("stale_preview".into());}
                    floors.insert(champ.to_owned(), floor);
                }
                let after = records::preview_value(field, edit)?;
                edit.before = field.value.clone();
                edit.after = after.clone();
                if after != field.value {
                    changes.push(Change {
                        name: record.summary.name.clone(),
                        label: if renewals.is_empty() { field.label.clone() } else { "renewal_wage".into() },
                        before: field.value.clone(), after,
                    });
                }
            }
            records::validate_related(ctx, batch)?;
            let contract_count = batch.iter().take_while(|edit| records::is_contract_edit(edit)).count();
            if changes.len() > start && batch[0].kind != RecordKind::Team {
                let contract = if contract_count > 0 {
                    Some(records::prepare_contract_batch(ctx, &batch[..contract_count])?)
                } else { None };
                let employment = if batch[0].kind == RecordKind::Athlete &&
                    (contract_count > 0 || batch.iter().any(|e| e.key == "contract.squad_status")) {
                    Some(employment::History::review(ctx, batch[0].id)?)
                } else { None };
                targets.push(Target { employment, pay_name: None, floors, kind: batch[0].kind, id: batch[0].id, team: record.summary.team_id, contract });
            }
        }
        edits.retain(|edit| edit.before != edit.after);
        Ok(self.store_preview(Operation::Edits(EditBatch { source, edits, renewals, targets, roster: None, scope: None, zeros: StoredZeros::new() }), changes))
    }

    fn preview_transfer(
        &mut self,
        ctx: &StableServerCtx<'_>,
        athlete: RecordId,
        team: RecordId,
        fee: Option<f64>,
    ) -> Result<Response, String> {
        self.preview = None;
        let contract = records::player_contract(ctx, athlete)?;
        negotiation::check_response(&contract, team)?;
        let quote = TransferQuote::new(contract, team, fee)?;
        let parties = Box::new(Parties::read(ctx, athlete, team, quote.source_team())?);
        let athlete_name = parties.player.clone();
        let (source_name, team_name) = parties.names();
        let change = |label: &str, before, after| Change {
            name: athlete_name.clone(), label: label.to_owned(), before, after,
        };
        let lineup = transfer_lineup(ctx, &quote, athlete)?;
        let mut changes = vec![change("transfer", source_name.clone(), json!(team_name))];
        if let Some(slot) = &lineup {
            changes.push(Change { name: format!("#{} {}", slot.team, source_name.as_str().unwrap_or_default()),
                label: "release_lineup".into(), before: json!(athlete_name), after: Value::Null });
        }
        if let Some(flow) = quote.cash_flow() {
            changes.push(change("transfer_fee_paid", json!(0), json!(flow.buyer)));
            changes.push(change("transfer_fee_received", json!(0), json!(flow.seller)));
            if let Some(wage) = quote.weekly_salary() {
                let proposed = match self.signing_policy {
                    Some(policy) => policy.bounds()?.clamp(wage)?,
                    None => wage.clone(),
                };
                changes.push(change("field.contract.weekly_salary", wage.clone(), proposed));
            }
            if let Some(end) = quote.end_date() {
                changes.push(change("field.contract.end_date", json!(end), json!(end)));
            }
        } else {
            changes.push(change("transfer_fair_salary", Value::Null, Value::Null));
        }
        self.review_employment(ctx, athlete, Operation::Transfer { athlete, team, quote, parties, lineup }, changes)
    }

    // Workspace and wage previews use this cursor. Roster and club drafts have
    // their own identity and review guards. Staff, moves and groups must
    // pass through their dedicated confirmation commands.
    fn reviewed_apply(
        &mut self, ctx: &mut StableServerCtx<'_>, token: u64,
        owner: Option<RecordId>, confirmed: bool,
    ) -> Result<Response, String> {
        let p = self.preview.as_ref().filter(|p| p.token == token).ok_or("preview_expired")?;
        if p.movement.is_some() || p.staff.is_some() ||
            matches!(&p.operation, Operation::Edits(b) if matches!(b.scope.as_deref(), Some(ScopeGuard::Office(_) | ScopeGuard::Group(_) | ScopeGuard::Staff { .. })))
        {
            return Err("stale_preview".into());
        }
        let last = p.page_count() - 1;
        let needs_confirmation = p.paged_review() && (last > 0 || !matches!(p.operation, Operation::Edits(_)));
        if (p.paged_review() && p.review_page != last) || confirmed != needs_confirmation {
            self.preview = None;
            return Err("review_incomplete".into());
        }
        self.apply(ctx, token, owner)
    }

    fn apply(&mut self, ctx: &mut StableServerCtx<'_>, token: u64, owner: Option<RecordId>) -> Result<Response, String> {
        if self.preview.as_ref().is_none_or(|preview| preview.token != token) {
            return Err("preview_expired".into());
        }
        let Preview { operation, pay, employment, .. } = self.preview.take().ok_or("preview_expired")?;
        if let Some(history) = employment { history.recheck(ctx)?; }
        match operation {
            Operation::Edits(EditBatch { source, edits, renewals, targets, mut roster, scope, .. }) => {
                check_owner(&edits, owner)?;
                if let Some(rule) = &pay { rule.check(ctx, &edits)?; }
                if edits.is_empty() {
                    return Ok(Response::Applied { count: 0 });
                }
                renewals::validate(ctx, &renewals)?;
                for target in &targets { target.check(ctx, false)?; }
                if let Some(ref guard) = roster {
                    if guard.pages_sent != edits.len().div_ceil(PREVIEW_PAGE_SIZE) {
                        return Err("stale_preview".into());
                    }
                    guard.check(ctx)?;
                }
                let (undo, zeros) = if pay.is_some() {
                    continuity::checked_pay(ctx, &targets, &renewals, &edits, false)?
                } else {
                    club_review::checked_batch(ctx, scope.as_deref(), false, &edits, &StoredZeros::new())?
                };
                if let Some(ref mut guard) = roster { guard.after_write(&targets); }
                self.undo_token = token;
                self.undo = Some(EditBatch { source, edits: undo, renewals, targets, zeros, roster, scope });
                self.clear_browse();
                Ok(Response::Applied { count: edits.len() })
            }
            Operation::Offer { athlete, team, before, after } => {
                if owner != Some(team) { return Err("owner_team_required".into()); }
                if records::player_contract(ctx, athlete)? != before { return Err("stale_preview".into()); }
                let edit = Edit { kind: RecordKind::Athlete, id: athlete, key: "contract".into(), before, after };
                records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)?;
                self.undo = None;
                self.clear_browse();
                Ok(Response::Applied { count: 1 })
            }
            Operation::Release { kind, id, contract, lineup } => {
                if roster_contract(ctx, kind, id)? != contract { return Err("stale_preview".into()); }
                let team = releasable_team(&contract)?;
                if outgoing_lineup(ctx, team, kind, id)? != lineup { return Err("stale_preview".into()); }
                let edit = Edit { kind, id, key: "contract".into(), before: contract,
                    after: json!({"FreeAgent": {"requests": []}}) };
                let count = with_outgoing_lineup(ctx, lineup, |ctx| {
                    records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)
                })?;
                self.undo = None;
                self.clear_browse();
                Ok(Response::Applied { count })
            }
            Operation::StaffMove { staff, team, contract, role } => {
                records::detail(ctx, RecordKind::Team, team)?;
                if staff_contract(ctx, staff)? != contract || staff_role(ctx, staff)? != role {
                    return Err("stale_preview".into());
                }
                check_staff_destination(ctx, staff, team, &role)?;
                let (_, after) = moved_staff_contract(&contract, team)?;
                let edit = Edit { kind: RecordKind::Staff, id: staff, key: "contract".into(), before: contract, after };
                records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)?;
                self.undo = None;
                self.clear_browse();
                Ok(Response::Applied { count: 1 })
            }
            Operation::Transfer { athlete, team, quote, parties, lineup } => {
                if !quote.matches_contract(&records::player_contract(ctx, athlete)?)
                    || Parties::read(ctx, athlete, team, quote.source_team()).map_err(|_| "stale_preview")? != *parties
                    || transfer_lineup(ctx, &quote, athlete)? != lineup
                {
                    return Err("stale_preview".into());
                }
                let count = with_outgoing_lineup(ctx, lineup, |ctx| {
                    ctx.force_transfer(athlete, team, quote.fee())
                        .then_some(()).ok_or_else(|| "transfer_rejected".into())
                })?;
                // A completed move is final, even if an optional second write fails.
                self.undo = None;
                self.clear_browse();
                if let Some(policy) = self.signing_policy {
                    let result = policy.checked_adjustment(ctx, athlete, team).and_then(|change| {
                        if let Some(edit) = change { apply_edits(ctx, &[edit])?; }
                        Ok(())
                    });
                    if let Err(error) = result {
                        if error == "rollback_failed_restore_backup" { return Err(error); }
                        return Err("transfer_wage_failed".into());
                    }
                }
                Ok(Response::Applied { count })
            }
        }
    }

    fn undo(&mut self, ctx: &mut StableServerCtx<'_>, owner: Option<RecordId>) -> Result<Response, String> {
        let batch = self.undo.as_ref().ok_or("nothing_to_undo")?;
        let count = batch.edits.len();
        check_owner(&batch.edits, owner)?;
        renewals::validate(ctx, &batch.renewals)?;
        for target in &batch.targets { target.check(ctx, true)?; }
        if let Some(ref guard) = batch.roster { guard.check(ctx)?; }
        if batch.targets.iter().any(|t| t.pay_name.is_some()) {
            continuity::checked_pay(ctx, &batch.targets, &batch.renewals, &batch.edits, true)?;
        } else if batch.roster.is_some() && !batch.edits.is_empty()
            && batch.edits.iter().all(|e|crate::economy::BonusClause::for_key(&e.key).is_some()) {
            // Full equality of the post-write agreement was checked above.
            // Reinserting a removed clause by key would reorder unrelated items.
            let [target] = batch.targets.as_slice() else {return Err("stale_preview".into())};
            let (before,after)=target.contract.as_ref().ok_or("stale_preview")?;
            records::write_checked(ctx,&batch.edits[0],"contract",after,before)?;
        } else {
            club_review::checked_batch(ctx, batch.scope.as_deref(), true, &batch.edits, &batch.zeros)?;
        }
        self.undo = None;
        self.preview = None;
        self.clear_browse();
        Ok(Response::Applied { count })
    }
}

fn roster_contract(ctx: &StableServerCtx<'_>, kind: RecordKind, id: RecordId) -> Result<Value, String> {
    match kind {
        RecordKind::Athlete => records::player_contract(ctx, id),
        RecordKind::Staff => staff_contract(ctx, id),
        RecordKind::Team => Err("field_unavailable".into()),
    }
}

#[derive(PartialEq)]
struct LineupChange {
    team: RecordId,
    before: Value,
    after: Value,
}

fn outgoing_lineup(ctx: &StableServerCtx<'_>, team: RecordId, kind: RecordKind, id: RecordId)
    -> Result<Option<LineupChange>, String>
{
    // Staff and player IDs can overlap. A staff release never edits a player's slot.
    if kind != RecordKind::Athlete { return Ok(None); }
    let before: Value = ctx.record_get_json(RecordKindV1::Team, team, "last_starting")
        .and_then(|raw| serde_json::from_str(&raw).ok()).ok_or("record_unavailable")?;
    let mut after = before.clone();
    let slots = after.as_array_mut().filter(|slots| slots.len() == 5)
        .ok_or("record_unavailable")?;
    for slot in slots {
        if !slot.is_null() && !slot.is_u64() { return Err("record_unavailable".into()); }
        if slot.as_u64() == Some(id as u64) { *slot = Value::Null; }
    }
    Ok((before != after).then_some(LineupChange { team, before, after }))
}

fn transfer_lineup(ctx: &StableServerCtx<'_>, quote: &TransferQuote, athlete: RecordId)
    -> Result<Option<LineupChange>, String>
{
    match quote.source_team() {
        Some(team) => outgoing_lineup(ctx, team, RecordKind::Athlete, athlete),
        None => Ok(None),
    }
}

// The SDK transfer commits fees and contract history in one call. Clear the
// outgoing starter first so a rejected lineup write cannot leave a paid deal.
fn with_outgoing_lineup(
    ctx: &mut StableServerCtx<'_>,
    lineup: Option<LineupChange>,
    depart: impl FnOnce(&mut StableServerCtx<'_>) -> Result<(), String>,
) -> Result<usize, String> {
    let Some(slots) = lineup else { return depart(ctx).map(|()| 1); };
    let edit = Edit { kind: RecordKind::Team, id: slots.team, key: "last_starting".into(),
        before: slots.before, after: slots.after };
    records::write_checked(ctx, &edit, &edit.key, &edit.before, &edit.after)?;
    if let Err(error) = depart(ctx) {
        records::write_checked(ctx, &edit, &edit.key, &edit.after, &edit.before)
            .map_err(|_| "rollback_failed_restore_backup")?;
        return Err(error);
    }
    Ok(2)
}

fn releasable_team(contract: &Value) -> Result<RecordId, String> {
    let signed = contract.get("InContract").ok_or("unsupported_contract_shape")?;
    for key in ["transfer_requests", "recruit_requests"] {
        if !signed[key].as_array().is_some_and(Vec::is_empty) { return Err("release_pending_offers".into()); }
    }
    signed["team_id"].as_u64().and_then(|id| usize::try_from(id).ok())
        .ok_or_else(|| "unsupported_contract_shape".into())
}

fn staff_contract(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Value, String> {
    let raw = ctx.record_get_json(RecordKindV1::Staff, id, "contract").ok_or("field_unavailable")?;
    serde_json::from_str(&raw).map_err(|_| "unsupported_contract_shape".into())
}

fn staff_role(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<String, String> {
    ctx.record_get_string(RecordKindV1::Staff, id, "role").ok_or_else(|| "record_unavailable".into())
}

fn check_staff_destination(ctx: &StableServerCtx<'_>, staff: RecordId, team: RecordId, role: &str)
    -> Result<(), String>
{
    if role != "HeadCoach" { return Ok(()); }
    // Tenure can lag behind a move until reload. Inspect current contracts,
    // including other moves made since preview, without relying on the UI cache.
    let ids = ctx.record_ids(RecordKindV1::Staff);
    if !ids.contains(&staff) { return Err("record_unavailable".into()); }
    for id in ids {
        if id == staff || staff_role(ctx, id)? != "HeadCoach" { continue; }
        let contract = staff_contract(ctx, id)?;
        if contract.get("FreeAgent").is_some() { continue; }
        let employer = contract["InContract"]["team_id"].as_u64().ok_or("unsupported_contract_shape")?;
        if employer == team as u64 { return Err("head_coach_occupied".into()); }
    }
    Ok(())
}

fn moved_staff_contract(contract: &Value, destination: RecordId) -> Result<(RecordId, Value), String> {
    let signed = contract.get("InContract").ok_or("unsupported_contract_shape")?;
    let previous = signed["team_id"].as_u64().and_then(|id| usize::try_from(id).ok())
        .ok_or("unsupported_contract_shape")?;
    if previous == destination { return Err("transfer_rejected".into()); }
    for key in ["transfer_requests", "recruit_requests"] {
        if !signed[key].as_array().is_some_and(Vec::is_empty) { return Err("staff_pending_offers".into()); }
    }
    let mut updated = contract.clone();
    updated["InContract"]["team_id"] = json!(destination);
    Ok((previous, updated))
}

fn owner_only_field(key: &str) -> bool {
    key.starts_with("team.merchandise.")
}

fn check_owner(edits: &[Edit], owner: Option<RecordId>) -> Result<(), String> {
    if edits.iter().any(|edit| owner_only_field(&edit.key)
        && (edit.kind != RecordKind::Team || Some(edit.id) != owner))
    {
        Err("owner_team_required".into())
    } else {
        Ok(())
    }
}

fn team_averages(ctx: &StableServerCtx<'_>, roster: &[RecordId]) -> Vec<crate::protocol::Field> {
    let mut averages: Vec<(String, i64, usize)> = Vec::new();
    for id in roster {
        let Ok(fields) = records::batch_fields(ctx, RecordKind::Athlete, *id, Section::Stats) else { continue };
        for field in fields {
            let Some(value) = field.value.as_i64().filter(|value| (0..=100).contains(value)) else { continue };
            if let Some(entry) = averages.iter_mut().find(|(key, _, _)| key == &field.key) {
                entry.1 += value;
                entry.2 += 1;
            } else {
                averages.push((field.key, value, 1));
            }
        }
    }
    averages.into_iter().map(|(key, total, count)| {
        let average = total as f64 / count as f64;
        records::read_only_field(Section::Averages, &key, json!(average))
    }).collect()
}

impl BrowseFilters {
    pub(crate) fn matches(&self, row: &RecordSummary) -> bool {
        self.ids.as_ref().is_none_or(|ids| ids.contains(&row.id))
            && self.team.is_none_or(|team| row.team_id == Some(team) || row.kind == RecordKind::Team && row.id == team)
            && self.region.is_none_or(|region| row.region_id == Some(region))
            && self.position.as_ref().is_none_or(|position| row.positions.contains(position))
            && self.age_min.is_none_or(|min| row.age.is_some_and(|age| age >= min))
            && self.age_max.is_none_or(|max| row.age.is_some_and(|age| age <= max))
            && self.potential_min.is_none_or(|min| row.potential.is_some_and(|potential| potential >= min))
            && self.potential_max.is_none_or(|max| row.potential.is_some_and(|potential| potential <= max))
            && (!self.free_agents || row.free_agent)
    }
}

fn scope_ids(ctx: &StableServerCtx<'_>, kind: RecordKind, scope: EditScope) -> Result<Vec<RecordId>, String> {
    let ids = match scope {
        EditScope::Ids(ids) => ids.into_iter().collect::<BTreeSet<_>>().into_iter().collect(),
        EditScope::Roster(team) => records::roster_ids(ctx, kind, team)?,
    };
    if ids.is_empty() {
        Err("empty_selection".into())
    } else if ids.len() > MAX_EDITS {
        Err("too_many_edits".into())
    } else {
        Ok(ids)
    }
}

fn apply_edits(ctx: &mut StableServerCtx<'_>, edits: &[Edit]) -> Result<Vec<Edit>, String> {
    apply_recorded(ctx, edits, &StoredZeros::new()).map(|(edits, _)| edits)
}

// Preserve the difference between missing and explicit zero for each inverse,
// including the inverse of a partially failed Undo. Never replace unrelated keys.
fn apply_recorded(ctx: &mut StableServerCtx<'_>, edits: &[Edit], restore: &StoredZeros)
    -> Result<(Vec<Edit>, StoredZeros), String> {
    let mut zeros = StoredZeros::new();
    for e in edits {
        if records::explicit_zero(ctx, e)? { zeros.insert((e.id, e.key.clone())); }
    }
    let batches = || edits.chunk_by(same_write_group);
    for batch in batches() {
        if records::is_contract_batch(batch) {
            records::prepare_contract_batch(ctx, batch)?;
        } else if records::is_attribute_batch(batch) {
            records::prepare_attribute_batch(ctx, batch)?;
        } else {
            records::validate_related(ctx, batch)?;
            for edit in batch {
                if matches!(records::write_order(edit), 1 | 2) { continue; }
                records::validate_edit(ctx, edit)?;
            }
        }
    }

    let mut undo = Vec::with_capacity(edits.len());
    let reverse = |edit: &Edit| Edit {
            before: edit.after.clone(),
            after: edit.before.clone(),
            ..edit.clone()
    };
    for batch in batches() {
        let grouped = records::is_contract_batch(batch) || records::is_attribute_batch(batch);
        if grouped {
            if let Err(error) = write_group(ctx, batch) {
                return Err(rollback(ctx, &undo, &zeros, error));
            }
            undo.extend(batch.iter().map(reverse));
        } else {
            for edit in batch {
                if let Err(error) = records::write_restoring(ctx, edit, restore.contains(&(edit.id, edit.key.clone()))) {
                    return Err(rollback(ctx, &undo, &zeros, error));
                }
                undo.push(reverse(edit));
            }
        }
    }

    undo.reverse();
    Ok((undo, zeros))
}

fn same_write_group(first: &Edit, second: &Edit) -> bool {
    (first.kind, first.id) == (second.kind, second.id)
        && records::is_contract_edit(first) == records::is_contract_edit(second)
}

fn write_group(ctx: &mut StableServerCtx<'_>, batch: &[Edit]) -> Result<(), String> {
    if records::is_contract_batch(batch) {
        records::write_contract_batch(ctx, batch)
    } else if records::is_attribute_batch(batch) {
        records::write_attribute_batch(ctx, batch)
    } else {
        batch.iter().try_for_each(|edit| records::write_edit(ctx, edit))
    }
}

fn rollback(ctx: &mut StableServerCtx<'_>, undo: &[Edit], zeros: &StoredZeros, error: String) -> String {
    let mut restored = error != "readback_mismatch_restore_failed";
    let reverse: Vec<_> = undo.iter().rev().cloned().collect();
    for batch in reverse.chunk_by(same_write_group) {
        // A malformed individual field should not stop attempts to restore the others.
        if records::is_contract_batch(batch) || records::is_attribute_batch(batch) {
            restored &= write_group(ctx, batch).is_ok();
        } else {
            for edit in batch {
                restored &= records::write_restoring(ctx, edit, zeros.contains(&(edit.id, edit.key.clone()))).is_ok();
            }
        }
    }
    if restored { error } else { "rollback_failed_restore_backup".into() }
}

impl Preview {
    fn paged_review(&self) -> bool {
        self.staff.is_none() && self.movement.is_none()
            && !matches!(&self.operation, Operation::Edits(b) if b.roster.is_some() || b.scope.is_some())
    }

    fn page_count(&self) -> usize {
        self.changes.len().div_ceil(PREVIEW_PAGE_SIZE).max(1)
    }

    fn response(&self, page: usize) -> Response {
        let total = self.changes.len();
        let (page, pages, offset) = page_range(total, page, PREVIEW_PAGE_SIZE);
        let mut changes: Vec<_> = self.changes.iter().skip(offset).take(PREVIEW_PAGE_SIZE).cloned().collect();
        if let Operation::Edits(batch) = &self.operation {
            // Even a group operation can have one changed record after no-ops
            // are filtered. Use the surviving edits, in reviewed write order.
            if self.paged_review() || self.affected > 1 || (batch.roster.is_none() && batch.edits.iter().all(|e| e.key==records::WAGE_KEY)) {
                for (row, edit) in changes.iter_mut().zip(batch.edits.iter().skip(offset)) {
                    row.name = format!("#{} {}", edit.id, row.name);
                }
            }
        }
        Response::Preview { token: self.token, page, pages, total, affected: self.affected, changes }
    }
}

pub(crate) fn page_range(total: usize, requested: usize, page_size: usize) -> (usize, usize, usize) {
    let pages = total.div_ceil(page_size).max(1);
    let page = requested.min(pages - 1);
    (page, pages, page * page_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_requires_a_signed_contract_without_open_requests() {
        let mut c = json!({"InContract":{"team_id":7,"transfer_requests":[],"recruit_requests":[]}});
        assert_eq!(releasable_team(&c).unwrap(), 7);
        c["InContract"]["recruit_requests"] = json!([1]);
        assert!(releasable_team(&c).is_err());
        assert!(releasable_team(&json!({"FreeAgent":{"requests":[]}})).is_err());
    }

    #[test]
    fn staff_move_preserves_contract_terms_and_rejects_pending_offers() {
        let signed = json!({"InContract": {"team_id": 5, "salary": 4500, "end": "2028-01-01",
            "transfer_requests": [], "recruit_requests": [], "bonuses": {"win": 70}}});
        let (source, mut result) = moved_staff_contract(&signed, 9).unwrap();
        assert_eq!(source, 5);
        assert_eq!(result["InContract"]["team_id"], 9);
        result["InContract"]["team_id"] = json!(5);
        assert_eq!(result, signed);
        assert!(moved_staff_contract(&signed, 5).is_err());
        for key in ["transfer_requests", "recruit_requests"] {
            let mut pending = signed.clone();
            pending["InContract"][key] = json!([{"offer": 1}]);
            assert!(moved_staff_contract(&pending, 9).is_err());
        }
        assert!(moved_staff_contract(&json!({"FreeAgent": {"requests": []}}), 9).is_err());
    }

    #[test]
    fn salary_floor_and_ceiling_are_independent() {
        assert_eq!(SalaryBounds::new(Some(50), None).unwrap().clamp(&json!(20)).unwrap(), json!(50));
        assert_eq!(SalaryBounds::new(None, Some(80)).unwrap().clamp(&json!(90)).unwrap(), json!(80));
        assert_eq!(SalaryBounds::new(Some(50), Some(80)).unwrap().clamp(&json!(72.25)).unwrap(), json!(72.25));
        assert!(SalaryBounds::new(None, None).is_err());
        assert!(SalaryBounds::new(Some(100), Some(80)).is_err());
        assert!(SalaryBounds::new(None, Some(-1)).is_err());
    }

    #[test]
    fn pagination_clamps_to_valid_ranges() {
        assert_eq!(page_range(0, usize::MAX, 12), (0, 1, 0));
        assert_eq!(page_range(13, usize::MAX, 12), (1, 2, 12));
    }
}

#[cfg(test)]
#[path = "server/host_tests.rs"]
mod host_tests;
