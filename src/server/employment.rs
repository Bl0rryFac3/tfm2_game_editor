//! A live Athlete does not expose PlayerDealState.loans in ABI 13.
//! Never authorize a write from an offline save or an inferred swap.
use super::*;

const LOCK: &str = "agreement_unclear";

fn flagged(d: &Value) -> bool {
    d.as_object().is_some_and(|fields| {
        fields.iter().any(|(key, v)| {
            if v.is_null() {
                return false;
            }
            // The option amount may be zero. An unfamiliar explicit term is
            // evidence of uncertainty, never a live deal identifier.
            key == "option_fee" || (key.to_ascii_lowercase().contains("loan") && v != false)
        })
    })
}

fn unclear_variant(d: &Value) -> bool {
    let agreement = &d["contract"];
    let body = match (agreement.get("InContract"), agreement.get("FreeAgent")) {
        (Some(signed), None) => signed,
        (None, Some(free)) => free,
        _ => return true,
    };
    !body.is_object() || [d, agreement, body].into_iter().any(flagged)
}

// The same pattern occurs for actual returns and simultaneous reciprocal
// movements. Even a matching second player is not a live deal identifier.
pub(crate) fn risk(d: &Value) -> bool {
    let agreement = &d["contract"];
    let c = &agreement["InContract"];
    if unclear_variant(d) {
        return true;
    }
    if c.is_null() {
        return false;
    }
    let Some(rows) = d["past_contracts"].as_array() else {
        return true;
    };
    if rows.is_empty() {
        return false;
    }
    fn day(v: &Value) -> Option<&str> {
        v.as_str().and_then(crate::economy::contract_date_only)
    }
    let (Some(start), Some(team)) = (day(&c["start_date"]), c["team_id"].as_u64()) else {
        return true;
    };
    // Check every row. Invalid or reordered history must not hide a boundary.
    rows.iter().any(|r| {
        let (Some(end), Some(old)) = (day(&r["end_date"]), r["team_id"].as_u64()) else {
            return true;
        };
        if end > start {
            return true;
        }
        if end < start || old == team {
            return false;
        }
        let amount = |v: &Value| v.as_f64().filter(|x| x.is_finite() && *x >= 0.);
        !matches!(
            (amount(&c["transfer_fee"]), amount(&c["weekly_salary"]), amount(&r["weekly_salary"])),
            (Some(fee), Some(pay), Some(prior)) if fee > 0. && pay != prior
        )
    })
}

// The operation already pins the agreement. Pin the separate identity and
// history as well, including across Undo. Do not compare unrelated stats.
#[derive(PartialEq)]
pub(super) struct History {
    player: RecordId,
    identity: Value,
}

impl History {
    fn capture(player: RecordId, d: &Value) -> Self {
        Self {
            player,
            identity: json!([
                d["name"],
                d["past_contracts"],
                d["academy_of"],
                d["retirement"]
            ]),
        }
    }

    pub(super) fn review(ctx: &StableServerCtx<'_>, player: RecordId) -> Result<Self, String> {
        let d = records::read_document(ctx, RecordKind::Athlete, player)?;
        if risk(&d) {
            return Err(LOCK.into());
        }
        Ok(Self::capture(player, &d))
    }

    pub(super) fn check(&self, d: &Value) -> Result<(), String> {
        if *self != Self::capture(self.player, d)
            || unclear_variant(d)
        {
            return Err("stale_preview".into());
        }
        Ok(())
    }

    pub(super) fn recheck(&self, ctx: &StableServerCtx<'_>) -> Result<(), String> {
        self.check(&records::read_document(
            ctx,
            RecordKind::Athlete,
            self.player,
        )?)
    }
}

// Salary rules apply to eligible agreements only. Never swallow an SDK read
// error or turn a partial failure into a smaller preview.
pub(crate) fn eligible(ctx: &StableServerCtx<'_>, player: RecordId) -> Result<bool, String> {
    Ok(!risk(&records::read_document(
        ctx,
        RecordKind::Athlete,
        player,
    )?))
}

// Presentation only. A prior loan is evidence about a completed spell,
// never permission to modify a current deal. Look past an immediate
// same-day renewal without exposing the complete history to the client.
pub(crate) fn notice(d: &Value) -> Option<crate::roster::ContractNotice> {
    use crate::roster::ContractNotice;
    let term = d["contract"].get("InContract")?;
    if !risk(d) {
        return None;
    }
    let previous = (|| {
        let club = term["team_id"].as_u64()?;
        let start = crate::economy::contract_date_only(term["start_date"].as_str()?)?;
        let mut candidates = d["past_contracts"].as_array()?.iter().filter(|h| {
            h["team_id"].as_u64().is_some_and(|v| v != club)
                && h["end_date"]
                    .as_str()
                    .and_then(crate::economy::contract_date_only)
                    == Some(start)
        });
        let row = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some((
            usize::try_from(row["team_id"].as_u64()?).ok()?,
            row["loan"].as_bool()?,
        ))
    })();
    Some(ContractNotice { previous })
}

// The game emits TransferCompleted for loan returns, even when the
// returning player renews in the same update. Validate the origin of
// automatic wage adjustments separately from an explicit editor transfer.
pub(crate) fn event_origin(d: &Value, from: Option<usize>, to: usize) -> bool {
    if risk(d) {
        return false;
    }
    let term = &d["contract"]["InContract"];
    if term["team_id"].as_u64() != Some(to as u64) {
        return false;
    }
    let Some(h) = d["past_contracts"].as_array() else {
        return false;
    };
    let Some(src) = from else {
        // A free signing can have prior history, but a coincident change
        // of clubs cannot be attributed safely to a free-agent event.
        if h.is_empty() {
            return true;
        }
        let Some(start) = term["start_date"]
            .as_str()
            .and_then(crate::economy::contract_date_only)
        else {
            return false;
        };
        return h.iter().all(|r| {
            r["end_date"]
                .as_str()
                .and_then(crate::economy::contract_date_only)
                .is_some_and(|end| end < start)
        });
    };
    let (Some((r, earlier)), Some(start)) = (
        h.split_last(),
        term["start_date"].as_str().and_then(crate::economy::contract_date_only),
    ) else {
        return false;
    };
    // The event only names clubs. A second spell at this boundary can
    // describe a return or another move, even if the last row looks valid.
    earlier.iter().all(|row| {
        row["end_date"]
            .as_str()
            .and_then(crate::economy::contract_date_only)
            .is_some_and(|end| end < start)
    }) && src != to
        && r["team_id"].as_u64() == Some(src as u64)
        && r["loan"] == false
        && r["academy"] == false
        && r["end_date"].is_string()
        && r["end_date"] == term["start_date"]
}
