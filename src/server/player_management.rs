//! Additional player actions use the same recorded batch as Staff and Teams.
//! Never interpret the absence of a key as a request to widen a group.
use super::*;

#[derive(Clone, PartialEq)]
pub(super) struct Protection {
    floors: BTreeMap<String, Value>,
    native: Value,
    pending: Value,
    retirement: Value,
}
impl Protection {
    pub(super) fn floor(&self, key: &str) -> Option<i64> {
        match self.floors.get(key)? {
            Value::Null => Some(0),
            n => n.as_i64().filter(|v| (0..=1000).contains(v)),
        }
    }
}

pub(super) fn roster(ctx: &StableServerCtx<'_>, club: usize) -> Result<Vec<usize>, String> {
    let mut ids = scope_ids(ctx, Athlete, EditScope::Roster(club))?;
    ids.sort_unstable();
    if ids.windows(2).any(|w| w[0] == w[1]) {
        return Err("stale_preview".into());
    }
    Ok(ids)
}

pub(super) fn snapshot(ctx: &StableServerCtx<'_>, id: usize) -> Result<Watch, String> {
    let doc = records::read_document(ctx, Athlete, id)?;
    let info = records::detail_for_edits(ctx, Athlete, id, true)?;
    let club = info.summary.team_id;
    let contract = doc["contract"].clone();
    if contract.is_null() || (club.is_none() && contract.get("FreeAgent").is_none()) {
        return Err("unsupported_contract_shape".into());
    }
    let mut p = Protection {
        native: doc["initial_stat"]["language"].clone(),
        pending: doc["training_exp"]["language_by_region"].clone(),
        retirement: doc["retirement"].clone(),
        floors: BTreeMap::new(),
    };
    let mut values = BTreeMap::new();
    for f in info.fields {
        if !f.editable || f.section == Section::Contracts {
            continue;
        }
        if let Some(champ) = f.key.strip_prefix("mastery.") {
            p.floors.insert(
                f.key.clone(),
                doc["champion_proficiency"][champ]["floor"].clone(),
            );
            // Unrestorable values remain visible as read-only observations.
            if champ.len() > 64
                || !p
                    .floor(&f.key)
                    .is_some_and(|lo| f.value.as_i64().is_some_and(|n| (lo..=1000).contains(&n)))
            {
                continue;
            }
        }
        values.insert(f.key, f.value);
    }
    Ok(Watch {
        values,
        contract,
        club,
        members: vec![],
        player: Some(p),
    })
}

pub(super) fn expand(
    ctx: &StableServerCtx<'_>,
    plan: &OfficePlan,
    id: usize,
    w: &Watch,
    out: &mut Vec<Edit>,
) -> Result<(), String> {
    let p = w.player.as_ref().ok_or("stale_preview")?;
    let mut emit = |key: &str, after: Value| -> Result<(), String> {
        let before = w.values.get(key).ok_or("bulk_field_unavailable")?;
        if key.starts_with("mastery.") {
            let floor = p.floor(key).ok_or("field_unavailable")?;
            if !after.as_i64().is_some_and(|n| (floor..=1000).contains(&n)) {
                return Err("bulk_value_out_of_range".into());
            }
        }
        if out.len() >= MAX_EDITS {
            return Err("too_many_edits".into());
        }
        out.push(Edit {
            kind: Athlete,
            id,
            key: key.into(),
            before: before.clone(),
            after,
        });
        Ok(())
    };
    match &plan.task {
        OfficeTask::Fields(base) => {
            if base.is_empty()
                || base.len() > MAX_EDITS
                || (plan.scope != OfficeScope::One && base.len() != 1)
            {
                return Err("invalid_edit_value".into());
            }
            let record = records::detail(ctx, Athlete, id)?;
            let mut seen = BTreeSet::new();
            for e in base {
                if Subject(e.kind, e.id) != plan.subject
                    || !seen.insert(records::canonical_key(&e.key))
                {
                    return Err("stale_preview".into());
                }
                let f = record
                    .fields
                    .iter()
                    .find(|f| f.key == e.key && allowed(Athlete, f, w))
                    .ok_or("bulk_field_unavailable")?;
                if id == plan.subject.1 && f.value != e.before {
                    return Err("stale_preview".into());
                }
                let mut test = Edit {
                    kind: Athlete,
                    id,
                    key: f.key.clone(),
                    before: f.value.clone(),
                    after: f.value.clone(),
                };
                if records::preview_value(f, &test)? != f.value {
                    return Err("invalid_edit_value".into());
                }
                test.after = e.after.clone();
                emit(&f.key, records::preview_value(f, &test)?)?;
            }
        }
        OfficeTask::PlayerRule { champions, action } => {
            let stats;
            let keys = if let Some(keys) = champions {
                if keys.is_empty()
                    || keys.len() > MAX_EDITS
                    || !keys.windows(2).all(|a| a[0] < a[1])
                    || keys.iter().any(|k| !k.starts_with("mastery."))
                {
                    return Err("no_batch_fields".into());
                }
                keys
            } else {
                stats = records::PLAYER_STATS
                    .iter()
                    .map(|k| format!("stat.{k}"))
                    .collect::<Vec<_>>();
                &stats
            };
            for key in keys {
                let (lo, hi) = if champions.is_some() {
                    (p.floor(key).ok_or("bulk_field_unavailable")?, 1000i64)
                } else {
                    (0, 100i64)
                };
                let old = w
                    .values
                    .get(key)
                    .and_then(Value::as_i64)
                    .filter(|n| (lo..=hi).contains(n))
                    .ok_or("bulk_field_unavailable")?;
                let n = match *action {
                    SectionBatchAction::Max => hi,
                    SectionBatchAction::Set(n) if (lo..=hi).contains(&n) => n,
                    SectionBatchAction::Adjust(n) if n != 0 && (-hi..=hi).contains(&n) => {
                        (old + n).clamp(lo, hi)
                    }
                    _ => return Err("bulk_value_out_of_range".into()),
                };
                emit(key, json!(n))?;
            }
        }
        OfficeTask::Section(_) => return Err("unsupported_bulk_group".into()),
    }
    Ok(())
}
