use super::*;
use crate::staff::{Colleague, Plan, Profile, Report, Selection, Task, SKILLS};

pub(super) fn signed_team(contract: &Value) -> Result<Option<usize>, String> {
    if contract.get("FreeAgent").is_some() && contract.get("InContract").is_none() {
        return Ok(None);
    }
    contract["InContract"]["team_id"]
        .as_u64()
        .and_then(|id| id.try_into().ok())
        .map(Some)
        .ok_or_else(|| "unsupported_contract_shape".into())
}
fn club_name(ctx: &StableServerCtx<'_>, team: usize) -> Result<String, String> {
    ctx.record_get_string(RecordKindV1::Team, team, "name")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "record_unavailable".into())
}
fn members(ctx: &StableServerCtx<'_>, team: usize) -> Result<Vec<Colleague>, String> {
    let mut list = Vec::new();
    for id in ctx.record_ids(RecordKindV1::Staff) {
        let c = staff_contract(ctx, id)?;
        if signed_team(&c)? != Some(team) {
            continue;
        }
        let role = staff_role(ctx, id)?;
        let name = ctx
            .record_get_string(RecordKindV1::Staff, id, "name")
            .ok_or("record_unavailable")?;
        let weekly = c["InContract"]["weekly_salary"]
            .as_f64()
            .filter(|n| *n >= 0.);
        list.push(Colleague {
            id,
            name,
            role,
            weekly,
        });
    }
    list.sort_by_key(|m| {
        (
            match m.role.as_str() {
                "HeadCoach" => 0,
                "TrainingCoach" => 1,
                "Scouter" => 2,
                "Analyst" => 3,
                _ => 4,
            },
            m.id,
        )
    });
    Ok(list)
}
pub(super) fn read(ctx: &StableServerCtx<'_>, selection: Selection) -> Result<Report, String> {
    let (id, preloaded) = match selection {
        Selection::Person(id) => (id, None),
        Selection::Team(team) => {
            let rows = members(ctx, team)?;
            (rows.first().ok_or("no_results")?.id, Some(rows))
        }
    };
    let d = records::read_document(ctx, RecordKind::Staff, id)?;
    let role = d["role"]
        .as_str()
        .ok_or("unsupported_record_shape")?
        .to_owned();
    let name = d["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("record_unavailable")?
        .to_owned();
    let contract = d["contract"].clone();
    let (club, crest, rows) = if let Some(team) = signed_team(&contract)? {
        let rows = if let Some(r) = preloaded {
            r
        } else {
            members(ctx, team)?
        };
        if !rows
            .iter()
            .any(|r| r.id == id && r.role == role && r.name == name)
        {
            return Err("stale_preview".into());
        }
        let crest = ctx
            .record_get_string(RecordKindV1::Team, team, "logo")
            .filter(|s| !s.is_empty() && s.len() < 512);
        (Some((team, club_name(ctx, team)?)), crest, rows)
    } else {
        (None, None, Vec::new())
    };
    let profile = Profile {
        id,
        name,
        age: d["age"].as_u64(),
        role,
        club,
        contract,
        skills: SKILLS.map(|s| d["stat"][s].clone()),
        members: rows,
    };
    Ok(Report { profile, crest })
}
impl EditorState {
    pub(super) fn staff_destinations(
        &mut self,
        ctx: &StableServerCtx<'_>,
        staff: usize,
    ) -> Result<Response, String> {
        let c = staff_contract(ctx, staff)?;
        let home = releasable_team(&c)?;
        let mut excluded = BTreeSet::from([home]);
        if staff_role(ctx, staff)? == "HeadCoach" {
            for id in ctx.record_ids(RecordKindV1::Staff) {
                if staff_role(ctx, id)? == "HeadCoach" {
                    if let Some(team) = signed_team(&staff_contract(ctx, id)?)? {
                        excluded.insert(team);
                    }
                }
            }
        }
        let clubs = self
            .roster_index(ctx, RecordKind::Team)?
            .records
            .iter()
            .filter(|r| !excluded.contains(&r.id))
            .map(|r| (r.id, r.name.clone()))
            .collect();
        Ok(Response::StaffDestinations { staff, clubs })
    }
    pub(super) fn staff_preview(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        plan: Box<Plan>,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        self.preview = None;
        let base = &plan.base;
        let id = base.id;
        check(ctx, &plan)?;
        match &plan.task {
            Task::Edit(edits) => {
                let after = base.project(edits)?;
                self.preview_edits(ctx, edits.clone())?;
                let p = self.preview.as_mut().ok_or("stale_preview")?;
                let Operation::Edits(batch) = &mut p.operation else {
                    unreachable!()
                };
                if batch.edits != *edits || p.changes.len() != edits.len() {
                    self.preview = None;
                    return Err("stale_preview".into());
                }
                batch.scope = Some(Box::new(ScopeGuard::Staff {
                    before: base.clone(),
                    after,
                }));
            }
            Task::Move((team, _)) => {
                let (_, after) = moved_staff_contract(&base.contract, *team)?;
                for v in [&base.contract, &after] {
                    crate::contract_wire::encode(v)?;
                }
                self.dispatch(
                    ctx,
                    Request::StaffMovePreview {
                        staff: id,
                        team: *team,
                    },
                    owner,
                )?;
            }
            Task::Release => {
                releasable_team(&base.contract)?;
                crate::contract_wire::encode(&base.contract)?;
                self.dispatch(
                    ctx,
                    Request::ReleasePreview {
                        kind: RecordKind::Staff,
                        id,
                    },
                    owner,
                )?;
            }
        }
        let p = self.preview.as_mut().ok_or("stale_preview")?;
        p.staff = Some(plan.clone());
        Ok(Response::StaffReview {
            token: p.token,
            plan,
        })
    }
}
pub(super) fn check(ctx: &StableServerCtx<'_>, plan: &Plan) -> Result<(), String> {
    if read(ctx, Selection::Person(plan.base.id))?.profile != plan.base {
        return Err("stale_preview".into());
    }
    if let Task::Move((team, name)) = &plan.task {
        if club_name(ctx, *team)? != *name {
            return Err("stale_preview".into());
        }
    }
    Ok(())
}
