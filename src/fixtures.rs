//! A match incentive is scoped to a scheduled series. Never infer a universal id.
use crate::{economy, protocol::Edit};
use mod_api_stable::{RecordKindV1, StableServerCtx};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const AMOUNT: &str = "contract.match_bonus";
pub(crate) const ID: &str = "contract.match_id";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub id: usize,
    pub date: String,
    pub home: usize,
    pub away: usize,
    need: usize,
}

fn read(ctx: &StableServerCtx<'_>, id: usize, deal: &Value) -> Option<Game> {
    let record: Value =
        serde_json::from_str(&ctx.record_get_json(RecordKindV1::Match, id, "")?).ok()?;
    let term = &deal["InContract"];
    let club = term["team_id"].as_u64()? as usize;
    let date = record["date"].as_str()?;
    let team = |k: &str| {
        let v = &record[k];
        if v.as_object()?.len() != 1 {
            return None;
        }
        usize::try_from(v["Normal"].as_u64()?).ok()
    };
    let (home, away) = (team("team1")?, team("team2")?);
    let need = usize::try_from(record["need_win"].as_u64()?).ok()?;
    if home == away
        || (home != club && away != club)
        || record["id"].as_u64()? != id as u64
        || id > u32::MAX as usize
        || record["running_state"] != "Wait"
        || record["game_rule"] != "Game5V5"
        || record["is_practice"] != false
        || record["is_room_practice"] != false
        || !record["replays"].as_array()?.is_empty()
        || need == 0
        || !record.get("tutorial_progress")?.is_null()
        || date.len() < 19
        || !economy::contract_dates_in_order(term["start_date"].as_str()?, date)?
        || !economy::contract_dates_in_order(date, term["end_date"].as_str()?)?
    {
        return None;
    }
    Some(Game {
        id,
        date: date.to_owned(),
        home,
        away,
        need,
    })
}

// Only the Clauses tab requests this list, outside the roster hot path.
pub(crate) fn list(ctx: &StableServerCtx<'_>, player: usize) -> Result<Vec<Game>, String> {
    let deal = crate::records::player_contract(ctx, player)?;
    let mut games = ctx
        .record_ids(RecordKindV1::Match)
        .into_iter()
        .filter_map(|id| read(ctx, id, &deal))
        .collect::<Vec<_>>();
    games.sort_by(|a, b| (&a.date, a.id).cmp(&(&b.date, b.id)));
    games.dedup_by_key(|g| g.id);
    games.truncate(64);
    Ok(games)
}

pub(crate) fn touched(edits: &[Edit]) -> bool {
    edits.iter().any(|e| matches!(e.key.as_str(), AMOUNT | ID))
}

// A missing ID is distinct from the genuine fixture #0. Removing the entire
// clause requires reviewing both fields. Retargeting preserves the amount.
pub(crate) fn validate(
    deal: &Value,
    edits: &[Edit],
    game: Option<&Game>,
) -> Result<(), &'static str> {
    if !touched(edits) {
        return if game.is_none() {
            Ok(())
        } else {
            Err("stale_preview")
        };
    }
    let list = deal["InContract"]["incentives"]
        .as_array()
        .ok_or("unsupported_contract_bonus")?;
    let project = |key: &str| -> Result<Value, &'static str> {
        let old = economy::BonusClause::for_key(key)
            .ok_or("field_unavailable")?
            .field_value(list)?;
        Ok(edits
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.after.clone())
            .unwrap_or(old))
    };
    let (amount, id) = (project(AMOUNT)?, project(ID)?);
    match game {
        None if id.is_null() && amount.is_null() => Ok(()),
        Some(g) if amount.is_number() && id.as_u64() == Some(g.id as u64) => Ok(()),
        _ => Err("fx_choose"),
    }
}
impl Game {
    pub(crate) fn check(&self, ctx: &StableServerCtx<'_>, deal: &Value) -> Result<(), String> {
        if read(ctx, self.id, deal).as_ref() != Some(self) {
            return Err("fx_changed".into());
        }
        Ok(())
    }
}

// When changing or removing a live fixture, also guard the prior obligation.
// Completed, legacy and unrelated targets may still be cleared or replaced.
pub(crate) fn previous(ctx: &StableServerCtx<'_>, deal: &Value, edits: &[Edit]) -> Option<Game> {
    let id = edits.iter().find(|e| e.key == ID)?.before.as_u64()?;
    read(ctx, usize::try_from(id).ok()?, deal)
}
