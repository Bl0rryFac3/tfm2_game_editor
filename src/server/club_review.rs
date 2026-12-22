use super::*;
use crate::club::{Accounts, Report, KEYS};

// Read contracts directly, bypassing the browse cache even on Undo. Preserve
// member IDs as well as individual salaries. Equal totals can mask a transfer.
fn wages(ctx: &StableServerCtx<'_>, kind: RecordKindV1, team: usize) -> Option<Vec<(usize, f64)>> {
    let mut rows = Vec::new();
    for id in ctx.record_ids(kind) {
        let contract: Value =
            serde_json::from_str(&ctx.record_get_json(kind, id, "contract")?).ok()?;
        if contract.get("FreeAgent").is_some() || contract.as_str() == Some("FreeAgent") {
            continue;
        }
        let signed = contract.get("InContract")?;
        if signed["team_id"].as_u64()? != team as u64 {
            continue;
        }
        if kind == RecordKindV1::Athlete
            && ctx.record_get_string(kind, id, "retirement").as_deref() == Some("Retired")
        {
            continue;
        }
        let wage = signed["weekly_salary"]
            .as_f64()
            .filter(|n| *n >= 0. && n.is_finite())?;
        rows.push((id, wage));
    }
    rows.sort_unstable_by_key(|r| r.0);
    Some(rows)
}
pub(super) fn read(ctx: &StableServerCtx<'_>, team: usize) -> Result<Report, String> {
    let doc = records::read_document(ctx, RecordKind::Team, team)?;
    let name = doc["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("record_unavailable")?
        .to_owned();
    let amounts = KEYS.map(|k| doc[&k[5..]].clone());
    let wages = [
        wages(ctx, RecordKindV1::Athlete, team),
        wages(ctx, RecordKindV1::Staff, team),
    ];
    let info = [
        "fan_count",
        "popularity",
        "sponsor_grade",
        "sponsor_grade_score",
        "home_match_count",
        "total_home_attendance",
        "total_entrance_income",
        "scout_budget",
    ]
    .into_iter()
    .filter_map(|k| {
        let v = doc.get(k)?;
        (if k == "sponsor_grade" {
            v.as_str().is_some_and(|s| !s.is_empty() && s.len() < 50)
        } else if k == "sponsor_grade_score" {
            v.is_u64()
        } else {
            v.is_number()
        })
        .then(|| (k.to_owned(), v.clone()))
    })
    .collect();
    Ok(Report {
        accounts: Accounts {
            id: team,
            name,
            amounts,
            wages,
        },
        crest: doc["logo"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 512)
            .map(str::to_owned),
        info,
    })
}
pub(super) struct Guard {
    pub team: usize,
    base: Box<Accounts>,
    after: [Value; 3],
}
impl Guard {
    pub fn check(&self, ctx: &StableServerCtx<'_>, undo: bool) -> Result<(), String> {
        let mut live = read(ctx, self.team)?.accounts;
        if undo {
            if live.amounts != self.after {
                return Err("stale_preview".into());
            }
            live.amounts = self.base.amounts.clone();
        }
        if live != *self.base {
            return Err("stale_preview".into());
        }
        Ok(())
    }
}
impl EditorState {
    pub(super) fn club_preview(
        &mut self,
        ctx: &StableServerCtx<'_>,
        base: Box<Accounts>,
        inputs: [f64; 2],
    ) -> Result<Response, String> {
        self.preview = None;
        let team = base.id;
        let (after, edits) = base.plan(inputs)?;
        if edits.is_empty() {
            return Err("invalid_edit_value".into());
        }
        let guard = Guard { team, base, after };
        guard.check(ctx, false)?;
        self.preview_edits(ctx, edits.clone())?;
        let preview = self.preview.as_mut().ok_or("stale_preview")?;
        let Operation::Edits(batch) = &mut preview.operation else {
            unreachable!()
        };
        if batch.edits != edits || preview.changes.len() != edits.len() {
            self.preview = None;
            return Err("stale_preview".into());
        }
        batch.scope = Some(Box::new(ScopeGuard::Club(guard)));
        Ok(Response::ClubReview {
            team,
            token: preview.token,
            edits,
        })
    }
}

// Reconcile the full set of guarded fields after the final write. Individual path
// readback alone cannot detect a side effect on a previously written key.
pub(super) fn checked_batch(
    ctx: &mut StableServerCtx<'_>,
    guard: Option<&ScopeGuard>,
    undo: bool,
    edits: &[Edit],
    zeros: &StoredZeros,
) -> Result<(Vec<Edit>, StoredZeros), String> {
    let Some(guard) = guard else {
        return apply_recorded(ctx, edits, zeros);
    };
    guard.check(ctx, undo)?;
    let result = apply_recorded(ctx, edits, zeros);
    if let Ok((reverse, stored)) = &result {
        if guard.check(ctx, !undo).is_ok() {
            return result;
        }
        let _ = apply_recorded(ctx, reverse, stored);
    }
    guard
        .check(ctx, undo)
        .map_err(|_| "rollback_failed_restore_backup")?;
    match result {
        Err(reason) => Err(reason),
        Ok(_) => Err("readback_mismatch_restored".into()),
    }
}
