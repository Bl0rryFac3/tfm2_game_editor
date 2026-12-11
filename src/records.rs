use std::collections::BTreeMap;

use mod_api_stable::{RecordKindV1, StableServerCtx};
use serde_json::{Number, Value};

use crate::protocol::{Edit, Field, RecordDetail, RecordId, RecordKind, RecordSummary, Section};
use crate::{communication, economy};
use crate::economy::MAX_MONEY;

#[path = "club_finance.rs"]
mod club_finance;

pub const WAGE_KEY: &str = "contract.weekly_salary";
pub const TRAIT_ACTIVATION_VALUE: i64 = 50;

const MAX_FANS: i64 = i32::MAX as i64;

#[derive(Clone, Copy)]
struct TraitSlot {
    key: &'static str,
    map_key: &'static str,
    sign: i64,
    min: i64,
}

// Verified against the 0.7.4 Athlete JSON serializer and player-info reader.
// Aggressive and Defensive are opposite directions of a single tendency.
const TRAITS: [TraitSlot; 5] = [
    TraitSlot {
        key: "trait.aggressive_play",
        map_key: "0",
        sign: 1,
        min: -100,
    },
    TraitSlot {
        key: "trait.defensive_play",
        map_key: "0",
        sign: -1,
        min: -100,
    },
    TraitSlot {
        key: "trait.fight_join",
        map_key: "1",
        sign: 1,
        min: 0,
    },
    TraitSlot {
        key: "trait.lane_intervention",
        map_key: "2",
        sign: 1,
        min: 0,
    },
    TraitSlot {
        key: "trait.jungle_invade",
        map_key: "3",
        sign: 1,
        min: 0,
    },
];

const PLAYER_STATS: &[&str] = &[
    "last_hit",
    "skill_avoid",
    "skill_hit",
    "control_speed",
    "positioning",
    "judgement",
    "mental",
    "concentration",
    "order",
    "roaming",
    "aggressive",
    "ego",
];
const POSITIONS: &[&str] = &["top", "jungle", "mid", "bottom", "support"];
const HIDDEN_STATS: &[&str] = &[
    "potential",
    "stamina_recovery_min",
    "stamina_recovery_max",
    "stamina_cost_per_set_min",
    "stamina_cost_per_set_max",
    "stress_sensitivity",
    "condition_baseline",
    "condition_amplitude",
    "condition_period",
    "condition_phase",
    "match_impact_sensitivity",
];
const MANAGEMENT_STATS: &[&str] = &[
    "stamina",
    "condition",
    "stress",
    "loyalty",
    "morale",
    "fan_count",
    "fan_expectation",
    "fan_satisfaction",
];
const STAFF_STATS: &[&str] = &[
    "banpick",
    "strategy",
    "negotiation",
    "judge_ability",
    "judge_potential",
    "feedback",
    "power_analysis",
    "control_coaching",
    "judgment_coaching",
    "mental_coaching",
];

#[derive(Clone, Copy)]
enum ValueRule {
    Integer(i64, i64),
    Money(i64),
    OptionalBonus,
    Choice(&'static [&'static str]),
    Communication,
    Name,
    Date,
    ReadOnly,
}

struct RecordField {
    field: Field,
    path: String,
    rule: ValueRule,
}

fn trait_slot(key: &str) -> Option<TraitSlot> {
    TRAITS.into_iter().find(|slot| slot.key == key)
}

pub fn canonical_key(key: &str) -> &str {
    if trait_slot(key).is_some_and(|slot| slot.map_key == "0") {
        "trait.playstyle"
    } else {
        key
    }
}

fn game_kind(kind: RecordKind) -> RecordKindV1 {
    match kind {
        RecordKind::Athlete => RecordKindV1::Athlete,
        RecordKind::Team => RecordKindV1::Team,
        RecordKind::Staff => RecordKindV1::Staff,
    }
}

fn decode(raw: Option<String>) -> Option<Value> {
    serde_json::from_str(&raw?).ok()
}

fn at<'a>(document: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(document, |current, segment| {
        if current.is_array() {
            current.get(segment.parse::<usize>().ok()?)
        } else {
            current.get(segment)
        }
    })
}

fn signed_contract(value: &Value) -> Option<&Value> {
    let signed = value.get("InContract")?;
    signed.get("team_id")?.as_u64()?;
    Some(signed)
}

fn contract(document: &Value) -> Option<(&Value, &str)> {
    Some((
        signed_contract(document.get("contract")?)?,
        "contract.InContract",
    ))
}

fn team_id(contract: &Value) -> Option<RecordId> {
    usize::try_from(contract.get("team_id")?.as_u64()?).ok()
}

fn display_name(raw: Option<String>, id: RecordId) -> String {
    raw.filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("#{id}"))
}

fn team_display_name(ctx: &StableServerCtx<'_>, id: RecordId) -> String {
    display_name(ctx.record_get_string(RecordKindV1::Team, id, "name"), id)
}

pub fn player_contract(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Value, String> {
    decode(ctx.record_get_json(RecordKindV1::Athlete, id, "contract"))
        .ok_or_else(|| "record_unavailable".to_owned())
}

pub fn signed_wage(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Option<Field>, String> {
    signed_wage_and_team(ctx, id).map(|entry| entry.map(|(_, field)| field))
}

pub(crate) fn signed_wage_and_team(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Option<(RecordId, Field)>, String> {
    let contract = player_contract(ctx, id)?;
    let Some(team) = signed_contract(&contract).and_then(team_id) else {
        if contract
            .get("FreeAgent")
            .and_then(|entry| entry.get("requests"))
            .is_some_and(Value::is_array)
        {
            return Ok(None);
        }
        return Err("unsupported_contract_shape".into());
    };
    let mut fields = Vec::new();
    push_field(
        &mut fields,
        &contract,
        Section::Contracts,
        WAGE_KEY,
        "InContract.weekly_salary",
        ValueRule::Money(0),
    );
    fields
        .pop()
        .map(|entry| Some((team, entry.field)))
        .ok_or_else(|| "field_unavailable".to_owned())
}

pub fn list(ctx: &StableServerCtx<'_>, kind: RecordKind) -> Result<Vec<RecordSummary>, String> {
    let mut teams = BTreeMap::new();
    let mut leagues = BTreeMap::new();
    let mut records = Vec::new();
    let stable_kind = game_kind(kind);
    for id in ctx.record_ids(stable_kind) {
        let Some(name) = ctx.record_get_string(stable_kind, id, "name") else {
            continue;
        };
        let contract = if kind == RecordKind::Team { None } else {
            decode(ctx.record_get_json(stable_kind, id, "contract"))
        };
        let signed = contract.as_ref().and_then(signed_contract);
        let team_id = signed.and_then(team_id);
        let subtitle = team_id.map(|id| {
            teams.entry(id).or_insert_with(|| team_display_name(ctx, id)).clone()
        }).unwrap_or_default();
        let region_id = team_id.or((kind == RecordKind::Team).then_some(id)).and_then(|team| {
            *leagues.entry(team).or_insert_with(|| team_region(ctx, team))
        });
        let stat = if kind == RecordKind::Athlete {
            decode(ctx.record_get_json(stable_kind, id, "stat"))
        } else { None };
        let mut summary = RecordSummary {
            kind,
            id,
            name: display_name(Some(name), id),
            subtitle,
            team_id,
            region_id,
            age: (kind != RecordKind::Team).then(|| get_i64(ctx, stable_kind, id, "age")).flatten(),
            rating: None,
            potential: (kind == RecordKind::Athlete)
                .then(|| get_i64(ctx, stable_kind, id, "hidden.potential")).flatten(),
            salary: signed.and_then(|value| value.get("weekly_salary")).and_then(Value::as_f64),
            contract_end: signed.and_then(|value| value.get("end_date")).and_then(Value::as_str).map(str::to_owned),
            positions: Vec::new(),
            free_agent: contract.as_ref().is_some_and(|value| value.get("FreeAgent").is_some()),
        };
        if let Some(stat) = stat.as_ref() {
            summarize_stats(&mut summary, stat);
        }
        records.push(summary);
    }
    records.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.id));
    Ok(records)
}

fn get_i64(ctx: &StableServerCtx<'_>, kind: RecordKindV1, id: RecordId, path: &str) -> Option<i64> {
    decode(ctx.record_get_json(kind, id, path))?.as_i64()
}

fn team_region(ctx: &StableServerCtx<'_>, team: RecordId) -> Option<RecordId> {
    let league = get_i64(ctx, RecordKindV1::Team, team, "league_id")?.try_into().ok()?;
    get_i64(ctx, RecordKindV1::League, league, "region_id")?.try_into().ok()
}

pub fn roster_ids(ctx: &StableServerCtx<'_>, kind: RecordKind, team: RecordId) -> Result<Vec<RecordId>, String> {
    if ctx.record_get_string(RecordKindV1::Team, team, "name").is_none() {
        return Err("record_unavailable".into());
    }
    if kind == RecordKind::Team {
        return Ok(vec![team]);
    }
    let kind = game_kind(kind);
    Ok(ctx.record_ids(kind).into_iter().filter(|id| {
        get_i64(ctx, kind, *id, "contract.InContract.team_id").and_then(|id| RecordId::try_from(id).ok()) == Some(team)
    }).collect())
}

fn summarize_stats(summary: &mut RecordSummary, stat: &Value) {
    let total = PLAYER_STATS.iter().try_fold(0.0, |sum, name| {
        Some(sum + stat.get(name)?.as_f64()?)
    });
    summary.rating = total.map(|total| total / PLAYER_STATS.len() as f64);
    let mut positions: Vec<_> = POSITIONS.iter().filter_map(|name| {
        let proficiency = stat.get(name)?.as_i64()?;
        (proficiency > 0).then_some((name, proficiency))
    }).collect();
    positions.sort_by_key(|(_, proficiency)| std::cmp::Reverse(*proficiency));
    summary.positions = positions.into_iter().map(|(name, _)| (*name).to_owned()).collect();
}

fn read_document(
    ctx: &StableServerCtx<'_>,
    kind: RecordKind,
    id: RecordId,
) -> Result<Value, String> {
    let document = decode(ctx.record_get_json(game_kind(kind), id, ""))
        .ok_or_else(|| "record_unavailable".to_owned())?;
    if !document.is_object() {
        return Err("unsupported_record_shape".into());
    }
    Ok(document)
}

pub fn detail(
    ctx: &StableServerCtx<'_>,
    kind: RecordKind,
    id: RecordId,
) -> Result<RecordDetail, String> {
    detail_for_edits(ctx, kind, id, true)
}

pub fn detail_for_edits(
    ctx: &StableServerCtx<'_>,
    kind: RecordKind,
    id: RecordId,
    with_communication: bool,
) -> Result<RecordDetail, String> {
    let document = read_document(ctx, kind, id)?;
    let name = display_name(
        document
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        id,
    );
    let signed = contract(&document).map(|(contract, _)| contract);
    let team_id = signed.and_then(team_id);
    let subtitle = team_id.map(|team| team_display_name(ctx, team)).unwrap_or_default();
    let mut summary = RecordSummary {
        kind, id, name, subtitle, team_id,
        region_id: team_id.or((kind == RecordKind::Team).then_some(id)).and_then(|team| team_region(ctx, team)),
        age: document.get("age").and_then(Value::as_i64),
        rating: None,
        potential: at(&document, "hidden.potential").and_then(Value::as_i64),
        salary: signed.and_then(|value| value.get("weekly_salary")).and_then(Value::as_f64),
        contract_end: signed.and_then(|value| value.get("end_date")).and_then(Value::as_str).map(str::to_owned),
        positions: Vec::new(),
        free_agent: at(&document, "contract.FreeAgent").is_some(),
    };
    if kind == RecordKind::Athlete {
        if let Some(stat) = document.get("stat") {
            summarize_stats(&mut summary, stat);
        }
    }
    let regions = (with_communication && kind == RecordKind::Athlete).then(|| communication::valid_regions(ctx));
    let communication = regions.as_ref().and_then(|regions| communication::metadata(&document, regions));
    let mut fields: Vec<_> = collect_fields(kind, &document)
        .into_iter()
        .map(|entry| entry.field)
        .collect();
    if let (Some(metadata), Some(regions)) = (&communication, &regions) {
        fields.extend(communication::fields(&document, metadata, regions));
    }
    Ok(RecordDetail {
        summary,
        fields,
        communication,
    })
}

pub fn batch_fields(ctx: &StableServerCtx<'_>, kind: RecordKind, id: RecordId, section: Section) -> Result<Vec<Field>, String> {
    let fields = if kind == RecordKind::Athlete && section == Section::Stats {
        let stat = decode(ctx.record_get_json(RecordKindV1::Athlete, id, "stat"))
            .ok_or("record_unavailable")?;
        let mut fields = Vec::new();
        for name in PLAYER_STATS {
            push_field(&mut fields, &stat, Section::Stats, &format!("stat.{name}"), name, ValueRule::Integer(0, 100));
        }
        if fields.len() != PLAYER_STATS.len() {
            return Err("bulk_field_unavailable".into());
        }
        fields.into_iter().map(|entry| entry.field).collect()
    } else {
        detail_for_edits(ctx, kind, id, false)?.fields
    };
    Ok(fields.into_iter().filter(|field| field.editable && field.section == section && match section {
        Section::Stats => field.key.starts_with("stat."),
        Section::Mastery => field.key.starts_with("mastery."),
        Section::Staff => field.key.starts_with("staff."),
        Section::Team => matches!(field.key.as_str(), "team.total_balance" | "team.transfer_budget" | "team.salary_budget"),
        _ => false,
    }).collect())
}

fn push_field(
    fields: &mut Vec<RecordField>,
    document: &Value,
    section: Section,
    key: &str,
    path: &str,
    rule: ValueRule,
) {
    let Some(value) = at(document, path) else {
        return;
    };
    let (min, max, editable) = match rule {
        ValueRule::Integer(min, max) if value.is_i64() || value.is_u64() => {
            (Some(min), Some(max), true)
        }
        ValueRule::Money(min) if value.as_f64().is_some() => (Some(min), Some(MAX_MONEY), true),
        ValueRule::Choice(options) if value.is_string() => {
            (None, None, value.as_str().is_some_and(|item| options.contains(&item)))
        }
        ValueRule::Date if value.as_str().is_some_and(valid_date) => (None, None, true),
        ValueRule::Name if value.is_string() => (None, None, true),
        ValueRule::ReadOnly if value.is_string() || value.is_number() => (None, None, false),
        _ => return,
    };
    let label = if let Some(champion) = key.strip_prefix("mastery.") {
        champion.to_owned()
    } else {
        format!("field.{key}")
    };
    fields.push(RecordField {
        field: Field {
            key: key.to_owned(),
            label,
            section,
            value: value.clone(),
            min,
            max,
            editable,
        },
        path: path.to_owned(),
        rule,
    });
}

fn collect_fields(kind: RecordKind, document: &Value) -> Vec<RecordField> {
    let mut fields = Vec::new();
    match kind {
        RecordKind::Athlete => {
            player_traits(&mut fields, document);
            for name in PLAYER_STATS {
                let path = format!("stat.{name}");
                push_field(
                    &mut fields,
                    document,
                    Section::Stats,
                    &path,
                    &path,
                    ValueRule::Integer(0, 100),
                );
            }
            push_field(
                &mut fields,
                document,
                Section::Stats,
                "name",
                "name",
                ValueRule::Name,
            );
            push_field(
                &mut fields,
                document,
                Section::Stats,
                "age",
                "age",
                ValueRule::Integer(16, 80),
            );
            for name in HIDDEN_STATS {
                let path = format!("hidden.{name}");
                let min = i64::from(matches!(*name, "potential" | "condition_period"));
                push_field(
                    &mut fields,
                    document,
                    Section::Hidden,
                    &path,
                    &path,
                    ValueRule::Integer(min, 100),
                );
            }
            for name in MANAGEMENT_STATS {
                let path = format!("management.{name}");
                let max = if *name == "fan_count" { MAX_FANS } else { 100 };
                push_field(
                    &mut fields,
                    document,
                    Section::Hidden,
                    &path,
                    &path,
                    ValueRule::Integer(0, max),
                );
            }
            for name in POSITIONS {
                push_field(
                    &mut fields,
                    document,
                    Section::Positions,
                    &format!("position.{name}"),
                    &format!("stat.{name}"),
                    ValueRule::Integer(0, 100),
                );
            }
            if let Some(champions) = at(document, "champion_proficiency").and_then(Value::as_object)
            {
                for key in champions.keys().filter(|key| valid_key(key)) {
                    push_field(
                        &mut fields,
                        document,
                        Section::Mastery,
                        &format!("mastery.{key}"),
                        &format!("champion_proficiency.{key}.value"),
                        ValueRule::Integer(0, 1000),
                    );
                }
            }
            contract_fields(&mut fields, kind, document);
        }
        RecordKind::Team => {
            push_field(
                &mut fields,
                document,
                Section::Team,
                "name",
                "name",
                ValueRule::Name,
            );
            for key in [
                "total_balance",
                "transfer_budget",
                "salary_budget",
                "scout_budget",
            ] {
                let min = if key == "total_balance" {
                    -MAX_MONEY
                } else {
                    0
                };
                push_field(
                    &mut fields,
                    document,
                    Section::Team,
                    &format!("team.{key}"),
                    key,
                    ValueRule::Money(min),
                );
            }
            push_field(
                &mut fields,
                document,
                Section::Team,
                "team.popularity",
                "popularity",
                ValueRule::Integer(0, 100),
            );
            push_field(
                &mut fields,
                document,
                Section::Team,
                "team.fan_count",
                "fan_count",
                ValueRule::Integer(0, MAX_FANS),
            );
            push_field(
                &mut fields,
                document,
                Section::Team,
                "team.sponsor_score",
                "sponsor_score",
                ValueRule::Integer(0, MAX_FANS),
            );
            for (key, path) in [("stadium_capacity", "stadium.capacity"), ("stadium_name", "stadium.name")]
            {
                push_field(&mut fields, document, Section::Team, &format!("team.{key}"), path, ValueRule::ReadOnly);
            }
            club_finance::collect_fields(&mut fields, document);
        }
        RecordKind::Staff => {
            push_field(
                &mut fields,
                document,
                Section::Staff,
                "name",
                "name",
                ValueRule::Name,
            );
            push_field(
                &mut fields,
                document,
                Section::Staff,
                "age",
                "age",
                ValueRule::Integer(16, 100),
            );
            push_field(
                &mut fields,
                document,
                Section::Staff,
                "staff.role",
                "role",
                ValueRule::ReadOnly,
            );
            for name in STAFF_STATS {
                push_field(
                    &mut fields,
                    document,
                    Section::Staff,
                    &format!("staff.{name}"),
                    &format!("stat.{name}"),
                    ValueRule::Integer(1, 100),
                );
            }
            contract_fields(&mut fields, kind, document);
        }
    }
    fields
}

fn trait_map(document: &Value) -> Option<&serde_json::Map<String, Value>> {
    let values = document.get("trait_values")?.as_object()?;
    values
        .iter()
        .all(|(key, value)| {
            key.parse::<usize>()
                .ok()
                .is_some_and(|id| id.to_string() == *key)
                && value
                    .as_i64()
                    .is_some_and(|value| i32::try_from(value).is_ok())
        })
        .then_some(values)
}

fn player_traits(fields: &mut Vec<RecordField>, document: &Value) {
    let Some(values) = trait_map(document) else {
        return;
    };
    for slot in TRAITS {
        let raw = values
            .get(slot.map_key)
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let display = raw * slot.sign;
        fields.push(RecordField {
            field: Field {
                key: slot.key.to_owned(),
                label: format!("field.{}", slot.key),
                section: Section::Traits,
                value: Value::from(display),
                min: Some(slot.min),
                max: Some(100),
                editable: (slot.min..=100).contains(&display),
            },
            path: "trait_values".to_owned(),
            rule: ValueRule::Integer(slot.min, 100),
        });
    }
}

fn contract_fields(fields: &mut Vec<RecordField>, kind: RecordKind, document: &Value) {
    let Some((signed, path)) = contract(document) else {
        return;
    };
    for (key, rule) in [
        ("start_date", ValueRule::Date),
        ("end_date", ValueRule::Date),
        ("weekly_salary", ValueRule::Money(0)),
        ("transfer_fee", ValueRule::Money(0)),
    ] {
        push_field(
            fields,
            document,
            Section::Contracts,
            &format!("contract.{key}"),
            &format!("{path}.{key}"),
            rule,
        );
    }
    if let Some(annual) = signed.get("weekly_salary").and_then(economy::annual_wage) {
        fields.push(RecordField {
            field: read_only_field(Section::Contracts, "contract.annual_salary", Value::from(annual)),
            path: String::new(), rule: ValueRule::ReadOnly,
        });
    }
    if kind == RecordKind::Athlete {
        push_field(fields, document, Section::Contracts, "contract.squad_status", "squad_status",
            ValueRule::Choice(economy::SQUAD_STATUSES));
        if let Some(incentives) = signed.get("incentives").and_then(Value::as_array) {
            for &clause in economy::BONUS_CLAUSES {
                let Ok(value) = clause.field_value(incentives) else { continue; };
                let (min, max, editable) = if clause.is_rank() {
                    (1, 10, value.as_u64().is_some_and(|rank| (1..=10).contains(&rank)))
                } else {
                    (0, MAX_MONEY, value.is_null() || value.as_f64().is_some_and(|bonus| (0.0..=MAX_MONEY as f64).contains(&bonus)))
                };
                fields.push(RecordField {
                    field: Field {
                        key: clause.key.to_owned(), label: format!("field.{}", clause.key),
                        section: Section::Contracts, value, min: Some(min), max: Some(max), editable,
                    },
                    path: format!("{path}.incentives"),
                    rule: if clause.is_rank() { ValueRule::Integer(min, max) } else { ValueRule::OptionalBonus },
                });
            }
        }
    }
}

pub fn read_only_field(section: Section, key: &str, value: Value) -> Field {
    Field { key: key.to_owned(), label: format!("field.{key}"), section, value,
        min: None, max: None, editable: false }
}

fn valid_key(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

fn valid_date(value: &str) -> bool {
    economy::is_contract_date(value)
}

fn replacement(field: &Field, rule: ValueRule, value: &Value) -> Result<Value, String> {
    let invalid = || "invalid_edit_value".to_owned();
    match rule {
        ValueRule::Integer(min, max) => value
            .as_i64()
            .filter(|value| (min..=max).contains(value))
            .map(Value::from)
            .ok_or_else(invalid),
        ValueRule::Money(min) => {
            if field.value.is_f64() {
                value
                    .as_f64()
                    .filter(|value| (min as f64..=MAX_MONEY as f64).contains(value))
                    .and_then(Number::from_f64)
                    .map(Value::Number)
                    .ok_or_else(invalid)
            } else {
                value
                    .as_i64()
                    .filter(|value| (min..=MAX_MONEY).contains(value))
                    .map(Value::from)
                    .ok_or_else(invalid)
            }
        }
        ValueRule::OptionalBonus if value.is_null() => Ok(Value::Null),
        ValueRule::OptionalBonus => value.as_f64()
            .filter(|value| (0.0..=MAX_MONEY as f64).contains(value))
            .and_then(Number::from_f64).map(Value::Number).ok_or_else(invalid),
        ValueRule::Choice(options) => value.as_str().filter(|value| options.contains(value))
            .map(Value::from).ok_or_else(invalid),
        ValueRule::Name => value
            .as_str()
            .filter(|value| {
                !value.trim().is_empty()
                    && value.chars().count() <= 80
                    && !value.starts_with('#')
                    && !value.chars().any(char::is_control)
            })
            .map(Value::from)
            .ok_or_else(invalid),
        ValueRule::Communication if value.is_null() => Ok(Value::Null),
        ValueRule::Communication => value.as_i64().filter(|score| (0..=100).contains(score))
            .map(Value::from).ok_or_else(invalid),
        ValueRule::Date => value
            .as_str()
            .and_then(|value| economy::rewrite_contract_date(field.value.as_str()?, value))
            .map(Value::from)
            .ok_or_else(invalid),
        ValueRule::ReadOnly => Err("field_read_only".into()),
    }
}

fn values_equal(first: &Value, second: &Value) -> bool {
    if first == second {
        return true;
    }
    if first.is_f64() || second.is_f64() {
        return first
            .as_f64()
            .zip(second.as_f64())
            .is_some_and(|(a, b)| a == b);
    }
    false
}

fn check_field(field: &Field, rule: ValueRule, edit: &Edit) -> Result<Value, String> {
    if field.key != edit.key {
        return Err("field_unavailable".into());
    }
    if !field.editable {
        return Err("field_read_only".into());
    }
    if !values_equal(&field.value, &edit.before) {
        return Err("edit_no_longer_current".into());
    }
    replacement(field, rule, &edit.after)
}

pub fn preview_value(field: &Field, edit: &Edit) -> Result<Value, String> {
    if field.section == Section::Languages {
        return check_field(field, ValueRule::Communication, edit);
    }
    if let Some(rule) = club_finance::edit_rule(&field.key) {
        return check_field(field, rule, edit);
    }
    let rule = match field.key.as_str() {
        "name" => ValueRule::Name,
        "contract.start_date" | "contract.end_date" => ValueRule::Date,
        "contract.squad_status" => ValueRule::Choice(economy::SQUAD_STATUSES),
        WAGE_KEY
        | "contract.transfer_fee"
        | "team.total_balance"
        | "team.transfer_budget"
        | "team.salary_budget"
        | "team.scout_budget" => ValueRule::Money(field.min.unwrap_or(0)),
        key if economy::BonusClause::for_key(key).is_some_and(|clause| !clause.is_rank()) => {
            ValueRule::OptionalBonus
        }
        _ => field
            .min
            .zip(field.max)
            .map_or(ValueRule::ReadOnly, |(min, max)| {
                ValueRule::Integer(min, max)
            }),
    };
    check_field(field, rule, edit)
}

pub fn field_options(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "contract.squad_status" => Some(economy::SQUAD_STATUSES),
        _ => match club_finance::edit_rule(key)? {
            ValueRule::Choice(options) => Some(options),
            _ => None,
        },
    }
}

fn is_contract_term(key: &str) -> bool {
    matches!(key, "contract.start_date" | "contract.end_date" | WAGE_KEY | "contract.transfer_fee")
        || economy::BonusClause::for_key(key).is_some()
}

pub fn is_contract_edit(edit: &Edit) -> bool {
    matches!(edit.kind, RecordKind::Athlete | RecordKind::Staff) && is_contract_term(&edit.key)
}

pub fn is_contract_batch(edits: &[Edit]) -> bool {
    edits.len() > 1 && edits.iter().all(is_contract_edit)
}

pub fn prepare_contract_batch(ctx: &StableServerCtx<'_>, edits: &[Edit]) -> Result<(Value, Value), String> {
    let first = edits.first().ok_or("field_unavailable")?;
    let document = read_document(ctx, first.kind, first.id)?;
    prepare_contract_batch_from(&document, edits)
}

fn prepare_contract_batch_from(document: &Value, edits: &[Edit]) -> Result<(Value, Value), String> {
    let first = edits.first().ok_or("field_unavailable")?;
    let before = document.get("contract").ok_or("unsupported_contract_shape")?;
    let mut after = before.clone();
    let signed = after.get_mut("InContract").ok_or("unsupported_contract_shape")?;
    let mut fields = Vec::new();
    contract_fields(&mut fields, first.kind, document);
    let mut changes_dates = false;
    for edit in edits {
        if !is_contract_edit(edit) || (edit.kind, edit.id) != (first.kind, first.id) {
            return Err("field_unavailable".into());
        }
        let record = fields.iter().find(|record| record.field.key == edit.key)
            .ok_or("field_unavailable")?;
        let value = check_field(&record.field, record.rule, edit)?;
        if let Some(clause) = economy::BonusClause::for_key(&edit.key) {
            let incentives = signed.get_mut("incentives").and_then(Value::as_array_mut)
                .ok_or("unsupported_contract_bonus")?;
            clause.rewrite(incentives, &value)?;
        } else {
            let property = edit.key.strip_prefix("contract.").ok_or("field_unavailable")?;
            *signed.get_mut(property).ok_or("field_unavailable")? = value;
            changes_dates |= matches!(property, "start_date" | "end_date");
        }
    }
    if changes_dates {
        validate_contract_order(signed.get("start_date").ok_or("unsupported_contract_date")?,
            signed.get("end_date").ok_or("unsupported_contract_date")?)?;
    }
    Ok((before.clone(), after))
}

pub fn write_contract_batch(ctx: &mut StableServerCtx<'_>, edits: &[Edit]) -> Result<(), String> {
    let (before, after) = prepare_contract_batch(ctx, edits)?;
    write_checked(ctx, &edits[0], "contract", &before, &after)
}

fn prepare_edit(document: &Value, edit: &Edit) -> Result<(RecordField, Value), String> {
    let field = collect_fields(edit.kind, document)
        .into_iter()
        .find(|candidate| candidate.field.key == edit.key)
        .ok_or_else(|| "field_unavailable".to_owned())?;
    let value = check_field(&field.field, field.rule, edit)?;
    if matches!(edit.key.as_str(), "contract.start_date" | "contract.end_date") {
        let (signed, _) = contract(document).ok_or("unsupported_contract_shape")?;
        let (start, end) = if edit.key == "contract.start_date" {
            (&value, signed.get("end_date").ok_or("unsupported_contract_date")?)
        } else {
            (signed.get("start_date").ok_or("unsupported_contract_date")?, &value)
        };
        validate_contract_order(start, end)?;
    }
    if let Some(position) = edit.key.strip_prefix("position.") {
        let occupied = POSITIONS
            .iter()
            .filter(|other| {
                let current = if **other == position {
                    value.as_i64()
                } else {
                    document
                        .get("stat")
                        .and_then(|stat| stat.get(**other))
                        .and_then(Value::as_i64)
                };
                current.is_some_and(|rank| rank > 0)
            })
            .count();
        if occupied > 3 {
            return Err("max_three_positions".into());
        }
    }
    for (lower, upper) in [
        ("hidden.stamina_recovery_min", "hidden.stamina_recovery_max"),
        (
            "hidden.stamina_cost_per_set_min",
            "hidden.stamina_cost_per_set_max",
        ),
    ] {
        if edit.key != lower && edit.key != upper {
            continue;
        }
        let min = if edit.key == lower {
            value.as_i64()
        } else {
            at(document, lower).and_then(Value::as_i64)
        };
        let max = if edit.key == upper {
            value.as_i64()
        } else {
            at(document, upper).and_then(Value::as_i64)
        };
        if !min.zip(max).is_some_and(|(min, max)| min <= max) {
            return Err("invalid_stamina_range".into());
        }
    }
    Ok((field, value))
}

fn validate_contract_order(start: &Value, end: &Value) -> Result<(), String> {
    match start.as_str().zip(end.as_str())
        .and_then(|(start, end)| economy::contract_dates_in_order(start, end))
    {
        Some(true) => Ok(()),
        Some(false) => Err("contract_end_before_start".into()),
        None => Err("unsupported_contract_date".into()),
    }
}

pub fn validate_edit(ctx: &StableServerCtx<'_>, edit: &Edit) -> Result<(), String> {
    let document = read_document(ctx, edit.kind, edit.id)?;
    if let Some(region) = communication::region_for_key(&edit.key) {
        return prepare_communication(ctx, &document, edit, region).map(|_| ());
    }
    if economy::BonusClause::for_key(&edit.key).is_some() {
        return prepare_contract_batch_from(&document, std::slice::from_ref(edit)).map(|_| ());
    }
    prepare_edit(&document, edit).map(|_| ())
}

pub fn is_attribute_batch(edits: &[Edit]) -> bool {
    edits.len() > 1 && edits.iter().all(|edit| {
        edit.kind == RecordKind::Athlete && edit.key.strip_prefix("stat.")
            .is_some_and(|name| PLAYER_STATS.contains(&name))
    })
}

pub fn prepare_attribute_batch(ctx: &StableServerCtx<'_>, edits: &[Edit]) -> Result<(Value, Value), String> {
    let first = &edits[0];
    let before = decode(ctx.record_get_json(RecordKindV1::Athlete, first.id, "stat"))
        .filter(Value::is_object).ok_or("unsupported_record_shape")?;
    let mut after = before.clone();
    for edit in edits {
        let name = edit.key.strip_prefix("stat.").ok_or("field_unavailable")?;
        let previous = before.get(name).ok_or("field_unavailable")?;
        if !values_equal(previous, &edit.before) {
            return Err("edit_no_longer_current".into());
        }
        let value = edit.after.as_i64().filter(|value| (0..=100).contains(value))
            .ok_or("invalid_edit_value")?;
        *after.get_mut(name).ok_or("field_unavailable")? = Value::from(value);
    }
    Ok((before, after))
}

pub fn write_attribute_batch(ctx: &mut StableServerCtx<'_>, edits: &[Edit]) -> Result<(), String> {
    let (before, after) = prepare_attribute_batch(ctx, edits)?;
    write_checked(ctx, &edits[0], "stat", &before, &after)
}

fn prepare_communication(ctx: &StableServerCtx<'_>, document: &Value, edit: &Edit, region: RecordId)
    -> Result<(Value, Value), String>
{
    if edit.kind != RecordKind::Athlete {
        return Err("field_unavailable".into());
    }
    let valid = communication::valid_regions(ctx);
    let metadata = communication::metadata(document, &valid).ok_or("field_unavailable")?;
    let field = communication::fields(document, &metadata, &valid).into_iter()
        .find(|field| field.key == edit.key).ok_or("field_unavailable")?;
    let value = check_field(&field, ValueRule::Communication, edit)?;
    communication::prepare_write(document, region, &value, &valid)
}

pub fn write_edit(ctx: &mut StableServerCtx<'_>, edit: &Edit) -> Result<(), String> {
    let document = read_document(ctx, edit.kind, edit.id)?;
    if let Some(region) = communication::region_for_key(&edit.key) {
        let (before, after) = prepare_communication(ctx, &document, edit, region)?;
        return write_checked(ctx, edit, communication::PATH, &before, &after);
    }
    if economy::BonusClause::for_key(&edit.key).is_some() {
        let (before, after) = prepare_contract_batch_from(&document, std::slice::from_ref(edit))?;
        return write_checked(ctx, edit, "contract", &before, &after);
    }
    let (record, replacement) = prepare_edit(&document, edit)?;
    if values_equal(&record.field.value, &replacement) {
        return Ok(());
    }
    let (before, replacement) = if let Some(slot) = trait_slot(&record.field.key) {
        prepare_trait_map_write(&document, slot, &replacement)?
    } else {
        (record.field.value, replacement)
    };
    write_checked(ctx, edit, &record.path, &before, &replacement)
}

pub(crate) fn write_checked(ctx: &mut StableServerCtx<'_>, edit: &Edit, path: &str, before: &Value, replacement: &Value)
    -> Result<(), String>
{
    let kind = game_kind(edit.kind);
    if !ctx.record_set_json(kind, edit.id, path, &replacement.to_string()) {
        return Err("game_rejected_edit".into());
    }
    let readback = decode(ctx.record_get_json(kind, edit.id, path));
    if readback.is_some_and(|value| values_equal(&value, replacement)) {
        return Ok(());
    }
    if ctx.record_set_json(kind, edit.id, path, &before.to_string())
        && decode(ctx.record_get_json(kind, edit.id, path))
            .is_some_and(|restored| values_equal(&restored, before))
    {
        Err("readback_mismatch_restored".into())
    } else {
        Err("readback_mismatch_restore_failed".into())
    }
}

fn prepare_trait_map_write(
    document: &Value,
    slot: TraitSlot,
    display: &Value,
) -> Result<(Value, Value), String> {
    let previous = trait_map(document).ok_or_else(|| "unsupported_record_shape".to_owned())?;
    let number = display
        .as_i64()
        .ok_or_else(|| "invalid_edit_value".to_owned())?
        * slot.sign;
    let mut next = previous.clone();
    if number == 0 {
        next.remove(slot.map_key);
    } else {
        next.insert(slot.map_key.to_owned(), Value::from(number));
    }
    Ok((Value::Object(previous.clone()), Value::Object(next)))
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::{mem, ptr, slice, str};

    use mod_api_stable::{ServerCtxV1, ServerVtableV1};
    use serde_json::json;

    use super::*;

    #[test]
    fn known_traits_are_distinct_from_attributes_and_unknown_shapes_are_ignored() {
        let raw = json!({
            "trait_values": { "0": 45, "1": 60, "99": 33 },
            "stat": { "aggressive": 81 },
        });
        let fields = collect_fields(RecordKind::Athlete, &raw);
        let field = |key| fields.iter().find(|field| field.field.key == key);
        assert_eq!(field("trait.aggressive_play").unwrap().field.value, 45);
        assert_eq!(field("trait.defensive_play").unwrap().field.value, -45);
        assert_eq!(field("trait.fight_join").unwrap().field.value, 60);
        assert_eq!(field("trait.jungle_invade").unwrap().field.value, 0);
        assert_eq!(field("stat.aggressive").unwrap().field.value, 81);
        assert!(field("trait.99").is_none());
        assert!(
            collect_fields(RecordKind::Athlete, &json!({ "trait_values": [45, 60] })).is_empty()
        );
        assert!(
            collect_fields(RecordKind::Athlete, &json!({ "trait_values": {"0": "45"} })).is_empty()
        );
    }

    #[test]
    fn trait_writes_preserve_unrelated_values_and_share_the_playstyle_axis() {
        let raw = json!({ "trait_values": { "0": 78, "1": 61, "77": 22 } });
        let defensive = trait_slot("trait.defensive_play").unwrap();
        let (previous, updated) = prepare_trait_map_write(&raw, defensive, &json!(50)).unwrap();
        assert_eq!(previous, raw["trait_values"]);
        assert_eq!(updated, json!({ "0": -50, "1": 61, "77": 22 }));
        assert_eq!(
            canonical_key("trait.aggressive_play"),
            canonical_key(defensive.key)
        );

        let jungle = trait_slot("trait.jungle_invade").unwrap();
        let (_, updated) = prepare_trait_map_write(&raw, jungle, &json!(50)).unwrap();
        assert_eq!(updated, json!({ "0": 78, "1": 61, "3": 50, "77": 22 }));
    }

    #[test]
    fn wage_requires_an_existing_signed_contract_and_preserves_number_type() {
        let raw = json!({ "contract": { "InContract": { "team_id": 0, "weekly_salary": 500.0 } } });
        let edit = Edit {
            kind: RecordKind::Athlete,
            id: 0,
            key: WAGE_KEY.to_owned(),
            before: json!(500.0),
            after: json!(600),
        };
        let (field, replacement) = prepare_edit(&raw, &edit).unwrap();
        assert_eq!(field.path, "contract.InContract.weekly_salary");
        assert!(replacement.is_f64());
        assert!(
            prepare_edit(&json!({"contract": {"FreeAgent": {"requests": []}}}), &edit).is_err()
        );
        assert!(prepare_edit(
            &raw,
            &Edit {
                before: json!(450),
                ..edit
            }
        )
        .is_err());
    }

    #[test]
    fn invalid_dates_and_fourth_positions_are_rejected() {
        assert!(valid_date("2028-02-29"));
        assert!(!valid_date("2026-02-29"));
        assert!(!valid_date("2026-10-01T00:00"));
        assert!(!valid_date("20é4-12-31"));
        let raw =
            json!({ "stat": { "top": 50, "jungle": 80, "mid": 0, "bottom": 0, "support": 80 } });
        let edit = Edit {
            kind: RecordKind::Athlete,
            id: 0,
            key: "position.mid".to_owned(),
            before: json!(0),
            after: json!(18),
        };
        assert!(matches!(prepare_edit(&raw, &edit), Err(error) if error == "max_three_positions"));
    }

    struct Fixture {
        athlete: Value,
        write_count: usize,
        distort_next_write: bool,
    }

    unsafe extern "C" fn get_fixture_record(
        state: *const c_void,
        kind: u32,
        id: usize,
        path: *const u8,
        path_len: usize,
        output: *mut u8,
        capacity: usize,
        output_len: *mut usize,
    ) -> bool {
        if kind != RecordKindV1::Athlete.code() || id != 42 {
            return false;
        }
        // The fixture and buffers stay alive for the complete SDK call.
        let fixture = unsafe { &*state.cast::<Fixture>() };
        let Ok(path) = str::from_utf8(unsafe { slice::from_raw_parts(path, path_len) }) else {
            return false;
        };
        let value = if path.is_empty() {
            Some(&fixture.athlete)
        } else {
            at(&fixture.athlete, path)
        };
        let Some(value) = value else { return false };
        let bytes = value.to_string();
        unsafe { *output_len = bytes.len() };
        if !output.is_null() {
            if capacity < bytes.len() {
                return false;
            }
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
        }
        true
    }

    unsafe extern "C" fn set_fixture_record(
        state: *mut c_void,
        kind: u32,
        id: usize,
        path: *const u8,
        path_len: usize,
        value: *const u8,
        value_len: usize,
    ) -> bool {
        if kind != RecordKindV1::Athlete.code() || id != 42 {
            return false;
        }
        let fixture = unsafe { &mut *state.cast::<Fixture>() };
        let Ok(path) = str::from_utf8(unsafe { slice::from_raw_parts(path, path_len) }) else {
            return false;
        };
        let Ok(mut replacement) =
            serde_json::from_slice::<Value>(unsafe { slice::from_raw_parts(value, value_len) })
        else {
            return false;
        };
        if path != "trait_values" || !replacement.is_object() {
            return false;
        }
        fixture.write_count += 1;
        if mem::take(&mut fixture.distort_next_write) {
            replacement["3"] = json!(49);
        }
        fixture.athlete["trait_values"] = replacement;
        true
    }

    #[test]
    fn stable_sdk_write_checks_current_value_and_restores_a_mismatched_result() {
        let mut fixture = Fixture {
            athlete: json!({ "name": "Example", "trait_values": { "0": 70, "1": 40, "77": 33 } }),
            write_count: 0,
            distort_next_write: true,
        };
        let vtable = ServerVtableV1 {
            size: mem::size_of::<ServerVtableV1>(),
            save_version: None,
            save_set_version: None,
            save_contains_key: None,
            save_get: None,
            save_set: None,
            save_remove: None,
            save_key_count: None,
            save_key_at: None,
            emit_event: None,
            player_team_id: None,
            setting_get_json: None,
            setting_set_json: None,
            team_get_json: None,
            team_set_json: None,
            athlete_get_json: None,
            athlete_set_json: None,
            record_ids: None,
            record_get_json: Some(get_fixture_record),
            record_set_json: Some(set_fixture_record),
            news_push: None,
            management_event_next: None,
            force_transfer: None,
        };
        let mut raw = ServerCtxV1 {
            size: mem::size_of::<ServerCtxV1>(),
            vtable: &vtable,
            state: ptr::from_mut(&mut fixture).cast(),
        };
        let mut ctx = unsafe { StableServerCtx::from_raw(&mut raw) }.unwrap();
        let edit = Edit {
            kind: RecordKind::Athlete,
            id: 42,
            key: "trait.jungle_invade".to_owned(),
            before: json!(0),
            after: json!(50),
        };
        assert_eq!(
            write_edit(&mut ctx, &edit),
            Err("readback_mismatch_restored".into())
        );
        assert_eq!(
            fixture.athlete["trait_values"],
            json!({ "0": 70, "1": 40, "77": 33 })
        );
        assert_eq!(fixture.write_count, 2);
        assert!(write_edit(&mut ctx, &edit).is_ok());
        assert_eq!(
            fixture.athlete["trait_values"],
            json!({ "0": 70, "1": 40, "3": 50, "77": 33 })
        );
        assert_eq!(
            write_edit(&mut ctx, &edit),
            Err("edit_no_longer_current".into())
        );
        assert_eq!(fixture.write_count, 3);
    }
}
