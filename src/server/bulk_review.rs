//! Re-read full contracts and all twelve values, including players with no net change.
use super::*;
use crate::bulk::{self, Plan, Player, ROWS};

#[derive(PartialEq)]
pub(super) struct Snapshot {
    players: Vec<Player>,
    contracts: Vec<Value>,
}
fn read(ctx: &StableServerCtx<'_>, ids: &[usize]) -> Result<Snapshot, String> {
    if !bulk::valid_ids(ids) {
        return Err("bx_limit".into());
    }
    let mut out = Snapshot {
        players: vec![],
        contracts: vec![],
    };
    for &id in ids {
        let doc = records::read_document(ctx, RecordKind::Athlete, id)?;
        let name = doc["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .ok_or("record_unavailable")?
            .to_owned();
        let contract = &doc["contract"];
        let team = match (contract.get("InContract"), contract.get("FreeAgent")) {
            (Some(c), None) => {
                let team = c["team_id"]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("unsupported_contract_shape")?;
                let name = ctx
                    .record_get_string(RecordKindV1::Team, team, "name")
                    .unwrap_or_default();
                Some((team, name))
            }
            (None, Some(_)) => None,
            _ => return Err("unsupported_contract_shape".into()),
        };
        let mut stats = [0; bulk::FIELDS];
        for (i, k) in records::PLAYER_STATS.iter().enumerate() {
            stats[i] = doc["stat"][*k]
                .as_u64()
                .filter(|&x| x <= 100)
                .ok_or("bulk_field_unavailable")? as u8;
        }
        out.players.push(Player {
            id,
            name,
            team,
            age: doc["age"].as_u64(),
            stats,
        });
        out.contracts.push(contract.clone());
    }
    Ok(out)
}

pub(super) struct Guard {
    plan: Box<Plan>,
    contracts: Vec<Value>,
    current_page: Option<usize>,
}
impl Guard {
    pub(super) fn check(&self, ctx: &StableServerCtx<'_>, after: bool) -> Result<(), String> {
        let live = read(ctx, &self.plan.ids())?;
        if live.contracts != self.contracts
            || if after {
                live.players != self.plan.updated()
            } else {
                live.players != self.plan.players
            }
        {
            return Err("stale_preview".into());
        }
        Ok(())
    }
}
impl EditorState {
    pub(super) fn group_open(
        &mut self,
        ctx: &StableServerCtx<'_>,
        ids: Vec<usize>,
    ) -> Result<Response, String> {
        self.preview = None;
        self.group = None;
        let snap = read(ctx, &ids)?;
        let players = snap.players.clone();
        self.group = Some(snap);
        Ok(Response::Group(players))
    }
    pub(super) fn group_preview(
        &mut self,
        ctx: &StableServerCtx<'_>,
        plan: Box<Plan>,
    ) -> Result<Response, String> {
        self.preview = None;
        if !bulk::valid(&plan.rules) {
            return Err("invalid_edit_value".into());
        }
        let live = read(ctx, &plan.ids())?;
        if live.players != plan.players || self.group.as_ref() != Some(&live) {
            return Err("stale_preview".into());
        }
        let edits = plan.edits();
        if edits.is_empty() {
            return Err("no_change".into());
        }
        self.preview_edits(ctx, edits.clone())?;
        let p = self.preview.as_mut().ok_or("stale_preview")?;
        let Operation::Edits(batch) = &mut p.operation else {
            unreachable!()
        };
        if batch.edits != edits || p.changes.len() != edits.len() {
            self.preview = None;
            return Err("stale_preview".into());
        }
        batch.scope = Some(Box::new(ScopeGuard::Group(Guard {
            plan,
            contracts: live.contracts,
            current_page: None,
        })));
        let token = p.token;
        self.group_page(token, 0)
    }
    pub(super) fn group_page(&mut self, token: u64, page: usize) -> Result<Response, String> {
        let p = self
            .preview
            .as_mut()
            .filter(|p| p.token == token)
            .ok_or("preview_expired")?;
        let Operation::Edits(batch) = &mut p.operation else {
            return Err("stale_preview".into());
        };
        let Some(ScopeGuard::Group(g)) = batch.scope.as_deref_mut() else {
            return Err("stale_preview".into());
        };
        let cells = g.plan.cells();
        // The first page opens the review. Backtracking must withdraw final-page consent.
        let adjacent = g
            .current_page
            .map_or(page == 0, |last| last.abs_diff(page) == 1);
        if !adjacent || page >= cells.len().div_ceil(ROWS) {
            return Err("stale_preview".into());
        }
        g.current_page = Some(page);
        Ok(Response::GroupReview {
            token,
            page,
            total: cells.len(),
            cells: cells.into_iter().skip(page * ROWS).take(ROWS).collect(),
        })
    }
    pub(super) fn group_confirm(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        token: u64,
        plan: Box<Plan>,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        let p = self
            .preview
            .as_ref()
            .filter(|p| p.token == token)
            .ok_or("preview_expired")?;
        let Operation::Edits(batch) = &p.operation else {
            return Err("stale_preview".into());
        };
        let Some(ScopeGuard::Group(g)) = batch.scope.as_deref() else {
            return Err("stale_preview".into());
        };
        if g.plan != plan || g.current_page != plan.cells().len().div_ceil(ROWS).checked_sub(1) {
            return Err("stale_preview".into());
        }
        self.group = None;
        self.apply(ctx, token, owner)
    }
    pub(super) fn group_undo(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        token: u64,
        ids: Vec<usize>,
        owner: Option<usize>,
    ) -> Result<Response, String> {
        if token != self.undo_token
            || !matches!(self.undo.as_ref().and_then(|b|b.scope.as_deref()), Some(ScopeGuard::Group(g)) if g.plan.ids()==ids)
        {
            return Err("nothing_to_undo".into());
        }
        self.group = None;
        self.undo(ctx, owner)
    }
}
