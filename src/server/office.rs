//! Management uses the existing writers and rollback. Keep the authoritative
//! card on the host so the client cannot forge a baseline or infer an employer.
use super::*;
use crate::protocol::{
    Field, OfficeLine, OfficePlan, OfficeReview, OfficeScope, OfficeTask, Subject, OFFICE_ROWS,
};
use RecordKind::{Athlete, Staff, Team};
#[path = "player_management.rs"]
mod players;

#[derive(Clone, PartialEq)]
struct Watch {
    player: Option<players::Protection>,
    values: BTreeMap<String, Value>,
    contract: Value,
    club: Option<usize>,
    members: Vec<usize>,
}
// Each validation pass gets a new index. Never carry membership across
// preview, commit, readback or rollback, even for a very large selection.
#[derive(Default)]
struct Membership(Option<BTreeMap<usize, Vec<usize>>>);
impl Membership {
    fn ids(&mut self, ctx: &StableServerCtx<'_>, club: usize) -> Result<Vec<usize>, String> {
        if self.0.is_none() {
            let mut index: BTreeMap<_, Vec<_>> = BTreeMap::new();
            for id in ctx.record_ids(RecordKindV1::Staff) {
                if let Some(team) = staff_review::signed_team(&staff_contract(ctx, id)?)? {
                    index.entry(team).or_default().push(id);
                }
            }
            for members in index.values_mut() {
                members.sort_unstable();
                if members.windows(2).any(|p| p[0] == p[1]) {
                    return Err("stale_preview".into());
                }
            }
            self.0 = Some(index)
        }
        self.0
            .as_ref()
            .and_then(|i| i.get(&club))
            .cloned()
            .ok_or_else(|| "stale_preview".into())
    }
}
impl Watch {
    fn read(
        index: &mut Membership,
        ctx: &StableServerCtx<'_>,
        Subject(kind, id): Subject,
    ) -> Result<Self, String> {
        if kind == Athlete {
            return players::snapshot(ctx, id);
        }
        let info = records::detail_for_edits(ctx, kind, id, false)?;
        let club = info.summary.team_id;
        let values = info
            .fields
            .into_iter()
            .filter(|f| f.editable || f.key == "staff.role" || f.key.starts_with("team.stadium_"))
            .map(|f| (f.key, f.value))
            .collect();
        let (contract, members) = if kind == Staff {
            let contract = staff_contract(ctx, id)?;
            if staff_review::signed_team(&contract)? != club || staff_role(ctx, id)?.is_empty() {
                return Err("stale_preview".into());
            }
            let ids = if let Some(team) = club {
                let ids = index.ids(ctx, team)?;
                if !ids.contains(&id)
                    || ctx
                        .record_get_string(RecordKindV1::Team, team, "name")
                        .is_none_or(|n| n.is_empty())
                {
                    return Err("stale_preview".into());
                }
                ids
            } else {
                vec![]
            };
            (contract, ids)
        } else {
            (Value::Null, vec![])
        };
        Ok(Self {
            player: None,
            values,
            contract,
            club,
            members,
        })
    }
    fn change(&mut self, e: &Edit) -> Result<(), String> {
        let v = self.values.get_mut(&e.key).ok_or("field_unavailable")?;
        if *v != e.before {
            return Err("stale_preview".into());
        }
        *v = e.after.clone();
        if e.kind == Athlete && records::canonical_key(&e.key) == "trait.playstyle" {
            let other = if e.key == "trait.aggressive_play" {
                "trait.defensive_play"
            } else {
                "trait.aggressive_play"
            };
            *self.values.get_mut(other).ok_or("field_unavailable")? =
                json!(-e.after.as_i64().ok_or("invalid_edit_value")?);
        }
        if e.key == "contract.transfer_fee" {
            let signed = &mut self.contract["InContract"];
            if signed["transfer_fee"] != e.before {
                return Err("stale_preview".into());
            }
            signed["transfer_fee"] = e.after.clone();
        }
        Ok(())
    }
}
pub(super) struct Anchor {
    subject: Subject,
    ticket: u64,
    watch: Watch,
    owner: Option<usize>,
}
pub(super) struct Guard {
    plan: OfficePlan,
    owner: Option<usize>,
    page: usize,
    scoped: usize,
    before: BTreeMap<usize, Watch>,
    after: BTreeMap<usize, Watch>,
}
impl Guard {
    pub(super) fn check(&self, ctx: &StableServerCtx<'_>, undo: bool) -> Result<(), String> {
        let Subject(kind, _) = self.plan.subject;
        if let (Athlete, OfficeScope::Club(club)) = (kind, &self.plan.scope) {
            if !players::roster(ctx, *club)?
                .into_iter()
                .eq(self.before.keys().copied())
            {
                return Err("stale_preview".into());
            }
        }
        let mut index = Membership::default();
        for (&id, want) in if undo { &self.after } else { &self.before } {
            if &Watch::read(&mut index, ctx, Subject(kind, id))? != want {
                return Err("stale_preview".into());
            }
        }
        Ok(())
    }
}
fn allowed(kind: RecordKind, field: &Field, watch: &Watch) -> bool {
    if !field.editable {
        return false;
    }
    match (kind, field.section) {
        (
            Athlete,
            Section::Stats
            | Section::Traits
            | Section::Positions
            | Section::Languages
            | Section::Hidden
            | Section::Mastery,
        ) => watch.values.contains_key(&field.key),
        (Team, Section::Team) | (Staff, Section::Staff) => true,
        // The payroll-aware coaching screen handles wages and dates.
        (Staff, Section::Contracts) if field.key == "contract.transfer_fee" => {
            watch.club.is_some()
                && ["transfer_requests", "recruit_requests"].iter().all(|k| {
                    watch.contract["InContract"][k]
                        .as_array()
                        .is_some_and(Vec::is_empty)
                })
        }
        _ => false,
    }
}
fn targets(a: &Anchor, scope: &OfficeScope) -> Result<Vec<usize>, String> {
    let Subject(k, id) = a.subject;
    match scope {
        OfficeScope::One => Ok(vec![id]),
        OfficeScope::Checked(ids)
            if !ids.is_empty() && ids.len() <= MAX_EDITS && ids.windows(2).all(|p| p[0] < p[1]) =>
        {
            Ok(ids.clone())
        }
        OfficeScope::Club(club)
            if k == Staff && a.watch.club == Some(*club) && a.watch.members.contains(&id) =>
        {
            Ok(a.watch.members.clone())
        }
        _ => Err("empty_selection".into()),
    }
}
fn expand(
    ctx: &StableServerCtx<'_>,
    plan: &OfficePlan,
    id: usize,
    watch: &Watch,
    out: &mut Vec<Edit>,
) -> Result<(), String> {
    let Subject(kind, anchor) = plan.subject;
    if kind == Athlete {
        return players::expand(ctx, plan, id, watch, out);
    }
    match &plan.task {
        OfficeTask::PlayerRule { .. } => return Err("invalid_edit_value".into()),
        OfficeTask::Fields(base) => {
            if base.is_empty() || (!matches!(plan.scope, OfficeScope::One) && base.len() != 1) {
                return Err("invalid_edit_value".into());
            }
            let record = records::detail_for_edits(ctx, kind, id, false)?;
            for e in base {
                if (e.kind, e.id) != (kind, anchor) {
                    return Err("stale_preview".into());
                }
                let f = record
                    .fields
                    .iter()
                    .find(|f| f.key == e.key && allowed(kind, f, watch))
                    .ok_or("bulk_field_unavailable")?;
                if id == anchor && e.before != f.value {
                    return Err("stale_preview".into());
                }
                let mut next = Edit {
                    kind,
                    id,
                    key: e.key.clone(),
                    before: f.value.clone(),
                    after: e.after.clone(),
                };
                // Refuse inputs whose original value cannot safely be restored.
                if records::preview_value(
                    f,
                    &Edit {
                        after: f.value.clone(),
                        ..next.clone()
                    },
                )? != f.value
                {
                    return Err("invalid_edit_value".into());
                }
                next.after = records::preview_value(f, &next)?;
                out.push(next)
            }
        }
        OfficeTask::Section(action) => {
            let fields = records::batch_fields(
                ctx,
                kind,
                id,
                if kind == Staff {
                    Section::Staff
                } else {
                    Section::Team
                },
            )?;
            if fields.len() != if kind == Staff { 10 } else { 3 } {
                return Err("bulk_field_unavailable".into());
            }
            for f in fields {
                let (lo, hi) = f.min.zip(f.max).ok_or("field_unavailable")?;
                let value = match *action {
                    SectionBatchAction::Max if kind == Staff => hi,
                    SectionBatchAction::Adjust(n)
                        if kind == Staff && n != 0 && (-100..=100).contains(&n) =>
                    {
                        let raw = f
                            .value
                            .as_i64()
                            .filter(|v| (lo..=hi).contains(v))
                            .ok_or("bulk_value_out_of_range")?;
                        raw.saturating_add(n).clamp(lo, hi)
                    }
                    SectionBatchAction::Set(n) if (lo..=hi).contains(&n) => n,
                    _ => return Err("bulk_value_out_of_range".into()),
                };
                let after = if f.value.is_f64() {
                    Value::from(value as f64)
                } else {
                    Value::from(value)
                };
                let e = Edit {
                    kind,
                    id,
                    key: f.key.clone(),
                    before: f.value.clone(),
                    after,
                };
                records::preview_value(
                    &f,
                    &Edit {
                        after: f.value.clone(),
                        ..e.clone()
                    },
                )?;
                out.push(e)
            }
        }
    }
    Ok(())
}
impl EditorState {
    pub(super) fn office_read(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        subject: Subject,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        self.office = None;
        let Subject(kind, id) = subject;
        let watch = Watch::read(&mut Membership::default(), ctx, subject)?;
        // Force a fresh membership index even after an employer changed outside the editor.
        if kind == Team {
            self.clear_browse()
        }
        let Response::Detail(mut detail) =
            self.dispatch(ctx, Request::Detail { kind, id }, owner)?
        else {
            return Err("field_unavailable".into());
        };
        if kind == Athlete {
            detail
                .fields
                .retain(|f| f.section != Section::Contracts || f.key == records::WAGE_KEY);
            for f in &mut detail.fields {
                if f.section == Section::Mastery {
                    f.min = watch.player.as_ref().and_then(|p| p.floor(&f.key));
                }
            }
        }
        for f in &mut detail.fields {
            f.editable = allowed(kind, f, &watch);
        }
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let ticket = self.next_token;
        self.office = Some(Anchor {
            subject,
            ticket,
            watch,
            owner,
        });
        Ok(Response::OfficeCard {
            ticket,
            detail: Box::new(detail),
        })
    }
    pub(super) fn office_preview(
        &mut self,
        ctx: &StableServerCtx<'_>,
        plan: OfficePlan,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        self.preview = None;
        let a = self
            .office
            .as_ref()
            .filter(|a| a.ticket == plan.ticket && a.subject == plan.subject && a.owner == owner)
            .ok_or("stale_preview")?;
        let Subject(kind, id) = a.subject;
        let mut index = Membership::default();
        if Watch::read(&mut index, ctx, a.subject)? != a.watch {
            return Err("stale_preview".into());
        }
        let ids = match (kind, &plan.scope) {
            (Athlete, OfficeScope::Club(club)) if a.watch.club == Some(*club) => {
                let ids = players::roster(ctx, *club)?;
                if !ids.contains(&id) {
                    return Err("stale_preview".into());
                }
                ids
            }
            _ => targets(a, &plan.scope)?,
        };
        // A filtered selection may exclude the record where the draft
        // was entered. Still verify its original value and permissions.
        if !ids.contains(&id) && (kind == Athlete || matches!(plan.task, OfficeTask::Fields(_))) {
            let mut origin = Vec::new();
            expand(ctx, &plan, id, &a.watch, &mut origin)?;
            check_owner(&origin, owner)?;
        }
        let mut before = BTreeMap::from([(id, a.watch.clone())]);
        let mut edits = Vec::new();
        for &target in &ids {
            let w = if target == id {
                a.watch.clone()
            } else {
                Watch::read(&mut index, ctx, Subject(kind, target))?
            };
            expand(ctx, &plan, target, &w, &mut edits)?;
            if edits.len() > MAX_EDITS {
                return Err("too_many_edits".into());
            }
            before.insert(target, w);
        }
        check_owner(&edits, owner)?;
        edits.retain(|e| e.before != e.after);
        if edits.is_empty() {
            return Err("no_change".into());
        }
        self.preview_edits(ctx, edits)?;
        let mut p = self.preview.take().ok_or("stale_preview")?;
        let Operation::Edits(b) = &mut p.operation else {
            return Err("stale_preview".into());
        };
        if b.edits.len() != p.changes.len() || b.edits.is_empty() {
            return Err("stale_preview".into());
        }
        let mut after = before.clone();
        for e in &b.edits {
            after.get_mut(&e.id).ok_or("stale_preview")?.change(e)?;
        }
        b.scope = Some(Box::new(ScopeGuard::Office(Guard {
            plan,
            owner,
            page: 0,
            scoped: ids.len(),
            before,
            after,
        })));
        let result = page(&p)?;
        self.preview = Some(p);
        Ok(result)
    }
    pub(super) fn office_page(&mut self, token: u64, index: usize) -> Result<Response, String> {
        let p = self
            .preview
            .as_mut()
            .filter(|p| p.token == token)
            .ok_or("preview_expired")?;
        let Operation::Edits(b) = &mut p.operation else {
            return Err("stale_preview".into());
        };
        let Some(ScopeGuard::Office(g)) = b.scope.as_deref_mut() else {
            return Err("stale_preview".into());
        };
        if index.abs_diff(g.page) != 1 || index >= b.edits.len().div_ceil(OFFICE_ROWS) {
            return Err("review_incomplete".into());
        }
        g.page = index;
        page(p)
    }
    pub(super) fn office_confirm(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        token: u64,
        plan: OfficePlan,
        ack: bool,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        let p = self
            .preview
            .as_ref()
            .filter(|p| p.token == token)
            .ok_or("preview_expired")?;
        let Operation::Edits(b) = &p.operation else {
            return Err("stale_preview".into());
        };
        let Some(ScopeGuard::Office(g)) = b.scope.as_deref() else {
            return Err("stale_preview".into());
        };
        let Response::OfficeReview(r) = page(p)? else {
            unreachable!()
        };
        if g.plan != plan
            || g.owner != owner
            || g.page != r.last()
            || ack != r.needs_ack(&plan)
            || self
                .office
                .as_ref()
                .is_none_or(|a| a.ticket != plan.ticket || a.subject != plan.subject)
        {
            self.preview = None;
            return Err("review_incomplete".into());
        }
        self.office = None;
        self.apply(ctx, token, owner)
    }
    pub(super) fn office_undo(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        token: u64,
        subject: Subject,
        count: usize,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        let b = self
            .undo
            .as_ref()
            .filter(|b| self.undo_token == token && b.edits.len() == count)
            .ok_or("nothing_to_undo")?;
        if !matches!(b.scope.as_deref(),Some(ScopeGuard::Office(g)) if g.plan.subject==subject && g.owner==owner)
        {
            return Err("nothing_to_undo".into());
        }
        self.undo(ctx, owner)
    }
}
fn page(p: &Preview) -> Result<Response, String> {
    let Operation::Edits(b) = &p.operation else {
        return Err("stale_preview".into());
    };
    let Some(ScopeGuard::Office(g)) = b.scope.as_deref() else {
        return Err("stale_preview".into());
    };
    let lines = b
        .edits
        .iter()
        .zip(&p.changes)
        .skip(g.page * OFFICE_ROWS)
        .take(OFFICE_ROWS)
        .map(|(edit, c)| OfficeLine {
            floor: g
                .before
                .get(&edit.id)
                .and_then(|w| w.player.as_ref())
                .and_then(|p| p.floor(&edit.key)),
            edit: edit.clone(),
            name: c.name.clone(),
            label: c.label.clone(),
        })
        .collect();
    Ok(Response::OfficeReview(Box::new(OfficeReview {
        subject: g.plan.subject,
        ticket: g.plan.ticket,
        token: p.token,
        page: g.page,
        total: b.edits.len(),
        affected: p.affected,
        scoped: g.scoped,
        lines,
    })))
}
