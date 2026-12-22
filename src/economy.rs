//! Typed calculations for wages, contract dates, and transfer previews.

use serde_json::Value;

use crate::protocol::RecordId;

pub(crate) const MAX_MONEY: i64 = 1_000_000_000_000_000;
pub(crate) const SQUAD_STATUSES: &[&str] = &["Core", "Important", "General", "Sub", "Prospect"];

#[derive(Clone, Copy)]
pub(crate) struct BonusClause {
    pub(crate) key: &'static str,
    variant: &'static str,
    property: &'static str,
}

pub(crate) const LEAGUE: &str = "contract.league_bonus";
pub(crate) const RANK: &str = "contract.league_rank";

// These enum variants and members are serialized by the 0.7.4 game build.
pub(crate) const BONUS_CLAUSES: &[BonusClause] = &[
    BonusClause { key: "contract.pog_bonus", variant: "OnPog", property: "bonus" },
    BonusClause { key: LEAGUE, variant: "OnLeagueRank", property: "bonus" },
    BonusClause { key: RANK, variant: "OnLeagueRank", property: "rank" },
    BonusClause { key: "contract.match_bonus", variant: "OnMatch", property: "bonus" },
    BonusClause { key: crate::fixtures::ID, variant:"OnMatch", property:"match_id" },
    BonusClause { key: "contract.win_bonus", variant: "OnWin", property: "bonus" },
];

impl BonusClause {
    pub(crate) fn for_key(key: &str) -> Option<Self> {
        BONUS_CLAUSES.iter().copied().find(|clause| clause.key == key)
    }

    pub(crate) fn is_rank(self) -> bool {
        self.property == "rank"
    }

    fn clause_index(self, incentives: &[Value]) -> Result<Option<usize>, &'static str> {
        let mut matches = incentives.iter().enumerate()
            .filter(|(_, incentive)| incentive.get(self.variant).is_some());
        let index = matches.next().map(|(index, _)| index);
        if matches.next().is_some() {
            return Err("ambiguous_contract_bonus");
        }
        Ok(index)
    }

    pub(crate) fn field_value(self, incentives: &[Value]) -> Result<Value, &'static str> {
        self.clause_index(incentives)?.map_or(Ok(Value::Null), |index| {
            incentives[index].get(self.variant).and_then(|clause| clause.get(self.property))
                .filter(|value| if self.is_rank() || self.key==crate::fixtures::ID { value.is_u64() } else { value.is_number() })
                .cloned().ok_or("unsupported_contract_bonus")
        })
    }

    fn new_clause(self, value: Value) -> Value {
        let entry = match self.variant {
            "OnLeagueRank" => serde_json::json!({ "bonus": value, "rank": 1 }),
            "OnMatch" => serde_json::json!({ "bonus": value, "match_id": null }),
            _ => serde_json::json!({ "bonus": value }),
        };
        serde_json::json!({ (self.variant): entry })
    }

    pub(crate) fn rewrite(self, incentives: &mut Vec<Value>, value: &Value) -> Result<(), &'static str> {
        let index = self.clause_index(incentives)?;
        match (index, value) {
            (None, Value::Null) => Ok(()),
            (None, _) if self.is_rank() || self.key==crate::fixtures::ID => Err("unsupported_contract_bonus"),
            (None, _) => {
                incentives.push(self.new_clause(value.clone()));
                Ok(())
            }
            (Some(index), Value::Null) => {
                let current = self.field_value(incentives)?;
                // Accept exactly the reviewed members. Never erase an unknown term.
                let mut expected = self.new_clause(current);
                if self.key == LEAGUE {
                    let rank = incentives[index]["OnLeagueRank"]["rank"].as_u64()
                        .filter(|n| (1..=10).contains(n)).ok_or("unsupported_contract_bonus")?;
                    expected["OnLeagueRank"]["rank"] = Value::from(rank);
                }
                if self.key==crate::fixtures::AMOUNT {
                    let id=incentives[index]["OnMatch"]["match_id"].as_u64().ok_or("unsupported_contract_bonus")?;
                    expected["OnMatch"]["match_id"]=Value::from(id);
                }
                if self.is_rank() || self.key==crate::fixtures::ID || incentives[index] != expected {
                    return Err("contract_bonus_remove_conflict");
                }
                incentives.remove(index);
                Ok(())
            }
            (Some(index), _) => {
                let current = incentives[index].get_mut(self.variant)
                    .and_then(|clause| clause.get_mut(self.property)).ok_or("unsupported_contract_bonus")?;
                *current = value.clone();
                Ok(())
            }
        }
    }
}

pub(crate) struct SalaryBounds {
    min: Option<i64>,
    max: Option<i64>,
}

impl SalaryBounds {
    pub(crate) fn new(min: Option<i64>, max: Option<i64>) -> Result<Self, &'static str> {
        if min.is_none() && max.is_none()
            || min
                .into_iter()
                .chain(max)
                .any(|value| !(0..=MAX_MONEY).contains(&value))
            || min.zip(max).is_some_and(|(min, max)| min > max)
        {
            return Err("invalid_salary_bounds");
        }
        Ok(Self { min, max })
    }

    pub(crate) fn clamp(&self, wage: &Value) -> Result<Value, &'static str> {
        let amount = wage
            .as_f64()
            .filter(|amount| *amount >= 0.0)
            .ok_or("wage_unavailable")?;
        if let Some(min) = self.min.filter(|bound| amount < *bound as f64) {
            return Ok(Value::from(min));
        }
        if let Some(max) = self.max.filter(|bound| amount > *bound as f64) {
            return Ok(Value::from(max));
        }
        Ok(wage.clone())
    }
}

/// The game's contract display treats a year as 52 weekly payments.
pub(crate) fn annual_wage(weekly: &Value) -> Option<f64> {
    let amount = weekly.as_f64().filter(|amount| *amount >= 0.0)? * 52.0;
    amount.is_finite().then_some(amount)
}

struct ContractDate<'a> {
    day: &'a str,
    suffix: &'a str,
    ordinal: u32,
}

impl<'a> ContractDate<'a> {
    fn parse(value: &'a str) -> Option<Self> {
        let day = value.get(..10)?;
        let bytes = day.as_bytes();
        if bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }

        let year = decimal(day.get(..4)?)?;
        let month = usize::try_from(decimal(day.get(5..7)?)?)
            .ok()?
            .checked_sub(1)?;
        let day_number = decimal(day.get(8..)?)?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        if year == 0 || !(1..=*days.get(month)?).contains(&day_number) {
            return None;
        }

        let suffix = value.get(10..)?;
        if !suffix.is_empty() && !valid_time(suffix) {
            return None;
        }
        let y = year - 1;
        let ordinal = 365 * y + y / 4 - y / 100 + y / 400
            + days[..month].iter().sum::<u32>() + day_number;
        Some(Self { day, suffix, ordinal })
    }
}

fn decimal(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn valid_time(suffix: &str) -> bool {
    let Some(time) = suffix.strip_prefix('T') else {
        return false;
    };
    let Some(clock) = time.get(..8) else {
        return false;
    };
    let bytes = clock.as_bytes();
    if bytes[2] != b':' || bytes[5] != b':' {
        return false;
    }
    if !clock
        .get(..2)
        .and_then(decimal)
        .is_some_and(|hour| hour < 24)
        || !clock
            .get(3..5)
            .and_then(decimal)
            .is_some_and(|minute| minute < 60)
        || !clock
            .get(6..)
            .and_then(decimal)
            .is_some_and(|second| second < 60)
    {
        return false;
    }
    match time.get(8..) {
        Some("") => true,
        Some(remainder) => remainder.strip_prefix('.').is_some_and(|fraction| {
            (1..=9).contains(&fraction.len()) && fraction.bytes().all(|byte| byte.is_ascii_digit())
        }),
        None => false,
    }
}

pub(crate) fn is_contract_date(value: &str) -> bool {
    ContractDate::parse(value).is_some()
}

pub(crate) fn contract_date_only(value: &str) -> Option<&str> {
    ContractDate::parse(value).map(|date| date.day)
}

/// Changes only the calendar day in a known game date. Full timestamp input is
/// accepted only with the original suffix so undo can use the exact wire value.
pub(crate) fn rewrite_contract_date(existing: &str, requested: &str) -> Option<String> {
    let existing = ContractDate::parse(existing)?;
    let requested = ContractDate::parse(requested)?;
    if !requested.suffix.is_empty() && requested.suffix != existing.suffix {
        return None;
    }
    Some(format!("{}{}", requested.day, existing.suffix))
}

/// Difference between the two calendar dates. This is neither time left
/// nor an inclusive count of paid days. Reject reversed clocks on one date.
pub(crate) fn contract_span(start: &str, end: &str) -> Option<u32> {
    let (start, end) = (ContractDate::parse(start)?, ContractDate::parse(end)?);
    ordered(&start, &end).then(|| end.ordinal - start.ordinal)
}

/// Compares calendar days even when one input has no time precision. When
/// both values have timestamps, a same-day end must also follow the start time.
pub(crate) fn contract_dates_in_order(start: &str, end: &str) -> Option<bool> {
    let start = ContractDate::parse(start)?;
    let end = ContractDate::parse(end)?;
    Some(ordered(&start, &end))
}

fn ordered(start: &ContractDate<'_>, end: &ContractDate<'_>) -> bool {
    match start.ordinal.cmp(&end.ordinal) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal if !start.suffix.is_empty() && !end.suffix.is_empty() => {
            time_order(start.suffix) <= time_order(end.suffix)
        }
        std::cmp::Ordering::Equal => true,
    }
}

fn time_order(suffix: &str) -> (&str, &str) {
    let (clock, fraction) = suffix.split_once('.').unwrap_or((suffix, ""));
    (clock, fraction.trim_end_matches('0'))
}

#[derive(Debug, PartialEq)]
pub(crate) struct TransferQuote {
    contract: Value,
    source_team: Option<RecordId>,
    fee: f64,
}

#[derive(Debug, PartialEq)]
pub(crate) struct TransferCashFlow {
    pub(crate) buyer: f64,
    pub(crate) seller: f64,
}

impl TransferQuote {
    pub(crate) fn new(
        contract: Value,
        destination: RecordId,
        fee: Option<f64>,
    ) -> Result<Self, &'static str> {
        let fields = contract
            .as_object()
            .filter(|value| value.len() == 1)
            .ok_or("unsupported_contract_shape")?;
        let source_team = if let Some(signed) = fields.get("InContract") {
            Some(
                signed
                    .get("team_id")
                    .and_then(Value::as_u64)
                    .and_then(|id| RecordId::try_from(id).ok())
                    .ok_or("unsupported_contract_shape")?,
            )
        } else if fields
            .get("FreeAgent")
            .and_then(|free| free.get("requests"))
            .is_some_and(Value::is_array)
        {
            None
        } else {
            return Err("unsupported_contract_shape");
        };
        if source_team == Some(destination) {
            return Err("same_team");
        }

        let fee = fee.unwrap_or(0.0);
        if !(0.0..=MAX_MONEY as f64).contains(&fee) {
            return Err("invalid_transfer_fee");
        }
        if source_team.is_none() && fee > 0.0 {
            return Err("free_agent_fee_unsupported");
        }

        Ok(Self {
            contract,
            source_team,
            fee,
        })
    }

    pub(crate) fn source_team(&self) -> Option<RecordId> {
        self.source_team
    }

    /// Lump sum requested for the new transfer. Defaults to zero.
    pub(crate) fn fee(&self) -> f64 {
        self.fee
    }

    pub(crate) fn weekly_salary(&self) -> Option<&Value> {
        let wage = self.contract.get("InContract")?.get("weekly_salary")?;
        (wage.as_f64()? >= 0.0).then_some(wage)
    }

    #[cfg(test)]
    pub(crate) fn start_date(&self) -> Option<&str> {
        self.contract
            .get("InContract")?
            .get("start_date")?
            .as_str()
            .filter(|date| is_contract_date(date))
    }

    pub(crate) fn end_date(&self) -> Option<&str> {
        self.contract
            .get("InContract")?
            .get("end_date")?
            .as_str()
            .filter(|date| is_contract_date(date))
    }

    /// Fee recorded on the existing signed contract. It is historic contract
    /// data and does not establish the amount of the proposed transaction.
    #[cfg(test)]
    pub(crate) fn stored_fee(&self) -> Option<&Value> {
        let stored = self.contract.get("InContract")?.get("transfer_fee")?;
        (stored.as_f64()? >= 0.0).then_some(stored)
    }

    /// Gross cash movement from the typed transfer operation. Keeps forecasts
    /// independent of game-side budget allocation, history, or new fair wages.
    pub(crate) fn cash_flow(&self) -> Option<TransferCashFlow> {
        self.source_team.map(|_| TransferCashFlow {
            buyer: -self.fee,
            seller: self.fee,
        })
    }

    pub(crate) fn matches_contract(&self, current: &Value) -> bool {
        &self.contract == current
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn contract_date_replacement_preserves_exact_storage_format_and_time() {
        let previous = "2026-06-30T23:59:59.050";
        let next = rewrite_contract_date(previous, "2028-02-29").unwrap();
        assert_eq!(next, "2028-02-29T23:59:59.050");
        assert_eq!(
            rewrite_contract_date(&next, previous).as_deref(),
            Some(previous)
        );
        assert_eq!(
            rewrite_contract_date(previous, "2028-02-29T23:59:59.06"),
            None
        );
        assert_eq!(
            rewrite_contract_date("2026-06-30", "2026-02-01").as_deref(),
            Some("2026-02-01")
        );
        assert_eq!(rewrite_contract_date("2026-06-30", previous), None);
    }

    #[test]
    fn calendar_and_chronological_limits_cover_invalid_and_mixed_inputs() {
        assert!(is_contract_date("2000-02-29T00:00:00"));
        assert!(!is_contract_date("1900-02-29"));
        assert!(!is_contract_date("2026-01-01T24:00:00"));
        assert!(!is_contract_date("2026-01-01T08:00:00."));
        assert!(!is_contract_date("2026-01-01T08:00:00Z"));
        assert!(!is_contract_date("2026-01-α1"));
        assert_eq!(
            contract_dates_in_order("2026-04-16", "2026-04-15T23:59:59"),
            Some(false)
        );
        assert_eq!(
            contract_dates_in_order("2026-04-16", "2026-04-16T00:00:00"),
            Some(true)
        );
        assert_eq!(
            contract_dates_in_order("2026-04-16T08:00:00", "2026-04-16T07:59:59"),
            Some(false)
        );
        assert_eq!(
            contract_dates_in_order("2026-04-16T08:00:00.050", "2026-04-16T08:00:00.05"),
            Some(true)
        );
    }

    #[test]
    fn wage_limits_preserve_in_range_values_and_validate_bounds() {
        let limits = SalaryBounds::new(Some(25), Some(100)).unwrap();
        assert_eq!(limits.clamp(&json!(24.9)), Ok(json!(25)));
        assert_eq!(limits.clamp(&json!(101)), Ok(json!(100)));
        assert_eq!(limits.clamp(&json!(80.5)), Ok(json!(80.5)));
        assert_eq!(limits.clamp(&json!(-1)), Err("wage_unavailable"));
        assert!(SalaryBounds::new(Some(100), Some(25)).is_err());
        assert!(SalaryBounds::new(None, Some(MAX_MONEY + 1)).is_err());
        assert!(SalaryBounds::new(None, None).is_err());
        assert_eq!(annual_wage(&json!(10.5)), Some(546.0));
        assert_eq!(annual_wage(&json!(-1)), None);
    }

    fn signed() -> Value {
        json!({"InContract": {
            "team_id": 1, "weekly_salary": 100, "start_date": "2026-01-01T00:00:00",
            "end_date": "2026-12-31T23:59:59", "transfer_fee": 793,
            "incentives": [{"OnWin": {"bonus": 20}}], "transfer_requests": [],
        }})
    }

    #[test]
    fn contracted_transfers_keep_terms_and_distinguish_new_fee_from_history() {
        let contract = signed();
        let quote = TransferQuote::new(contract.clone(), 2, Some(200.0)).unwrap();
        assert_eq!(quote.source_team(), Some(1));
        assert_eq!(quote.fee(), 200.0);
        assert_eq!(quote.stored_fee(), Some(&json!(793)));
        assert_eq!(quote.weekly_salary(), Some(&json!(100)));
        assert_eq!(quote.start_date(), Some("2026-01-01T00:00:00"));
        assert_eq!(quote.end_date(), Some("2026-12-31T23:59:59"));
        assert_eq!(
            quote.cash_flow(),
            Some(TransferCashFlow {
                buyer: -200.0,
                seller: 200.0
            })
        );
        assert!(quote.matches_contract(&contract));
        let mut amended = contract.clone();
        amended["InContract"]["transfer_requests"] = json!([{}]);
        assert!(!quote.matches_contract(&amended));
        assert_eq!(
            TransferQuote::new(contract.clone(), 1, None),
            Err("same_team")
        );
        assert_eq!(
            TransferQuote::new(contract.clone(), 2, Some(f64::NAN)),
            Err("invalid_transfer_fee")
        );
        assert_eq!(TransferQuote::new(contract, 2, None).unwrap().fee(), 0.0);
    }

    #[test]
    fn free_agents_have_no_paid_fee_or_presumed_financial_terms() {
        let free_agent = json!({"FreeAgent": {"requests": []}});
        let quote = TransferQuote::new(free_agent.clone(), 2, None).unwrap();
        assert_eq!(quote.source_team(), None);
        assert_eq!(quote.weekly_salary(), None);
        assert_eq!(quote.cash_flow(), None);
        assert_eq!(
            TransferQuote::new(free_agent, 2, Some(1.0)),
            Err("free_agent_fee_unsupported")
        );
        assert_eq!(
            TransferQuote::new(json!({"Unrecognized": {}}), 2, None),
            Err("unsupported_contract_shape")
        );
    }
}
