//! Design A uses the same projection on the client and career server.
//! Keep the original split (including any pre-existing difference from cash).
use crate::{
    contract_wire,
    economy::MAX_MONEY,
    protocol::{Edit, RecordKind},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub(crate) const KEYS: [&str; 3] = [
    "team.total_balance",
    "team.salary_budget",
    "team.transfer_budget",
];
type Wages = Option<Vec<(usize, f64)>>;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Accounts {
    pub id: usize,
    pub name: String,
    pub amounts: [Value; 3],
    pub wages: [Wages; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub accounts: Accounts,
    pub crest: Option<String>,
    pub info: std::collections::BTreeMap<String, Value>,
}
fn amount(v: &Value) -> Result<f64, &'static str> {
    v.as_f64()
        .filter(|v| (0.0..=MAX_MONEY as f64).contains(v))
        .ok_or("cb_range")
}
fn typed(template: &Value, n: f64) -> Result<Value, &'static str> {
    if !(0.0..=MAX_MONEY as f64).contains(&n) {
        return Err("cb_range");
    }
    if template.is_f64() {
        Ok(Value::from(n))
    } else if template.is_i64() && n.fract() == 0.0 {
        Ok(Value::from(n as i64))
    } else {
        Err("cb_range")
    }
}
impl Accounts {
    pub fn payroll(&self, i: usize) -> Option<f64> {
        let total = self.wages[i].as_ref()?.iter().map(|(_, v)| v).sum::<f64>() * 52.;
        total.is_finite().then_some(total)
    }
    pub fn total(&self) -> Option<f64> {
        Some(self.payroll(0)? + self.payroll(1)?)
    }
    pub fn plan(&self, inputs: [f64; 2]) -> Result<([Value; 3], Vec<Edit>), &'static str> {
        let [balance, salary] = inputs;
        let [cash, annual, recruit] = &self.amounts;
        let delta_cash = balance - amount(cash)?;
        let delta_salary = salary - amount(annual)?;
        let previous = amount(recruit)?;
        let change = delta_cash - 2. * delta_salary;
        let funds = previous + change;
        // An allocation can be much smaller than the representable spacing
        // of a large recruitment balance. Do not silently write just one leg.
        if change != 0.0 && funds == previous {
            return Err("ct_precision");
        }
        if funds < 0. {
            return Err("cb_funds");
        }
        let proposed = [
            typed(cash, balance)?,
            typed(annual, salary)?,
            typed(recruit, funds)?,
        ];
        if salary < self.total().ok_or("rv_missing")? {
            return Err("cb_floor");
        }
        let mut edits = Vec::new();
        for (i, (before, after)) in self.amounts.iter().zip(&proposed).enumerate() {
            if before == after {
                continue;
            }
            for v in [before, after] {
                contract_wire::encode(v).map_err(|_| "ct_precision")?;
            }
            edits.push(Edit {
                kind: RecordKind::Team,
                id: self.id,
                key: KEYS[i].into(),
                before: before.clone(),
                after: after.clone(),
            });
        }
        // Fund increases before new allocations. Release the reserve before
        // spending it. Reverse order is also a valid withdrawal sequence.
        edits.sort_by_key(|e| (e.key == KEYS[0]) != (e.after.as_f64() > e.before.as_f64()));
        Ok((proposed, edits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn p44_a_reserve_change_cannot_silently_round_to_zero() {
        let a = Accounts {
            id: 7,
            name: "Club".into(),
            amounts: [json!(900000200000.0), json!(100000.0), json!(900000000000.0)],
            wages: [Some(vec![(1, 100.)]), Some(vec![])],
        };
        assert_eq!(a.plan([900000200000.0, 100000.000001]).unwrap_err(), "ct_precision");
        let (after, edits) = a.plan([900000200000.0, 100000.125]).unwrap();
        assert_eq!(after[2], json!(899999999999.75));
        assert_eq!(edits.len(), 2);
    }
}
