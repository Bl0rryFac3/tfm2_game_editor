//! Additional actions on the exact player selected in Scouting.
use super::*;
use crate::protocol::OfficeLine;

// Never interpret deleting the text in a numeric input as removing a language.
// Only the explicit removal action puts this marker in the local draft.
pub(super) const REMOVE: &str = "\0";
#[derive(Default)]
pub(super) struct PlayerTools {
    pub(super) active: BTreeSet<String>,
    pub(super) checked: BTreeSet<String>,
    pub(super) subset: MasterySubset,
}
impl PlayerTools {
    pub(super) fn includes(&self, f: &Field) -> bool {
        let Some(k) = f.key.strip_prefix("mastery.") else {
            return true;
        };
        match self.subset {
            MasterySubset::All => true,
            MasterySubset::Active => self.active.contains(k),
            MasterySubset::Inactive => !self.active.contains(k),
            MasterySubset::Checked => self.checked.contains(&f.key),
        }
    }
    pub(super) fn restore(&mut self, old: &Self, fields: &[Field]) {
        self.checked = fields
            .iter()
            .filter(|f| f.section == Section::Mastery && f.editable && old.checked.contains(&f.key))
            .map(|f| f.key.clone())
            .collect();
        self.subset = match old.subset {
            MasterySubset::Active | MasterySubset::Inactive if self.active.is_empty() => {
                MasterySubset::Checked
            }
            v => v,
        };
        // Losing checks must not turn a narrowed batch into an all-champion one.
        if self.checked.len() != old.checked.len() {
            self.checked.clear();
            self.subset = MasterySubset::Checked;
        }
    }
}
impl Desk {
    fn mirror(&self, i: usize) -> Option<usize> {
        let f = &self.data.fields[i];
        if crate::records::canonical_key(&f.key) != "trait.playstyle" {
            return None;
        }
        self.data.fields.iter().position(|v| {
            v.key != f.key && crate::records::canonical_key(&v.key) == "trait.playstyle"
        })
    }
    pub(super) fn unmirror(&mut self, i: usize) {
        if let Some(peer) = self.mirror(i) {
            self.draft.remove(&peer);
        }
    }
    pub(super) fn staged(&self, i: usize) -> Option<String> {
        if let Some(s) = self.draft.get(&i) {
            return Some(s.clone());
        }
        let peer = self.mirror(i)?;
        self.draft.get(&peer).map(|s| {
            proposed(&self.data.fields[peer], s)
                .and_then(|v| v.as_i64())
                .map(|n| (-n).to_string())
                .unwrap_or_default()
        })
    }
    pub(super) fn value(&self, i: usize) -> Option<Value> {
        let f = &self.data.fields[i];
        self.staged(i)
            .map_or_else(|| Some(f.value.clone()), |s| proposed(f, &s))
    }
    pub(super) fn player_action(&mut self, cmd: Cmd) {
        match cmd {
            CheckChampion(i) if self.group() == Group::Champions => {
                if !self
                    .indices()
                    .into_iter()
                    .skip(self.page * ROWS)
                    .take(ROWS)
                    .any(|n| n == i)
                {
                    return;
                }
                let f = &self.data.fields[i];
                if !f.editable {
                    return;
                }
                if !self.player.checked.remove(&f.key) {
                    self.player.checked.insert(f.key.clone());
                }
                if self.player.subset == MasterySubset::Checked {
                    self.select_page(self.page)
                }
                return;
            }
            CycleChampions | ClearChampions if self.group() == Group::Champions => {
                if cmd == ClearChampions {
                    self.player.checked.clear();
                } else {
                    self.player.subset = match self.player.subset {
                        MasterySubset::All if self.player.active.is_empty() => {
                            MasterySubset::Checked
                        }
                        MasterySubset::All => MasterySubset::Active,
                        MasterySubset::Active => MasterySubset::Inactive,
                        MasterySubset::Inactive => MasterySubset::Checked,
                        MasterySubset::Checked => MasterySubset::All,
                    }
                }
                self.select_page(0);
                return;
            }
            _ => {}
        }
        let Some(i) = self.selected else { return };
        let f = &self.data.fields[i];
        if !f.editable {
            return;
        }
        let current = self.value(i).unwrap_or_else(|| f.value.clone());
        let next = match (cmd, f.section) {
            (ToggleTrait, Section::Traits) => {
                let threshold = crate::records::TRAIT_ACTIVATION_VALUE;
                let before = f.value.as_i64().unwrap_or_default();
                let now = current.as_i64().unwrap_or(before);
                if (before >= threshold) != (now >= threshold) {
                    before
                } else if now >= threshold {
                    threshold - 1
                } else {
                    threshold
                }
            }
            (ClearTrait, Section::Traits) => 0,
            (MaxRegion, Section::Languages) => 100,
            (ToggleRegion, Section::Languages) if current.is_null() => {
                f.value.as_i64().unwrap_or(1)
            }
            (ToggleRegion, Section::Languages) => {
                if f.value.is_null() {
                    self.draft.remove(&i);
                } else {
                    self.draft.insert(i, REMOVE.into());
                }
                return;
            }
            _ => return,
        };
        self.unmirror(i);
        if self.data.fields[i].value.as_i64() == Some(next) {
            self.draft.remove(&i);
        } else {
            self.draft.insert(i, next.to_string());
        }
    }
    pub(super) fn validate_player(&self) -> Result<(), &'static str> {
        if self.subject().0 != Athlete || self.scope != 0 {
            return Ok(());
        }
        let changed = |prefix: &str| {
            self.draft
                .keys()
                .any(|&i| self.data.fields[i].key.starts_with(prefix))
        };
        if changed("position.")
            && self
                .data
                .fields
                .iter()
                .enumerate()
                .filter(|(i, f)| {
                    f.section == Section::Positions
                        && self
                            .value(*i)
                            .and_then(|v| v.as_i64())
                            .is_some_and(|v| v > 0)
                })
                .count()
                > 3
        {
            return Err("max_three_positions");
        }
        for pair in ["hidden.stamina_recovery", "hidden.stamina_cost_per_set"] {
            if changed(pair) {
                let number = |suffix: &str| {
                    self.data
                        .fields
                        .iter()
                        .position(|f| f.key == format!("{pair}_{suffix}"))
                        .and_then(|i| self.value(i)?.as_i64())
                };
                if !matches!((number("min"),number("max")),(Some(a),Some(b)) if a<=b) {
                    return Err("invalid_stamina_range");
                }
            }
        }
        Ok(())
    }
    pub(super) fn keys(&self) -> Vec<String> {
        if !self.player.checked.is_empty() {
            return self.player.checked.iter().cloned().collect();
        }
        let mut keys: Vec<_> = self
            .data
            .fields
            .iter()
            .filter(|f| f.section == Section::Mastery && f.editable && self.player.includes(f))
            .map(|f| f.key.clone())
            .collect();
        keys.sort();
        keys
    }
    pub(super) fn highest_floor(&self, keys: &[String]) -> i64 {
        self.data
            .fields
            .iter()
            .filter(|f| {
                f.section == Section::Mastery && f.editable && keys.binary_search(&f.key).is_ok()
            })
            .filter_map(|f| f.min)
            .max()
            .unwrap_or(0)
    }
    pub(super) fn player_rule(&self) -> Result<OfficeTask, &'static str> {
        if !self.draft.is_empty() {
            return Err("rv_pending");
        }
        let mastery = self.group() == Group::MasteryRule;
        let hi = if mastery { 1000 } else { 100 };
        let champions = if mastery {
            let keys = self.keys();
            if keys.is_empty() {
                return Err("no_batch_fields");
            }
            Some(keys)
        } else {
            None
        };
        let n = self.arg.trim().parse::<i64>().ok();
        let action = match (self.rule, n) {
            (2, _) => Batch::Max,
            (0, Some(v))
                if champions
                    .as_ref()
                    .is_some_and(|keys| v < self.highest_floor(keys)) =>
            {
                return Err("bulk_value_out_of_range")
            }
            (0, Some(v)) if (0..=hi).contains(&v) => Batch::Set(v),
            (1, Some(v)) if v != 0 && (-hi..=hi).contains(&v) => Batch::Adjust(v),
            _ => return Err("bulk_value_out_of_range"),
        };
        Ok(OfficeTask::PlayerRule { champions, action })
    }
    pub(super) fn valid_player_line(&self, line: &OfficeLine) -> bool {
        let e = &line.edit;
        let Some(f) = self
            .data
            .fields
            .iter()
            .find(|f| f.key == e.key && f.editable)
        else {
            return false;
        };
        if f.section != Section::Mastery {
            return line.floor.is_none();
        }
        let Some(lo) = line.floor.filter(|n| (0..=1000).contains(n)) else {
            return false;
        };
        (e.id != self.subject().1 || f.min == Some(lo))
            && [&e.before, &e.after]
                .iter()
                .all(|v| v.as_i64().is_some_and(|n| (lo..=1000).contains(&n)))
    }
}

pub(super) fn valid_rule(line: &OfficeLine, champions: Option<&[String]>, action: Batch) -> bool {
    let e = &line.edit;
    if e.kind != Athlete {
        return false;
    }
    let (lo, hi) = if let Some(keys) = champions {
        if keys.binary_search(&e.key).is_err() {
            return false;
        }
        let Some(lo) = line.floor else { return false };
        (lo, 1000)
    } else {
        if !e
            .key
            .strip_prefix("stat.")
            .is_some_and(|k| crate::records::PLAYER_STATS.contains(&k))
        {
            return false;
        }
        (0, 100)
    };
    let Some(old) = e.before.as_i64().filter(|n| (lo..=hi).contains(n)) else {
        return false;
    };
    let expected = match action {
        Batch::Set(n) => n,
        Batch::Max => hi,
        Batch::Adjust(n) => old.saturating_add(n).clamp(lo, hi),
    };
    e.after.as_i64() == Some(expected)
}
