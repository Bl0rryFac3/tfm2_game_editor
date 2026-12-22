//! Optional adjustment of wages on the SDK's completed transfer event.
use mod_api_stable::{ManagementEventKindV1, StableManagementEvent, StableServerCtx};
use serde::{Deserialize, Serialize};

use crate::economy::SalaryBounds;
use crate::protocol::{Edit, RecordId, RecordKind};
use crate::records;

const POLICY_KEY: &str = "signing_salary_policy_v1";

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SigningPolicy {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransferCompleted {
    from_team_id: serde_json::Value,
    athlete_id: RecordId,
    to_team_id: RecordId,
}

pub(crate) fn load(ctx: &StableServerCtx<'_>) -> Option<SigningPolicy> {
    let policy: SigningPolicy = serde_json::from_slice(&ctx.save_get_bytes(POLICY_KEY)?).ok()?;
    policy.bounds().ok()?;
    Some(policy)
}

pub(crate) fn save(ctx: &mut StableServerCtx<'_>, policy: Option<SigningPolicy>) -> Result<(), String> {
    if let Some(policy) = policy {
        policy.bounds()?;
    }
    let bytes = serde_json::to_vec(&policy).map_err(|_| "signing_policy_write_error")?;
    if !ctx.save_set_bytes(POLICY_KEY, &bytes) {
        return Err("signing_policy_write_error".into());
    }
    Ok(())
}

impl SigningPolicy {
    pub(crate) fn bounds(self) -> Result<SalaryBounds, &'static str> {
        SalaryBounds::new(self.min, self.max)
    }

    pub(crate) fn edit_for_event(self, ctx: &StableServerCtx<'_>, event: &StableManagementEvent) -> Option<Edit> {
        if event.kind != Some(ManagementEventKindV1::TransferCompleted) {
            return None;
        }
        let transfer: TransferCompleted = serde_json::from_str(&event.payload_json).ok()?;
        let origin = match transfer.from_team_id {
            serde_json::Value::Null => None,
            v => Some(usize::try_from(v.as_u64()?).ok()?),
        };
        let d = records::read_document(ctx, RecordKind::Athlete, transfer.athlete_id).ok()?;
        if !crate::server::employment::event_origin(&d, origin, transfer.to_team_id) {
            return None;
        }
        self.edit_for_transfer(ctx, transfer.athlete_id, transfer.to_team_id)
    }

    pub(crate) fn edit_for_transfer(self, ctx: &StableServerCtx<'_>, athlete: RecordId, destination: RecordId) -> Option<Edit> {
        self.checked_adjustment(ctx, athlete, destination).ok().flatten()
    }

    pub(crate) fn checked_adjustment(self, ctx: &StableServerCtx<'_>, athlete: RecordId, destination: RecordId)
        -> Result<Option<Edit>, String>
    {
        let (team, field) = records::signed_wage_and_team(ctx, athlete)?.ok_or("wage_unavailable")?;
        if team != destination { return Err("stale_preview".into()); }
        let after = self.bounds()?.clamp(&field.value)?;
        if after != field.value && !crate::server::employment::eligible(ctx, athlete)? {
            return Ok(None);
        }
        Ok((after != field.value).then_some(Edit {
            kind: RecordKind::Athlete,
            id: athlete,
            key: field.key,
            before: field.value,
            after,
        }))
    }
}
