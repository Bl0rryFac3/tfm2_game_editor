//! Data shared by the coaching staff view and the career server.
use crate::{
    contract_wire, economy,
    protocol::{Edit, RecordKind},
    records,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub type Club = (usize, String);
pub const SKILLS: [&str; 10] = [
    "banpick",
    "strategy",
    "feedback",
    "negotiation",
    "judge_ability",
    "judge_potential",
    "power_analysis",
    "control_coaching",
    "judgment_coaching",
    "mental_coaching",
];
pub const TERMS: [&str; 3] = [
    records::WAGE_KEY,
    "contract.start_date",
    "contract.end_date",
];
pub fn key(i: usize) -> String {
    if i < SKILLS.len() {
        format!("staff.{}", SKILLS[i])
    } else {
        TERMS[i - SKILLS.len()].to_owned()
    }
}
pub fn role_key(role: &str) -> &'static str {
    match role {
        "HeadCoach" => "sf_head",
        "TrainingCoach" => "sf_coach",
        "Scouter" => "sf_scout",
        "Analyst" => "sf_analyst",
        _ => "field.staff.role",
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selection {
    Person(usize),
    Team(usize),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Colleague {
    pub id: usize,
    pub name: String,
    pub role: String,
    pub weekly: Option<f64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: usize,
    pub name: String,
    pub age: Option<u64>,
    pub role: String,
    pub club: Option<Club>,
    pub contract: Value,
    pub skills: [Value; 10],
    pub members: Vec<Colleague>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub profile: Profile,
    pub crest: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Task {
    Edit(Vec<Edit>),
    Move(Club),
    Release,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub base: Profile,
    pub task: Task,
}
impl Profile {
    pub fn clear_offers(&self) -> bool {
        self.club.is_some()
            && ["transfer_requests", "recruit_requests"].iter().all(|&k| {
                self.contract["InContract"][k]
                    .as_array()
                    .is_some_and(Vec::is_empty)
            })
    }
    pub fn annual(&self) -> Option<f64> {
        economy::annual_wage(&self.contract["InContract"]["weekly_salary"])
    }
    pub fn payroll(&self) -> Option<f64> {
        self.club.as_ref()?;
        let total = self
            .members
            .iter()
            .try_fold(0., |n, m| Some(n + m.weekly?))?
            * 52.;
        total.is_finite().then_some(total)
    }
    pub fn value(&self, i: usize) -> &Value {
        if i < 10 {
            &self.skills[i]
        } else {
            &self.contract["InContract"][&TERMS[i - 10][9..]]
        }
    }
    pub fn available(&self, i: usize) -> bool {
        let v = self.value(i);
        match i {
            0..=9 => v.as_i64().is_some_and(|n| (1..=100).contains(&n)),
            10 => {
                self.clear_offers()
                    && v.as_f64()
                        .is_some_and(|n| (0.0..=economy::MAX_MONEY as f64).contains(&n))
            }
            _ => {
                self.clear_offers()
                    && ["start_date", "end_date"].iter().all(|&k| {
                        self.contract["InContract"][k]
                            .as_str()
                            .is_some_and(economy::is_contract_date)
                    })
            }
        }
    }
    // Accept only a single group in display order. Rebuild the post-write guard
    // from the reviewed changes, leaving unknown and assignment fields intact.
    pub fn project(&self, edits: &[Edit]) -> Result<Self, &'static str> {
        let terms = edits
            .first()
            .ok_or("invalid_edit_value")?
            .key
            .starts_with("contract.");
        let mut after = self.clone();
        let mut last = None;
        for e in edits {
            let i = (if terms { 10..13 } else { 0..10 })
                .find(|&i| key(i) == e.key)
                .ok_or("field_unavailable")?;
            if e.kind != RecordKind::Staff
                || e.id != self.id
                || e.before != *self.value(i)
                || e.before == e.after
                || last.is_some_and(|n| n >= i)
            {
                return Err("stale_preview");
            }
            last = Some(i);
            if !self.available(i) {
                return Err("field_unavailable");
            }
            if i < 10 {
                after.skills[i] = e.after.clone();
            } else {
                after.contract["InContract"][&TERMS[i - 10][9..]] = e.after.clone();
                if i == 10 {
                    if e.before.is_f64() != e.after.is_f64() {
                        return Err("invalid_edit_value");
                    }
                    let row = after
                        .members
                        .iter_mut()
                        .find(|m| m.id == self.id)
                        .ok_or("stale_preview")?;
                    row.weekly = e.after.as_f64();
                } else {
                    let date = e.after.as_str().ok_or("unsupported_contract_date")?;
                    if economy::rewrite_contract_date(e.before.as_str().unwrap(), date).as_deref()
                        != Some(date)
                    {
                        return Err("unsupported_contract_date");
                    }
                }
            }
            if !after.available(i) {
                return Err("invalid_edit_value");
            }
        }
        if terms {
            let c = &after.contract["InContract"];
            if edits.iter().any(|e| e.key != records::WAGE_KEY)
                && c["start_date"]
                    .as_str()
                    .zip(c["end_date"].as_str())
                    .and_then(|(s, e)| economy::contract_dates_in_order(s, e))
                    != Some(true)
            {
                return Err("contract_end_before_start");
            }
            for v in [&self.contract, &after.contract] {
                contract_wire::encode(v).map_err(|_| "ct_precision")?;
            }
        }
        Ok(after)
    }
}
