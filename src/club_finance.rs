//! Finance fields on the stable Team record. Read-only counters follow the
//! names in the 0.7.4 Team and MerchandiseProduct serializers.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{push_field, read_only_field, RecordField, Section, ValueRule, MAX_MONEY};

const FAN_EXPECTATIONS: &[&str] = &["Bottom", "Lower", "Mid", "Upper", "Top"];
const FAN_SATISFACTIONS: &[&str] = &[
    "VeryDissatisfied",
    "Dissatisfied",
    "Normal",
    "Satisfied",
    "VerySatisfied",
];
const MERCHANDISE: &str = "team.merchandise.";
const MAX_STOCK: i64 = i32::MAX as i64;

pub(super) fn edit_rule(key: &str) -> Option<ValueRule> {
    match key {
        "team.fan_expectation" => Some(ValueRule::Choice(FAN_EXPECTATIONS)),
        "team.fan_satisfaction" => Some(ValueRule::Choice(FAN_SATISFACTIONS)),
        "team.fan_momentum" => Some(ValueRule::Integer(-5, 5)),
        _ => match key.strip_prefix(MERCHANDISE)?.rsplit_once('.')?.1 {
            "stock" => Some(ValueRule::Integer(0, MAX_STOCK)),
            "sell_price" => Some(ValueRule::Money(0)),
            _ => None,
        },
    }
}

pub(super) fn collect_fields(fields: &mut Vec<RecordField>, team: &Value) {
    for name in ["fan_expectation", "fan_satisfaction", "fan_momentum"] {
        let key = format!("team.{name}");
        let rule = team.get(name).and_then(|value| checked_rule(&key, value));
        push_field(
            fields,
            team,
            Section::Team,
            &key,
            name,
            rule.unwrap_or(ValueRule::ReadOnly),
        );
    }

    for name in [
        "home_match_count",
        "total_home_attendance",
        "total_entrance_income",
    ] {
        let key = format!("team.{name}");
        push_field(fields, team, Section::Team, &key, name, ValueRule::ReadOnly);
    }
    let matches = team.get("home_match_count").and_then(Value::as_u64);
    if let Some(matches) = matches.filter(|count| *count > 0) {
        for (key, total) in [
            ("team.average_home_attendance", "total_home_attendance"),
            ("team.average_entrance_income", "total_entrance_income"),
        ] {
            if let Some(total) = team.get(total).and_then(nonnegative_amount) {
                add_derived(fields, key, Value::from(total / matches as f64));
            }
        }
    }

    let Some(products) = team.get("merchandise_products").and_then(Value::as_array) else {
        return;
    };
    add_derived(
        fields,
        "team.merchandise_count",
        Value::from(products.len()),
    );
    for (key, leaf) in [
        ("team.merchandise_stock_total", "stock"),
        ("team.merchandise_yearly_sales_total", "yearly_sales"),
        ("team.merchandise_yearly_revenue_total", "yearly_revenue"),
    ] {
        if let Some(total) = products.iter().try_fold(0.0, |sum, product| {
            let total = sum + nonnegative_amount(product.get(leaf)?)?;
            total.is_finite().then_some(total)
        }) {
            add_derived(fields, key, Value::from(total));
        }
    }

    // Resolve the array position from the game's product type and athlete ID on
    // every read. A stale edit cannot jump to a different product on reordering.
    let identities: Vec<_> = products.iter().map(product_identity).collect();
    let mut counts = BTreeMap::new();
    for (key, _) in identities.iter().flatten() {
        *counts.entry(key).or_insert(0usize) += 1;
    }
    for (index, (product, identity)) in products.iter().zip(identities.iter()).enumerate() {
        let Some((identity, name)) = identity else {
            continue;
        };
        if counts.get(identity) != Some(&1) {
            continue;
        }
        for leaf in [
            "stock",
            "sell_price",
            "yearly_sales",
            "yearly_revenue",
            "total_sales",
            "total_revenue",
            "daily_purchase_rate",
        ] {
            let Some(value) = product.get(leaf).filter(|value| value.is_number()) else {
                continue;
            };
            let path = format!("merchandise_products.{index}.{leaf}");
            let key = format!("{MERCHANDISE}{identity}.{leaf}");
            let rule = checked_rule(&key, value).unwrap_or(ValueRule::ReadOnly);
            let field_count = fields.len();
            push_field(fields, team, Section::Team, &key, &path, rule);
            if let Some(field) = fields.get_mut(field_count) {
                field.field.label = format!("field.team.merchandise_{leaf}|{name}");
            }
        }
    }
}

fn checked_rule(key: &str, current: &Value) -> Option<ValueRule> {
    let rule = edit_rule(key)?;
    let current_can_be_restored = match rule {
        ValueRule::Choice(options) => current
            .as_str()
            .is_some_and(|value| options.contains(&value)),
        ValueRule::Integer(min, max) => current
            .as_i64()
            .is_some_and(|value| (min..=max).contains(&value)),
        ValueRule::Money(min) => current
            .as_f64()
            .is_some_and(|value| (min as f64..=MAX_MONEY as f64).contains(&value)),
        _ => false,
    };
    current_can_be_restored.then_some(rule)
}

fn nonnegative_amount(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .filter(|amount| amount.is_finite() && *amount >= 0.0)
}

fn add_derived(fields: &mut Vec<RecordField>, key: &str, value: Value) {
    fields.push(RecordField {
        field: read_only_field(Section::Team, key, value),
        path: String::new(),
        rule: ValueRule::ReadOnly,
    });
}

fn product_identity(product: &Value) -> Option<(String, String)> {
    let athlete = product.get("athlete_id")?.as_u64()?;
    let product_type = product.get("product_type")?;
    let raw_type = match product_type {
        Value::String(raw)
            if !raw.is_empty() && raw.len() <= 80 && !raw.chars().any(char::is_control) =>
        {
            raw.clone()
        }
        Value::Number(raw) if raw.is_u64() => raw.to_string(),
        _ => return None,
    };
    // Quote serialized strings before encoding so type 1 and type "1" get
    // distinct keys, even if a future schema exposes both in one team.
    let encoded_type: String = product_type
        .to_string()
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some((
        format!("{encoded_type}.{athlete}"),
        format!("{raw_type} #{athlete}"),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn finance_ratios_and_aggregates_use_existing_values() {
        let team = json!({
            "home_match_count": 4,
            "total_home_attendance": 4400,
            "total_entrance_income": 220.25,
            "merchandise_products": [
                {"athlete_id":7,"product_type":"shirt","stock":8,"yearly_sales":3,"yearly_revenue":30},
                {"athlete_id":5,"product_type":"shirt","stock":4,"yearly_sales":1,"yearly_revenue":20}
            ]
        });
        let mut fields = Vec::new();
        collect_fields(&mut fields, &team);
        let derived = |key| {
            let record = fields
                .iter()
                .find(|record| record.field.key == key)
                .unwrap();
            assert!(!record.field.editable);
            record.field.value.as_f64().unwrap()
        };
        assert_eq!(derived("team.average_home_attendance"), 1100.0);
        assert_eq!(derived("team.average_entrance_income"), 55.0625);
        assert_eq!(derived("team.merchandise_stock_total"), 12.0);
        assert_eq!(derived("team.merchandise_yearly_revenue_total"), 50.0);
    }

    #[test]
    fn fan_choices_and_invalid_original_values_are_recognized() {
        let mut fields = Vec::new();
        collect_fields(
            &mut fields,
            &json!({
                "fan_expectation": "Mid",
                "fan_satisfaction": "Unknown",
                "fan_momentum": -6,
            }),
        );
        assert!(fields[0].field.editable);
        assert!(!fields[1].field.editable);
        assert!(!fields[2].field.editable);
        let Some(ValueRule::Choice(allowed)) = edit_rule("team.fan_satisfaction") else {
            panic!("enum edit rule unavailable")
        };
        assert!(allowed.contains(&"VerySatisfied"));
        assert!(!allowed.contains(&"Unknown"));
    }

    #[test]
    fn product_keys_survive_reorder_and_ambiguous_targets_are_excluded() {
        let shirt = json!({"athlete_id":7,"product_type":"shirt","stock":8,"sell_price":2.5});
        let mug = json!({"athlete_id":7,"product_type":"mug","stock":8,"sell_price":15.0});
        let stock_key = |team: Value| {
            let mut fields = Vec::new();
            collect_fields(&mut fields, &team);
            fields
                .into_iter()
                .find(|field| field.field.label == "field.team.merchandise_stock|shirt #7")
        };
        let old = stock_key(json!({"merchandise_products":[shirt,mug]})).unwrap();
        let new = stock_key(json!({"merchandise_products":[mug,shirt]})).unwrap();
        assert_eq!(old.field.key, new.field.key);
        assert_eq!(old.path, "merchandise_products.0.stock");
        assert_eq!(new.path, "merchandise_products.1.stock");
        assert!(new.field.editable);
        assert!(stock_key(json!({"merchandise_products":[shirt,shirt]})).is_none());
    }
}
