//! Read-only snapshots for the Career roster panel. No writes, preview tokens or disk cache.
use crate::{
    protocol::RecordKind,
    records::{self, PLAYER_STATS, POSITIONS},
};
use mod_api_stable::{RecordKindV1, StableServerCtx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Reverse;

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct Member {
    pub id: usize,
    pub name: String,
    pub skills: [Option<u8>; 12],
    pub roles: [Option<u8>; 5],
}
impl Member {
    pub fn primary(&self) -> Option<usize> {
        (0..5)
            .filter(|i| self.roles[*i].unwrap_or(0) > 0)
            .min_by_key(|i| Reverse(self.roles[*i]))
    }
    // This is a projection from the eight base skill values, including
    // Judgment. Never substitute the 12-stat average or round a partial set.
    pub fn core_ovr(&self) -> Option<u8> {
        let sum = self.skills[..8].iter().try_fold(0u16, |n, &v| {
            v.filter(|&x| x <= 100).map(|x| n + u16::from(x))
        })?;
        Some(((sum + 4) / 8) as u8)
    }
    pub fn average(&self) -> Option<f64> {
        self.skills
            .iter()
            .try_fold(0., |sum, &x| Some(sum + x? as f64))
            .map(|n| n / 12.)
    }
}
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct Mastery {
    pub key: String,
    pub value: u16,
    pub floor: Option<u16>,
    /// Sum of recorded champion appearances across all available season rows.
    #[serde(default)]
    pub sets: Option<u32>,
}
/// Read-only, bounded scalar fields. Never retain asset names or custom images.
#[derive(Debug, Serialize, Deserialize, Default, Clone, PartialEq, Eq)]
pub struct PlayerFacts {
    pub origin: Option<usize>,
    pub language: [Option<u8>; 6],
    pub language_xp: [Option<i32>; 6],
    pub streaming_minutes: [Option<u32>; 4],
    pub transfer_locked: Option<bool>,
    pub years_as_fa: Option<u32>,
    pub custom_portrait: Option<bool>,
}

impl PlayerFacts {
    fn read(doc: &Value) -> Self {
        Self {
            origin: crate::communication::native_region(doc),
            language: std::array::from_fn(|i| points(&doc["stat"]["language"][i.to_string()])),
            language_xp: std::array::from_fn(|i| {
                doc["training_exp"]["language_by_region"][i.to_string()].as_i64()?.try_into().ok()
            }),
            streaming_minutes: ["streaming_minutes", "streaming_minutes_prev_week",
                "streaming_minutes_prev_month", "streaming_minutes_prev_year"]
                .map(|key| doc[key].as_u64()?.try_into().ok()),
            transfer_locked: doc["management"]["transfer_locked"].as_bool(),
            years_as_fa: doc["years_as_fa"].as_u64().and_then(|n| n.try_into().ok()),
            custom_portrait: doc["face"].get("custom_image").map(|v| !v.is_null()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct ContractNotice {
    // A unique previous club at the current boundary, and whether the
    // completed spell was explicitly marked as a loan.
    pub previous: Option<(usize, bool)>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_notice: Option<ContractNotice>,
    pub team_id: Option<usize>,
    pub id: usize,
    pub team: String,
    pub crest: Option<String>,
    pub region: Option<usize>,
    pub communication: Option<u8>,
    pub members: Vec<Member>,
    pub status: [Option<u8>; 3],
    pub potential: Option<u8>,
    pub age: Option<u8>,
    pub squad: String,
    pub wage: Option<f64>,
    pub end: String,
    pub champs: Vec<Mastery>,
    // Signed counters for the first eight PLAYER_STATS. Neither a rate nor a grant.
    #[serde(default)]
    pub training_xp: [Option<i32>; 8],
    // Only the four mapped tendencies, with playstyle represented once.
    #[serde(default)]
    pub tendencies: [Option<i16>; 4],
    #[serde(default)]
    pub fields: Vec<crate::protocol::Field>,
    #[serde(default)]
    pub agreement: Value,
    #[serde(default)]
    pub facts: PlayerFacts,
    pub avatar: Option<[u8; 6]>,
    #[serde(default)]
    pub portraits:Vec<usize>,
    /// ID-bound, numeric appearance only. Older snapshots need no migration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teammate_badges: Vec<(usize, [u8; 6])>,
    pub retiring: Option<u16>,
    /// Distinguish an explicit Active record from missing or malformed lifecycle data.
    #[serde(default)]
    pub active: bool,
    /// Native reference ratings in week, month, year, initial order.
    #[serde(default)]
    pub history: [[Option<u8>; 12]; 4],
}
fn points(x: &Value) -> Option<u8> {
    x.as_u64().filter(|v| *v <= 100).map(|v| v as u8)
}
fn plain(x: &Value) -> String {
    x.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect()
}
fn member(id: usize, name: String, stat: &Value) -> Member {
    Member {
        id,
        name,
        skills: std::array::from_fn(|i| points(&stat[PLAYER_STATS[i]])),
        roles: std::array::from_fn(|i| points(&stat[POSITIONS[i]])),
    }
}
fn champions(doc: &Value) -> Vec<Mastery> {
    let mut pool = Vec::new();
    if let Some(map) = doc.as_object() {
        for (key, val) in map {
            if key.is_empty()
                || key.len() > 64
                || !key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            {
                continue;
            }
            if let Some(x) = val["value"].as_u64().filter(|v| *v <= 1000) {
                pool.push(Mastery {
                    key: key.clone(),
                    value: x as u16,
                    sets: None,
                    floor: val["floor"]
                        .as_u64()
                        .filter(|v| *v <= 1000)
                        .map(|v| v as u16),
                })
            }
        }
    }
    pool.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.key.cmp(&b.key)));
    pool.truncate(256);
    pool
}
fn native_face(face:&Value,id:usize)->bool{
    face["custom_image"].as_str().is_some_and(|key|key==format!("custom:custom_athlete_face/{id}"))
}
fn avatar(face: &Value) -> Option<[u8; 6]> {
    if !face["custom_image"].is_null() {
        return None;
    }
    let mut out = [0; 6];
    for (i, k) in [
        "hair",
        "hair_color",
        "glasses",
        "top_color",
        "pants_color",
        "necklace",
    ]
    .iter()
    .enumerate()
    {
        out[i] = u8::try_from(face[*k].as_u64()?).ok()?;
    }
    // A modded appearance outside the observed palette must use the
    // existing fallback instead of silently inventing colors or variants.
    out.iter().zip([13, 15, 6, 15, 15, 6]).all(|(&v, max)| v <= max).then_some(out)
}
// Treat malformed or incomplete statistics as unavailable, never as zero.
fn appearances(doc: &Value) -> Option<std::collections::BTreeMap<&str, u32>> {
    let mut totals = std::collections::BTreeMap::new();
    for season in doc["season_statistics"].as_array()? {
        for lane in season["by_position"].as_object()?.values() {
            for (key, row) in lane["champion_detail"].as_object()? {
                let count = u32::try_from(row["matches"].as_u64()?).ok()?;
                let total = totals.entry(key.as_str()).or_insert(0u32);
                *total = total.checked_add(count)?;
            }
        }
    }
    Some(totals)
}
fn fill(data: &mut Snapshot, doc: &Value) {
    data.facts = PlayerFacts::read(doc);
    data.portraits.clear();
    if native_face(&doc["face"],data.id){data.portraits.push(data.id);}
    data.fields = records::roster_fields(doc);
    data.training_xp = std::array::from_fn(|i| {
        doc["training_exp"][PLAYER_STATS[i]]
            .as_i64()?
            .try_into()
            .ok()
    });
    data.tendencies = std::array::from_fn(|i| {
        let n = doc["trait_values"]
            .as_object()?
            .get(&i.to_string())?
            .as_i64()?;
        let min = if i == 0 { -100 } else { 0 };
        (min..=100).contains(&n).then_some(n as i16)
    });
    data.agreement = doc["contract"].clone();
    data.contract_notice = crate::server::employment::notice(doc);
    data.champs = champions(&doc["champion_proficiency"]);
    if let Some(counts) = appearances(doc) {
        for c in &mut data.champs {
            c.sets = Some(counts.get(c.key.as_str()).copied().unwrap_or(0));
        }
    }
    data.status = ["stamina", "condition", "stress"].map(|key| points(&doc["management"][key]));
    data.potential = points(&doc["hidden"]["potential"]);
    data.age = points(&doc["age"]);
    data.avatar = avatar(&doc["face"]);
    data.squad = plain(&doc["squad_status"]);
    let contract = &doc["contract"]["InContract"];
    data.wage = contract["weekly_salary"].as_f64().filter(|x| *x >= 0.);
    data.end = plain(&contract["end_date"])
        .split('T')
        .next()
        .unwrap_or_default()
        .to_owned();
    data.communication = data
        .region
        .and_then(|region| points(&doc["stat"]["language"][region.to_string()]));
    data.retiring = records::retirement_year(RecordKind::Athlete, doc);
    data.active = doc["retirement"].as_str() == Some("Active");
    data.history = [
        "prev_week_stat",
        "prev_month_stat",
        "prev_year_stat",
        "initial_stat",
    ]
    .map(|k| std::array::from_fn(|i| points(&doc[k][PLAYER_STATS[i]])));
}
/// Only team IDs are reused while stepping between players. Never cache values or
/// names. Opening, refresh, management ticks, edits and changing careers invalidate
/// this hint. Recheck every contract to avoid displaying a departed teammate.
pub(crate) struct Membership {
    team: usize,
    at: std::time::Instant,
    ids: Vec<usize>,
}
fn members(
    ctx: &StableServerCtx<'_>,
    team: usize,
    selected: Option<usize>,
    cache: &mut Option<Membership>,
) -> Result<Vec<usize>, String> {
    if let Some(m) = cache.as_ref().filter(|m| {
        m.team == team
            && m.at.elapsed() < std::time::Duration::from_secs(15)
            && selected.is_some_and(|id| m.ids.contains(&id))
    }) {
        if m.ids.iter().all(|&id| {
            Some(id) == selected
                || ctx
                    .record_get_json(RecordKindV1::Athlete, id, "contract.InContract.team_id")
                    .and_then(|v| serde_json::from_str::<usize>(&v).ok())
                    == Some(team)
        }) {
            return Ok(m.ids.clone());
        }
    }
    *cache = None;
    let ids = records::roster_ids(ctx, RecordKind::Athlete, team)?;
    if ids.len() > 128 {
        return Err("unsupported_record_shape".into());
    }
    *cache = Some(Membership {
        team,
        at: std::time::Instant::now(),
        ids: ids.clone(),
    });
    Ok(ids)
}
pub(crate) fn snapshot(
    ctx: &StableServerCtx<'_>,
    player: Option<usize>,
    club: Option<usize>,
    cache: &mut Option<Membership>,
) -> Result<Snapshot, String> {
    let requested = player
        .map(|id| records::read_document(ctx, RecordKind::Athlete, id))
        .transpose()?;
    let team = match &requested {
        Some(doc) => doc["contract"]["InContract"]["team_id"]
            .as_u64()
            .and_then(|v| v.try_into().ok()),
        None => club,
    };
    let mut data = Snapshot {
        team_id: team,
        ..Snapshot::default()
    };
    if let Some(t) = team {
        data.team = ctx
            .record_get_string(RecordKindV1::Team, t, "name")
            .unwrap_or_default()
            .chars()
            .take(64)
            .collect();
        data.crest = ctx
            .record_get_string(RecordKindV1::Team, t, "logo")
            .filter(|x| !x.is_empty() && x.len() < 512);
        data.region = records::team_region(ctx, t);
        for id in members(ctx, t, player, cache)? {
            if Some(id) == player {
                continue;
            }
            // The host can retain retired athletes, including staff conversions.
            if ctx
                .record_get_json(RecordKindV1::Athlete, id, "retirement")
                .and_then(|s| serde_json::from_str::<String>(&s).ok())
                .as_deref()
                == Some("Retired")
            {
                continue;
            }
            let Some(stat) = ctx
                .record_get_json(RecordKindV1::Athlete, id, "stat")
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .filter(Value::is_object)
            else {
                continue;
            };
            let name = ctx
                .record_get_string(RecordKindV1::Athlete, id, "name")
                .unwrap_or_else(|| format!("#{id}"));
            let candidate = member(id, name.chars().take(64).collect(), &stat);
            if candidate.skills.iter().any(Option::is_some) {
                data.members.push(candidate);
            }
        }
    }
    if let (Some(id), Some(doc)) = (player, &requested) {
        let selected = member(id, plain(&doc["name"]), &doc["stat"]);
        if selected.skills.iter().all(Option::is_none) {
            return Err("record_unavailable".into());
        }
        data.members.push(selected)
    }
    if data.members.len() > 128 {
        return Err("unsupported_record_shape".into());
    }
    data.members.sort_by_key(|m| {
        (
            m.primary().unwrap_or(5),
            Reverse(m.primary().and_then(|j| m.roles[j])),
            m.id,
        )
    });
    let doc = if let (Some(id), Some(doc)) = (player, requested) {
        data.id = id;
        doc
    } else {
        // Only an automatic club landing may skip unreadable candidates.
        // Always bind the complete record to the elected athlete and club.
        let (index, doc) = data
            .members
            .iter()
            .enumerate()
            .find_map(|(index, m)| {
                let doc = records::read_document(ctx, RecordKind::Athlete, m.id).ok()?;
                let employer = doc["contract"]["InContract"]["team_id"].as_u64()?;
                (Some(employer as usize) == team && doc["stat"].is_object()).then_some((index, doc))
            })
            .ok_or("record_unavailable")?;
        data.members.drain(..index);
        data.id = data.members[0].id;
        doc
    };
    fill(&mut data, &doc);
    // Limit optional appearance reads to two ordinary pages. Do not fetch
    // full teammate records, transmit custom art, or cache across careers.
    if data.members.len() <= 24 {
        for member in &data.members {
            if member.id == data.id {
                continue;
            }
            if let Some(face) = ctx
                .record_get_json(RecordKindV1::Athlete, member.id, "face")
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            {
                if native_face(&face,member.id){data.portraits.push(member.id);}
                else if let Some(value)=avatar(&face){data.teammate_badges.push((member.id,value));}
            }
        }
    }
    Ok(data)
}
pub fn stats(xs: impl Iterator<Item = Option<u8>>) -> Option<[f64; 3]> {
    let mut values: Vec<_> = xs.flatten().collect();
    if values.len() < 2 {
        return None;
    }
    values.sort_unstable();
    let quantile = |q: f64| {
        let i = q * (values.len() - 1) as f64;
        let a = values[i.floor() as usize] as f64;
        a + (values[i.ceil() as usize] as f64 - a) * i.fract()
    };
    Some([
        quantile(0.25),
        values.iter().map(|v| *v as f64).sum::<f64>() / values.len() as f64,
        quantile(0.75),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_is_distinct_from_zero_and_does_not_change_a_mean() {
        let p = member(
            42,
            "Sample".into(),
            &json!({"last_hit":0,"skill_avoid":105,"top":0,"mid":43,"support":43}),
        );
        assert_eq!(p.skills[0], Some(0));
        assert_eq!(p.skills[1], None);
        assert_eq!(p.average(), None);
        assert_eq!(p.primary(), Some(2));
        assert_eq!(Member::default().primary(), None);
        assert_eq!(stats([None, Some(20)].into_iter()), None);
        assert_eq!(
            stats([Some(0), Some(10), Some(20), Some(30), None].into_iter()),
            Some([7.5, 15., 22.5])
        );
    }
    #[test]
    fn capi_average_is_not_a_native_overall_rating() {
        let p = Member {
            skills: [49, 89, 51, 16, 54, 98, 51, 98, 75, 22, 61, 81].map(Some),
            ..Default::default()
        };
        assert_eq!(format!("{:.2}", p.average().unwrap()), "62.08");
    }
    #[test]
    fn mastery_is_ordered_bounded_and_keeps_the_stored_floor() {
        let m = champions(
            &json!({"jiangshi":{"value":790,"floor":390},"monk":{"value":730},"z":{"value":300},"a":{"value":300},"invalid":{"value":1001},"bad/id":{"value":770},"none":{"floor":80}}),
        );
        assert_eq!(
            m.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            ["jiangshi", "monk", "a", "z"]
        );
        assert_eq!(m[0].floor, Some(390));
        assert_eq!(m[1].floor, None);
    }
    #[test]
    fn no_appearance_or_custom_resource_is_transmitted() {
        let mut p = Snapshot::default();
        fill(
            &mut p,
            &json!({"face":{"custom_image":"private artwork"},"squad_status":"Sub","retirement":{"Decided":{"retire_after_year":2027}}}),
        );
        assert!(p.avatar.is_none());
        assert_eq!(p.retiring, Some(2027));
        assert!(!serde_json::to_string(&p)
            .unwrap()
            .contains("private artwork"));
        assert!(p.wage.is_none());
    }
    #[test]
    fn communication_is_taken_from_the_affiliated_region() {
        let mut p = Snapshot {
            region: Some(1),
            ..Default::default()
        };
        fill(&mut p, &json!({"stat":{"language":{"0":100,"1":0}}}));
        assert_eq!(p.communication, Some(0));
        fill(&mut p, &json!({}));
        assert_eq!(p.communication, None);
    }
}

#[cfg(test)]
mod observed_training {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_named_fields_not_iteration_order_or_unknown_trait_ids() {
        let mut s = Snapshot::default();
        let doc = json!({"training_exp": {"concentration":-5, "mental":0, "judgement":12,
            "last_hit":-345, "positioning":7, "skill_avoid":2, "skill_hit":34,
            "control_speed":4, "order":99, "top":10},
            "trait_values":{"4":100, "3":19, "0":-81, "1":0}});
        fill(&mut s, &doc);
        assert_eq!(s.training_xp, [-345, 2, 34, 4, 7, 12, 0, -5].map(Some));
        assert_eq!(s.tendencies, [Some(-81), Some(0), None, Some(19)]);
        assert!(s.fields.iter().all(|f| !f.key.contains("training_exp")));
    }

    #[test]
    fn invalid_data_and_reuse_produce_holes_instead_of_invented_zeroes() {
        let mut s = Snapshot::default();
        fill(
            &mut s,
            &json!({"training_exp":{"mental":0},"trait_values":{"0":100}}),
        );
        assert_eq!(s.training_xp[6], Some(0));
        fill(
            &mut s,
            &json!({"training_exp":{"last_hit":2147483648_i64,"skill_hit":"5",
            "judgement":true,"concentration":5.5,"mental":null},
            "trait_values":{"0":-101,"1":-1,"2":101,"3":false}}),
        );
        assert_eq!(s.training_xp, [None; 8]);
        assert_eq!(s.tendencies, [None; 4]);
        fill(
            &mut s,
            &json!({"training_exp":[1,2,3],"trait_values":[1,2,3,4]}),
        );
        assert_eq!(s.training_xp, [None; 8]);
        assert_eq!(s.tendencies, [None; 4]);
    }

    #[test]
    fn an_older_snapshot_still_decodes_without_training() {
        let mut doc = serde_json::to_value(Snapshot::default()).unwrap();
        for field in ["training_xp", "tendencies"] {
            doc.as_object_mut().unwrap().remove(field);
        }
        let s: Snapshot = serde_json::from_value(doc).unwrap();
        assert_eq!(s.training_xp, [None; 8]);
        assert_eq!(s.tendencies, [None; 4]);
    }
}

#[cfg(test)]
mod set_evidence {
    use super::*;
    use serde_json::json;

    fn parse(stats: Value) -> Vec<Mastery> {
        let mut d = Snapshot::default();
        fill(
            &mut d,
            &json!({"season_statistics":stats,"champion_proficiency":{
               "archer":{"value":50,"floor":80},"demon":{"value":1000,"floor":500}
            }}),
        );
        d.champs
    }

    #[test]
    fn count_by_key_across_positions_and_seasons_preserves_subfloor() {
        let rows = parse(json!([{"by_position":{
          "Top":{"champion_detail":{"archer":{"matches":2},"other":{"matches":8}}},
          "Mid":{"champion_detail":{"archer":{"matches":1}}}}},
          {"by_position":{"Top":{"champion_detail":{"archer":{"matches":4}}}}}]));
        assert_eq!(rows[0].sets, Some(0));
        assert_eq!(
            (rows[1].sets, rows[1].value, rows[1].floor),
            (Some(7), 50, Some(80))
        );
    }
    #[test]
    fn unknown_rows_are_distinct_from_empty_records() {
        assert_eq!(parse(json!([]))[0].sets, Some(0));
        for stats in [
            Value::Null,
            json!({}),
            json!([{}]),
            json!([{"by_position":{"Top":{}}}]),
        ] {
            assert!(parse(stats).iter().all(|c| c.sets.is_none()));
        }
    }
    #[test]
    fn reject_malformed_and_overflowing_counts_without_losing_mastery() {
        for n in [
            json!(-1),
            json!(false),
            json!("2"),
            json!(1.1),
            json!(4294967296u64),
            json!(4294967295u64),
        ] {
            let rows = parse(json!([{"by_position":{
              "Top":{"champion_detail":{"archer":{"matches":n}}},
              "Mid":{"champion_detail":{"archer":{"matches":1}}}}}]));
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|c| c.sets.is_none()));
        }
    }
    #[test]
    fn old_mastery_messages_have_no_observed_counts() {
        let row: Mastery =
            serde_json::from_value(json!({"key":"archer","value":7,"floor":80})).unwrap();
        assert_eq!(row.sets, None);
    }
}

#[cfg(test)]
mod career_history_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reference_order_and_field_keys_are_independent_of_json_order() {
        let mut data = Snapshot::default();
        fill(
            &mut data,
            &json!({
                "initial_stat":{"ego":87,"last_hit":12},
                "prev_year_stat":{"mental":33,"ego":50},
                "prev_week_stat":{"last_hit":0,"other":44},
                "prev_month_stat":{"last_hit":100}
            }),
        );
        assert_eq!(
            data.history.map(|r| r[0]),
            [Some(0), Some(100), None, Some(12)]
        );
        assert_eq!(data.history[2][6], Some(33));
        assert_eq!(data.history[3][11], Some(87));
    }

    #[test]
    fn invalid_ratings_and_missing_previous_data_are_not_zeroes() {
        let mut data = Snapshot::default();
        fill(
            &mut data,
            &json!({"initial_stat":{"last_hit":-1,"mental":101,"ego":"18","skill_hit":1.5},
            "prev_week_stat":{"ego":9},"retirement":"Active"}),
        );
        assert_eq!(data.history[3], [None; 12]);
        assert!(data.active);
        fill(&mut data, &json!({}));
        assert_eq!(data.history, [[None; 12]; 4]);
        assert!(!data.active);
    }

    #[test]
    fn decisions_are_independent_of_a_signed_contract_or_expiry() {
        let mut data = Snapshot::default();
        let mut doc = json!({"retirement":{"Decided":{"retire_after_year":2027}},
            "contract":{"InContract":{"end_date":"2028-12-31T23:59:59"}}});
        fill(&mut data, &doc);
        assert!(!data.active);
        assert_eq!(data.retiring, Some(2027));
        assert_eq!(data.end, "2028-12-31");
        for bad in [
            json!(null),
            json!("Retired"),
            json!({"Decided":{"retire_after_year":999}}),
            json!({"Decided":{"retire_after_year":"2027"}}),
            json!({"Active":{},"Decided":{"retire_after_year":2027}}),
        ] {
            doc["retirement"] = bad;
            fill(&mut data, &doc);
            assert!(!data.active && data.retiring.is_none());
        }
    }

    #[test]
    fn pre_55_snapshots_retain_existing_decision_with_unknown_history() {
        let mut v = serde_json::to_value(Snapshot {
            retiring: Some(2029),
            ..Default::default()
        })
        .unwrap();
        for k in ["active", "history"] {
            v.as_object_mut().unwrap().remove(k);
        }
        let d: Snapshot = serde_json::from_value(v).unwrap();
        assert_eq!(d.retiring, Some(2029));
        assert!(!d.active);
        assert_eq!(d.history, [[None; 12]; 4]);
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn core_rating_rounds_every_possible_sum_once() {
        for sum in 0..=800u16 {
            let mut p = Member::default();
            for i in 0..8 {
                p.skills[i] = Some(sum.saturating_sub(i as u16 * 100).min(100) as u8);
            }
            assert_eq!(p.core_ovr(), Some((f64::from(sum) / 8.).round() as u8));
            assert!(p.average().is_none());
            p.skills[8..].fill(Some(100));
            assert_eq!(p.core_ovr(), Some((f64::from(sum) / 8.).round() as u8));
        }
    }

    #[test]
    fn core_uses_only_eight_complete_valid_skills() {
        let skills = [100,45,77,79,98,48,93,88,70,40,88,55].map(Some);
        let mut p = Member { skills, ..Default::default() };
        assert_eq!(p.core_ovr(), Some(79));
        p.skills[5] = Some(80);
        assert_eq!(p.core_ovr(), Some(83));
        for i in 0..12 {
            for val in [None, Some(101)] {
                p.skills = skills;
                p.skills[i] = val;
                assert_eq!(p.core_ovr(), (i>=8).then_some(79));
            }
        }
    }

    #[test]
    fn profile_fields_distinguish_zero_from_unknown_and_do_not_infer_a_nationality() {
        let a = PlayerFacts::read(&json!({
            "initial_stat":{"language":{"4":100,"5":100}},
            "stat":{"language":{"0":0,"1":101,"3":-5,"4":100,"99":70}},
            "training_exp":{"language_by_region":{"0":0,"2":-9,"4":4294967296i64}},
            "years_as_fa":0,"management":{"transfer_locked":false},
            "streaming_minutes":123,"streaming_minutes_prev_week":0,
            "streaming_minutes_prev_month":-1,"streaming_minutes_prev_year":1.5
        }));
        assert_eq!(a.origin,None);
        assert_eq!(a.language,[Some(0),None,None,None,Some(100),None]);
        assert_eq!(a.language_xp,[Some(0),None,Some(-9),None,None,None]);
        assert_eq!(a.streaming_minutes,[Some(123),Some(0),None,None]);
        assert_eq!((a.years_as_fa,a.transfer_locked),(Some(0),Some(false)));
        assert_eq!(PlayerFacts::read(&json!({})),PlayerFacts::default());
    }

    #[test]
    fn old_snapshots_and_custom_portraits_are_safe() {
        let mut s=Snapshot::default();
        fill(&mut s,&json!({"initial_stat":{"language":{"2":100}},
            "face":{"custom_image":"private-filename","hair":3}}));
        assert_eq!(s.facts.origin,Some(2));
        assert_eq!(s.facts.custom_portrait,Some(true));
        assert!(s.avatar.is_none());
        let mut raw=serde_json::to_value(s).unwrap();
        assert!(!raw.to_string().contains("private-filename"));
        raw.as_object_mut().unwrap().remove("facts");
        assert_eq!(serde_json::from_value::<Snapshot>(raw).unwrap().facts,PlayerFacts::default());
    }

    #[test]
    fn no_unknown_face_indices_or_external_art_are_drawn() {
        let mut face=json!({"custom_image":null,"hair":13,"hair_color":15,"glasses":6,
            "top_color":14,"pants_color":15,"necklace":6});
        assert_eq!(avatar(&face),Some([13,15,6,14,15,6]));
        for key in ["hair","hair_color","glasses","top_color","pants_color","necklace"] {
            let mut invalid=face.clone();
            invalid[key]=json!(20);
            assert_eq!(avatar(&invalid),None);
        }
        face["custom_image"]=json!("custom");
        assert_eq!(avatar(&face),None);
    }
}

#[cfg(test)]
#[test]
fn native_art_requires_the_same_numeric_athlete_id(){
 use serde_json::json;
 for key in ["custom:custom_athlete_face/03","custom:custom_athlete_face/13","custom:custom_athlete_face/3/../4","custom:logo/3","asset/base/foo","C:/images/3.png"]{
    assert!(!native_face(&json!({"custom_image":key}),3));
 }
 assert!(native_face(&json!({"custom_image":"custom:custom_athlete_face/3"}),3));
}
