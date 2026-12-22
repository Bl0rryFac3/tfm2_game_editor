//! One-off wage reviews for signed, continuous year-end extensions.
//! A "Resign" negotiation by itself is not evidence of a completed renewal.
use mod_api_stable::{RecordKindV1, StableServerCtx};
use serde::Deserialize;
use serde_json::Value;

use crate::economy::{contract_dates_in_order, SalaryBounds};
use crate::protocol::{Edit, RecordId, RecordKind};
use crate::records::WAGE_KEY;

#[derive(Deserialize)]
struct Snapshot {
    #[serde(default)]
    contract: Value,
    #[serde(default)]
    past_contracts: Value,
    #[serde(default)]
    retirement: Value,
    #[serde(default)]
    academy_of: Value,
}

#[derive(PartialEq, Debug)]
pub(super) struct Renewal {
    id: RecordId,
    team: RecordId,
    start: String,
    end: String,
    // The reviewed boundary includes its actual history row. A change to its
    // pay, fee or position must invalidate the whole batch, including Undo.
    previous: Value,
    history_len: usize,
    retirement: Value,
}

impl Snapshot {
    fn load(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Self, String> {
        let raw = ctx.record_get_json(RecordKindV1::Athlete, id, "").ok_or("record_unavailable")?;
        serde_json::from_str(&raw).map_err(|_| "unsupported_record_shape".into())
    }

    fn renewal(&self, id: RecordId) -> Option<Renewal> {
        // Active and a well-formed announced retirement can both hold a
        // signed wage. A decision is never permission to extend that term.
        let known_status = self.retirement == "Active"
            || crate::records::decided_year(&self.retirement).is_some();
        if !known_status || !self.academy_of.is_null() || self.contract.as_object()?.len() != 1 {
            return None;
        }
        let signed = self.contract.get("InContract")?;
        let history = self.past_contracts.as_array()?;
        let previous = history.last()?;
        // No such flags appear on ordinary signed records in the tested host.
        // Never infer a normal renewal from a positive or ambiguous flag.
        for key in ["loan", "academy"] {
            if signed.get(key).is_some_and(|v| v.as_bool() != Some(false)) {
                return None;
            }
        }
        let team = signed["team_id"].as_u64()?;
        let start = signed["start_date"].as_str()?;
        let end = signed["end_date"].as_str()?;
        let previous_start = previous["start_date"].as_str()?;
        // This exact boundary was verified against both sides of two rollovers.
        // Skip transfers, interrupted service, academy promotions and loan returns.
        if previous["team_id"].as_u64()? != team
            || previous["loan"].as_bool()? || previous["academy"].as_bool()?
            || signed["transfer_fee"].as_f64()? != 0.0
            || previous["end_date"].as_str()? != start
            || start.get(4..) != Some("-12-31T23:59:59")
            || !contract_dates_in_order(previous_start, start)?
            || !contract_dates_in_order(start, end)?
            || previous_start.get(..10)? >= start.get(..10)? || start.get(..10)? >= end.get(..10)?
        {
            return None;
        }
        Some(Renewal {
            id, team: team.try_into().ok()?, start: start.into(), end: end.into(),
            previous: previous.clone(), history_len: history.len(),
            retirement: self.retirement.clone(),
        })
    }
}

pub(super) fn plan(
    ctx: &StableServerCtx<'_>, ids: Vec<RecordId>, bounds: SalaryBounds,
) -> Result<(Vec<Edit>, Vec<Renewal>), String> {
    let mut edits = Vec::new();
    let mut terms = Vec::new();
    for id in ids {
        let row = Snapshot::load(ctx, id)?;
        let Some(renewal) = row.renewal(id) else { continue };
        let wage = &row.contract["InContract"]["weekly_salary"];
        let after = bounds.clamp(wage)?;
        if &after != wage && super::employment::eligible(ctx, id)? {
            edits.push(Edit {
                kind: RecordKind::Athlete, id, key: WAGE_KEY.into(), before: wage.clone(), after,
            });
            terms.push(renewal);
        }
    }
    Ok((edits, terms))
}

pub(super) fn validate(ctx: &StableServerCtx<'_>, terms: &[Renewal]) -> Result<(), String> {
    for expected in terms {
        let current = Snapshot::load(ctx, expected.id)?;
        if current.renewal(expected.id).as_ref() != Some(expected) {
            return Err("stale_preview".into());
        }
    }
    Ok(())
}
