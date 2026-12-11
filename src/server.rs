mod negotiation;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use mod_api_stable::{CommandResultV1, RecordKindV1, StableCommand, StableServerCtx, StableServerExtension};
use serde_json::{Value, json};

use crate::protocol::{
    decode_request, BrowseFilters, BrowseSort, Change, Edit, EditScope, RecordId, RecordKind,
    RecordSummary, Request, Response, Section, SectionBatchAction, COMMAND, EVENT, PAGE_SIZE,
    PREVIEW_PAGE_SIZE,
};
use crate::economy::{SalaryBounds, TransferQuote};
use crate::records;
use crate::roster_browse::RosterIndex;
use crate::signing_policy::{self, SigningPolicy};

const MAX_EDITS: usize = 40_000;
const INDEX_MAX_AGE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct EditorServer {
    state: Mutex<EditorState>,
    roster_index_stale: AtomicBool,
    signing_policy_active: AtomicBool,
}

#[derive(Default)]
struct EditorState {
    next_token: u64,
    signing_policy: Option<SigningPolicy>,
    event_cursor: u64,
    preview: Option<Preview>,
    undo: Vec<Edit>,
    index: BTreeMap<RecordKind, RosterIndex>,
}

struct Preview {
    token: u64,
    changes: Vec<Change>,
    operation: Operation,
    affected: usize,
}

enum Operation {
    Edits(Vec<Edit>),
    Offer { athlete: RecordId, team: RecordId, before: Value, after: Value },
    Release { kind: RecordKind, id: RecordId, contract: Value },
    StaffMove { staff: RecordId, team: RecordId, contract: Value },
    Transfer { athlete: RecordId, team: RecordId, quote: TransferQuote },
}

impl StableServerExtension for EditorServer {
    fn on_server_start(&self, ctx: &mut StableServerCtx<'_>) {
        if let Ok(mut state) = self.state.lock() {
            state.preview = None;
            state.undo.clear();
            state.index.clear();
            state.signing_policy = signing_policy::load(ctx);
            state.event_cursor = if state.signing_policy.is_some() {
                ctx.management_events_after(0).last().map_or(0, |event| event.seq)
            } else {
                0
            };
            self.signing_policy_active.store(state.signing_policy.is_some(), Ordering::Release);
        }
    }

    fn after_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
        self.roster_index_stale.store(true, Ordering::Release);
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
        let Some(request) = decode_request(command.payload) else {
            return CommandResultV1::Handled;
        };

        let owner = command.sender_team_id.or_else(|| {
            command.sender_player_id.and_then(|actor| ctx.player_team_id(actor))
        });
        let result = self.state.lock().map_err(|_| "editor_unavailable".to_owned())
            .and_then(|mut state| {
                if self.roster_index_stale.swap(false, Ordering::AcqRel) {
                    state.index.clear();
                }
                let response = state.handle_owned(ctx, request, owner);
                self.signing_policy_active.store(state.signing_policy.is_some(), Ordering::Release);
                response
            });
        let response = result.unwrap_or_else(Response::Error);
        if let Ok(bytes) = serde_json::to_vec(&response) {
            ctx.emit_event(command.reply_target(), EVENT, &bytes);
        }
        CommandResultV1::Handled
    }
}

impl EditorState {
    #[cfg(test)]
    fn handle(&mut self, ctx: &mut StableServerCtx<'_>, request: Request) -> Result<Response, String> {
        self.handle_owned(ctx, request, None)
    }

    fn handle_owned(&mut self, ctx: &mut StableServerCtx<'_>, request: Request, owner: Option<RecordId>) -> Result<Response, String> {
        match request {
            Request::List { kind, query, page } => {
                let index = self.roster_index(ctx, kind)?;
                let matches = index.matching(&query, &BrowseFilters::default(), BrowseSort::Name);
                let total = matches.len();
                let (page, pages, offset) = page_range(total, page, PAGE_SIZE);
                let records = matches.into_iter().skip(offset).take(PAGE_SIZE).cloned().collect();
                Ok(Response::List { kind, query, page, pages, total, records })
            }
            Request::Browse { kind, query, page, page_size, filters, sort, selected } => {
                let index = self.roster_index(ctx, kind)?;
                let matches = index.matching(&query, &filters, sort);
                let selected: BTreeSet<_> = selected.into_iter().collect();
                let visible_selected = matches.iter().filter(|row| selected.contains(&row.id)).count();
                let hidden_selected = selected.len().saturating_sub(visible_selected);
                let total = matches.len();
                let page_size = page_size.unwrap_or(PAGE_SIZE).clamp(1, 32);
                let (page, pages, offset) = page_range(total, page, page_size);
                let records = matches.into_iter().skip(offset).take(page_size).cloned().collect();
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
                let keys: BTreeSet<_> = keys.into_iter().collect();
                if keys.is_empty() || keys.iter().any(|key| !key.starts_with("mastery.")) {
                    return Err("bulk_field_unavailable".into());
                }
                self.preview_section(ctx, RecordKind::Athlete, scope, Section::Mastery, action, Some(&keys))
            }
            Request::SalaryPreview { min, max } => self.preview_salaries(ctx, min, max, None),
            Request::ScopedSalaryPreview { min, max, scope } => self.preview_salaries(ctx, min, max, scope),
            Request::TransferPreview { athlete, team } => self.preview_transfer(ctx, athlete, team, None),
            Request::OfferPreview { athlete, action } => {
                self.preview = None;
                let team = owner.ok_or("owner_team_required")?;
                let before = records::player_contract(ctx, athlete)?;
                let player = records::detail(ctx, RecordKind::Athlete, athlete)?.summary;
                let (after, changes) = negotiation::propose(&before, team, &player.name, action, self.signing_policy)?;
                Ok(self.store_preview(Operation::Offer { athlete, team, before, after }, changes))
            }
            Request::ReleasePreview { kind, id } => {
                self.preview = None;
                let contract = roster_contract(ctx, kind, id)?;
                let team = releasable_team(&contract)?;
                let member = records::detail(ctx, kind, id)?.summary;
                let club = records::detail(ctx, RecordKind::Team, team)?.summary;
                let change = Change { name: member.name, label: "release_contract".into(),
                    before: json!(club.name), after: json!("FreeAgent") };
                Ok(self.store_preview(Operation::Release { kind, id, contract }, vec![change]))
            }
            Request::StaffMovePreview { staff, team } => {
                self.preview = None;
                let member = records::detail(ctx, RecordKind::Staff, staff)?.summary;
                let destination = records::detail(ctx, RecordKind::Team, team)?.summary;
                let contract = staff_contract(ctx, staff)?;
                let (previous, _) = moved_staff_contract(&contract, team)?;
                let source = records::detail(ctx, RecordKind::Team, previous)?.summary;
                let change = Change { name: member.name, label: "transfer".into(),
                    before: json!(source.name), after: json!(destination.name) };
                Ok(self.store_preview(Operation::StaffMove { staff, team, contract }, vec![change]))
            }
            Request::PaidTransferPreview { athlete, team, fee } => self.preview_transfer(ctx, athlete, team, Some(fee)),
            Request::PreviewPage { token, page } => {
                let preview = self.preview.as_ref().filter(|preview| preview.token == token)
                    .ok_or("preview_expired")?;
                Ok(preview.response(page))
            }
            Request::Apply { token } => self.apply(ctx, token, owner),
            Request::Undo => self.undo(ctx, owner),
            Request::GetSigningPolicy => Ok(Response::SigningPolicy(self.signing_policy)),
            Request::SetSigningPolicy(policy) => {
                signing_policy::save(ctx, policy)?;
                // A setting change applies only to events emitted after this command.
                if policy.is_some() {
                    self.event_cursor = ctx.management_events_after(self.event_cursor)
                        .last().map_or(self.event_cursor, |event| event.seq);
                }
                self.signing_policy = policy;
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

    fn roster_index(&mut self, ctx: &StableServerCtx<'_>, kind: RecordKind) -> Result<&RosterIndex, String> {
        if self.index.get(&kind).is_none_or(|index| index.read_at.elapsed() >= INDEX_MAX_AGE) {
            self.index.insert(kind, RosterIndex::new(records::list(ctx, kind)?));
        }
        self.index.get(&kind).ok_or_else(|| "record_unavailable".into())
    }

    fn preview_salaries(&mut self, ctx: &StableServerCtx<'_>, min: Option<i64>, max: Option<i64>,
        scope: Option<EditScope>) -> Result<Response, String>
    {
        self.preview = None;
        let bounds = SalaryBounds::new(min, max)?;
        let ids = match scope {
            Some(scope) => scope_ids(ctx, RecordKind::Athlete, scope)?,
            None => ctx.record_ids(RecordKindV1::Athlete),
        };
        let mut edits = Vec::new();
        for id in ids {
            if let Some(field) = records::signed_wage(ctx, id)? {
                let after = bounds.clamp(&field.value)?;
                edits.push(Edit { kind: RecordKind::Athlete, id, key: field.key, before: field.value, after });
            }
        }
        self.preview_edits(ctx, edits)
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

    fn store_preview(&mut self, operation: Operation, changes: Vec<Change>) -> Response {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let affected = match &operation {
            Operation::Edits(edits) => edits.iter().map(|edit| (edit.kind, edit.id)).collect::<BTreeSet<_>>().len(),
            Operation::Offer { .. } | Operation::Release { .. } | Operation::Transfer { .. } | Operation::StaffMove { .. } => 1,
        };
        let preview = Preview { token: self.next_token, changes, operation, affected };
        let response = preview.response(0);
        self.preview = Some(preview);
        response
    }

    fn preview_edits(
        &mut self,
        ctx: &StableServerCtx<'_>,
        mut edits: Vec<Edit>,
    ) -> Result<Response, String> {
        self.preview = None;
        edits.retain(|edit| edit.before != edit.after);
        if edits.len() > MAX_EDITS {
            return Err("too_many_edits".into());
        }

        let mut changes = Vec::with_capacity(edits.len());
        // Group keys by record so a player's complete data is only read once in preview.
        edits.sort_by_key(|edit| (edit.kind, edit.id, !records::is_contract_edit(edit)));
        for batch in edits.chunk_by_mut(|first, second| (first.kind, first.id) == (second.kind, second.id)) {
            let first = &batch[0];
            let with_communication = batch.iter().any(|entry| entry.key.starts_with("language."));
            let record = records::detail_for_edits(ctx, first.kind, first.id, with_communication)?;
            let mut keys = BTreeSet::new();
            for edit in &mut *batch {
                if !keys.insert(records::canonical_key(&edit.key)) {
                    return Err("duplicate_edit".into());
                }
                let field = record.fields.iter().find(|field| field.key == edit.key)
                    .ok_or("field_unavailable")?;
                let after = records::preview_value(field, edit)?;
                edit.before = field.value.clone();
                edit.after = after.clone();
                if after != field.value {
                    changes.push(Change {
                        name: record.summary.name.clone(), label: field.label.clone(),
                        before: field.value.clone(), after,
                    });
                }
            }
            let contract_count = batch.iter().take_while(|edit| records::is_contract_edit(edit)).count();
            if contract_count != 0 {
                records::prepare_contract_batch(ctx, &batch[..contract_count])?;
            }
        }
        edits.retain(|edit| edit.before != edit.after);
        Ok(self.store_preview(Operation::Edits(edits), changes))
    }

    fn preview_transfer(
        &mut self,
        ctx: &StableServerCtx<'_>,
        athlete: RecordId,
        team: RecordId,
        fee: Option<f64>,
    ) -> Result<Response, String> {
        self.preview = None;
        let quote = TransferQuote::new(records::player_contract(ctx, athlete)?, team, fee)?;
        let athlete_name = records::detail_for_edits(ctx, RecordKind::Athlete, athlete, false)?.summary.name;
        let team_name = records::detail(ctx, RecordKind::Team, team)?.summary.name;
        let source_name = match quote.source_team() {
            Some(id) => json!(records::detail(ctx, RecordKind::Team, id)?.summary.name),
            None => Value::Null,
        };
        let change = |label: &str, before, after| Change {
            name: athlete_name.clone(), label: label.to_owned(), before, after,
        };
        let mut changes = vec![change("transfer", source_name, json!(team_name))];
        if let Some(flow) = quote.cash_flow() {
            changes.push(change("transfer_fee_paid", json!(0), json!(flow.buyer)));
            changes.push(change("transfer_fee_received", json!(0), json!(flow.seller)));
            if let Some(wage) = quote.weekly_salary() {
                changes.push(change("field.contract.weekly_salary", wage.clone(), wage.clone()));
            }
            if let Some(end) = quote.end_date() {
                changes.push(change("field.contract.end_date", json!(end), json!(end)));
            }
        } else {
            changes.push(change("transfer_fair_salary", Value::Null, Value::Null));
        }
        Ok(self.store_preview(Operation::Transfer { athlete, team, quote }, changes))
    }

    fn apply(&mut self, ctx: &mut StableServerCtx<'_>, token: u64, owner: Option<RecordId>) -> Result<Response, String> {
        if self.preview.as_ref().is_none_or(|preview| preview.token != token) {
            return Err("preview_expired".into());
        }
        let operation = self.preview.take().ok_or("preview_expired")?.operation;
        match operation {
            Operation::Edits(edits) => {
                check_owner(&edits, owner)?;
                if edits.is_empty() {
                    return Ok(Response::Applied { count: 0 });
                }
                let undo = apply_edits(ctx, &edits)?;
                self.undo = undo;
                self.index.clear();
                Ok(Response::Applied { count: edits.len() })
            }
            Operation::Offer { athlete, team, before, after } => {
                if owner != Some(team) { return Err("owner_team_required".into()); }
                if records::player_contract(ctx, athlete)? != before { return Err("stale_preview".into()); }
                let edit = Edit { kind: RecordKind::Athlete, id: athlete, key: "contract".into(), before, after };
                records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)?;
                self.undo.clear();
                self.index.clear();
                Ok(Response::Applied { count: 1 })
            }
            Operation::Release { kind, id, contract } => {
                if roster_contract(ctx, kind, id)? != contract { return Err("stale_preview".into()); }
                releasable_team(&contract)?;
                let edit = Edit { kind, id, key: "contract".into(), before: contract,
                    after: json!({"FreeAgent": {"requests": []}}) };
                records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)?;
                self.undo.clear();
                self.index.clear();
                Ok(Response::Applied { count: 1 })
            }
            Operation::StaffMove { staff, team, contract } => {
                records::detail(ctx, RecordKind::Team, team)?;
                if staff_contract(ctx, staff)? != contract { return Err("stale_preview".into()); }
                let (_, after) = moved_staff_contract(&contract, team)?;
                let edit = Edit { kind: RecordKind::Staff, id: staff, key: "contract".into(), before: contract, after };
                records::write_checked(ctx, &edit, "contract", &edit.before, &edit.after)?;
                self.undo.clear();
                self.index.clear();
                Ok(Response::Applied { count: 1 })
            }
            Operation::Transfer { athlete, team, quote } => {
                if !quote.matches_contract(&records::player_contract(ctx, athlete)?) {
                    return Err("stale_preview".into());
                }
                if !ctx.force_transfer(athlete, team, quote.fee()) {
                    return Err("transfer_rejected".into());
                }
                // The host can commit an editor transfer before exposing its event.
                if let Some(edit) = self.signing_policy.and_then(|policy| policy.edit_for_transfer(ctx, athlete, team)) {
                    if let Err(error) = apply_edits(ctx, &[edit]) {
                        eprintln!("[Game Editor] Post-transfer wage adjustment failed: {error}");
                    }
                }
                self.undo.clear();
                self.index.clear();
                Ok(Response::Applied { count: 1 })
            }
        }
    }

    fn undo(&mut self, ctx: &mut StableServerCtx<'_>, owner: Option<RecordId>) -> Result<Response, String> {
        if self.undo.is_empty() {
            return Err("nothing_to_undo".into());
        }
        let count = self.undo.len();
        check_owner(&self.undo, owner)?;
        apply_edits(ctx, &self.undo)?;
        self.undo.clear();
        self.preview = None;
        self.index.clear();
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
    let batches = || edits.chunk_by(same_write_group);
    for batch in batches() {
        if records::is_contract_batch(batch) {
            records::prepare_contract_batch(ctx, batch)?;
        } else if records::is_attribute_batch(batch) {
            records::prepare_attribute_batch(ctx, batch)?;
        } else {
            for edit in batch {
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
                return Err(rollback(ctx, &undo, error));
            }
            undo.extend(batch.iter().map(reverse));
        } else {
            for edit in batch {
                if let Err(error) = records::write_edit(ctx, edit) {
                    return Err(rollback(ctx, &undo, error));
                }
                undo.push(reverse(edit));
            }
        }
    }

    undo.reverse();
    Ok(undo)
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

fn rollback(ctx: &mut StableServerCtx<'_>, undo: &[Edit], error: String) -> String {
    let mut restored = error != "readback_mismatch_restore_failed";
    let reverse: Vec<_> = undo.iter().rev().cloned().collect();
    for batch in reverse.chunk_by(same_write_group) {
        // A malformed individual field should not stop attempts to restore the others.
        if records::is_contract_batch(batch) || records::is_attribute_batch(batch) {
            restored &= write_group(ctx, batch).is_ok();
        } else {
            for edit in batch {
                restored &= records::write_edit(ctx, edit).is_ok();
            }
        }
    }
    if restored { error } else { "rollback_failed_restore_backup".into() }
}

impl Preview {
    fn response(&self, page: usize) -> Response {
        let total = self.changes.len();
        let (page, pages, offset) = page_range(total, page, PREVIEW_PAGE_SIZE);
        let changes = self.changes.iter().skip(offset).take(PREVIEW_PAGE_SIZE).cloned().collect();
        Response::Preview { token: self.token, page, pages, total, affected: self.affected, changes }
    }
}

fn page_range(total: usize, requested: usize, page_size: usize) -> (usize, usize, usize) {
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
