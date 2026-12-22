use std::collections::BTreeSet;

use mod_api_stable::{RecordKindV1, StableServerCtx};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::protocol::{Field, RecordId, Section};

pub const PATH: &str = "stat.language";
const MIN_PROFICIENCY: i64 = 0;
const MAX_PROFICIENCY: i64 = 100;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Communication {
    pub native_region: Option<RecordId>,
    pub regions: Vec<CommunicationRegion>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CommunicationRegion {
    pub id: RecordId,
    pub learned: bool,
    pub pending_xp: Option<i64>,
}

pub fn valid_regions(ctx: &StableServerCtx<'_>) -> BTreeSet<RecordId> {
    let active = ctx
        .record_ids(RecordKindV1::League)
        .into_iter()
        .filter_map(|id| {
            let raw = ctx.record_get_json(RecordKindV1::League, id, "region_id")?;
            serde_json::from_str::<RecordId>(&raw).ok()
        });
    // These six ids come from the 0.7.4 bundle's League and UI region tables.
    (0..=5).chain(active).collect()
}

pub fn region_for_key(key: &str) -> Option<RecordId> {
    parse_region(key.strip_prefix("language.")?)
}

fn parse_region(key: &str) -> Option<RecordId> {
    let id = key.parse::<RecordId>().ok()?;
    (id.to_string() == key).then_some(id)
}

fn language_map(document: &Value) -> Option<&Map<String, Value>> {
    let values = document.get("stat")?.get("language")?.as_object()?;
    values
        .iter()
        .all(|(region, value)| parse_region(region).is_some() && value.is_u64())
        .then_some(values)
}

fn pending_xp(document: &Value) -> Option<&Map<String, Value>> {
    document
        .get("training_exp")?
        .get("language_by_region")?
        .as_object()
}

pub(crate) fn native_region(document: &Value) -> Option<RecordId> {
    let origin = document.get("initial_stat")?.get("language")?.as_object()?;
    let mut native = origin
        .iter()
        .filter(|(_, value)| value.as_i64() == Some(MAX_PROFICIENCY));
    let (key, _) = native.next()?;
    if native.next().is_some() {
        return None;
    }
    parse_region(key)
}

pub fn metadata(document: &Value, valid: &BTreeSet<RecordId>) -> Option<Communication> {
    let actual = language_map(document)?;
    let training = pending_xp(document);
    let native_region = native_region(document);
    let mut ids = valid.clone();
    ids.extend(actual.keys().filter_map(|key| parse_region(key)));
    if let Some(training) = training {
        ids.extend(training.keys().filter_map(|key| parse_region(key)));
    }
    ids.extend(native_region);
    let regions = ids
        .into_iter()
        .map(|id| {
            let key = id.to_string();
            let learned = native_region != Some(id) && actual.contains_key(&key);
            let pending_xp = training
                .and_then(|training| training.get(&key))
                .and_then(Value::as_i64)
                .filter(|value| i32::try_from(*value).is_ok());
            CommunicationRegion {
                id,
                learned,
                pending_xp,
            }
        })
        .collect();
    Some(Communication {
        native_region,
        regions,
    })
}

pub fn fields(
    document: &Value,
    metadata: &Communication,
    valid: &BTreeSet<RecordId>,
) -> Vec<Field> {
    let Some(actual) = language_map(document) else {
        return Vec::new();
    };
    metadata
        .regions
        .iter()
        .map(|region| {
            let id = region.id;
            let key = format!("language.{id}");
            let value = actual.get(&id.to_string()).cloned().unwrap_or(Value::Null);
            Field {
                label: format!("field.{key}"),
                key,
                section: Section::Languages,
                editable: metadata.native_region.is_some_and(|native| native != id)
                    && valid.contains(&id)
                    && valid_proficiency(&value),
                value,
                min: Some(MIN_PROFICIENCY),
                max: Some(MAX_PROFICIENCY),
            }
        })
        .collect()
}

pub fn valid_proficiency(value: &Value) -> bool {
    value.is_null()
        || value
            .as_i64()
            .is_some_and(|value| (MIN_PROFICIENCY..=MAX_PROFICIENCY).contains(&value))
}

pub fn prepare_write(
    document: &Value,
    region: RecordId,
    replacement: &Value,
    valid: &BTreeSet<RecordId>,
) -> Result<(Value, Value), String> {
    let actual = language_map(document).ok_or("unsupported_communication_shape")?;
    let native = native_region(document).ok_or("communication_native_unresolved")?;
    if region == native {
        return Err("communication_native_read_only".into());
    }
    if !valid.contains(&region) {
        return Err("communication_region_unavailable".into());
    }
    if !valid_proficiency(replacement) {
        return Err("invalid_edit_value".into());
    }
    let key = region.to_string();
    if actual
        .get(&key)
        .is_some_and(|value| !valid_proficiency(value))
    {
        return Err("unsupported_communication_shape".into());
    }
    let mut next = actual.clone();
    if replacement.is_null() {
        next.remove(&key);
    } else {
        next.insert(key, replacement.clone());
    }
    Ok((Value::Object(actual.clone()), Value::Object(next)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({
            "stat": {"language": {"1": 0, "4": 100, "17": 80}, "aggressive": 10},
            "initial_stat": {"language":{"0":100}},
            "training_exp": {"language_by_region": {"2": 22, "3": 1.25, "4": 0, "9": 4294967296_i64}},
        })
    }

    #[test]
    fn exposes_raw_values_and_pending_xp_separately() {
        let document = fixture();
        let valid = BTreeSet::from([0, 1, 2, 3, 4]);
        let report = metadata(&document, &valid).unwrap();
        assert_eq!(report.native_region, Some(0));
        let region = |id| report.regions.iter().find(|row| row.id == id).unwrap();
        assert!(region(1).learned);
        assert!(!region(2).learned);
        assert_eq!(region(2).pending_xp, Some(22));
        assert_eq!(region(3).pending_xp, None);
        assert_eq!(region(4).pending_xp, Some(0));
        assert_eq!(region(9).pending_xp, None);
        let fields = fields(&document, &report, &valid);
        let field = |key| fields.iter().find(|row| row.key == key).unwrap();
        assert!(!field("language.0").editable);
        assert_eq!(field("language.1").value, json!(0));
        assert_eq!(field("language.2").value, Value::Null);
        assert_eq!(field("language.4").value, json!(100));
        assert!(!field("language.17").editable);
    }

    #[test]
    fn add_edit_remove_and_restore_keep_other_regions_and_pending_xp() {
        let mut document = fixture();
        let source = document.clone();
        let valid = BTreeSet::from([0, 1, 2, 3, 4]);
        let (before, added) = prepare_write(&document, 2, &json!(25), &valid).unwrap();
        assert_eq!(before, source["stat"]["language"]);
        assert_eq!(added, json!({"1":0,"2":25,"4":100,"17":80}));
        document["stat"]["language"] = added;

        let (_, maximized) = prepare_write(&document, 2, &json!(100), &valid).unwrap();
        assert_eq!(maximized["2"], 100);
        document["stat"]["language"] = maximized;
        let (_, removed) = prepare_write(&document, 2, &Value::Null, &valid).unwrap();
        assert_eq!(removed, before);
        assert_eq!(document["training_exp"], source["training_exp"]);
        assert_eq!(document["stat"]["aggressive"], source["stat"]["aggressive"]);

        let (_, removed_zero) = prepare_write(&document, 1, &Value::Null, &valid).unwrap();
        assert!(!removed_zero.as_object().unwrap().contains_key("1"));
        document["stat"]["language"] = removed_zero;
        let (_, restored_zero) = prepare_write(&document, 1, &json!(0), &valid).unwrap();
        assert_eq!(restored_zero["1"], 0);
    }

    #[test]
    fn rejects_native_unknown_regions_invalid_values_and_unrecognized_shapes() {
        let mut document = fixture();
        let valid = BTreeSet::from([0, 1, 2, 3, 4]);
        for value in [
            json!(-1),
            json!(101),
            json!(35.5),
            json!("100"),
            json!({"region":2}),
        ] {
            assert!(prepare_write(&document, 2, &value, &valid).is_err());
        }
        assert!(prepare_write(&document, 0, &json!(50), &valid).is_err());
        assert!(prepare_write(&document, 17, &json!(50), &valid).is_err());
        document["initial_stat"]["language"] = json!({"0":100,"1":100});
        assert!(prepare_write(&document, 1, &json!(50), &valid).is_err());
        document["stat"]["language"] = json!({"00":12});
        assert!(metadata(&document, &valid).is_none());
    }
}
