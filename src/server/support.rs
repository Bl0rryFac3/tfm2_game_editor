//! A single opt-in watch, scoped to this server instance and one named player.
//! The host owns career time. Never infer a reward from two UI refreshes.
use super::*;
use crate::support::{Alumni, Command, League, Options, Panel, Team};
use mod_api_stable::RecordKindV1 as K;
use serde_json::json;

#[derive(Default)]
pub(super) struct Engine {
    serial: u64,
    // A stop/start cycle is not another season. Only an exact Undo of the
    // original change can clear a one-time grant during this server session.
    extended: BTreeSet<usize>,
    postponed: BTreeSet<usize>,
    ticket: Option<Ticket>,
    active: Option<Watch>,
    previous: Option<Value>,
    receipt: Option<Receipt>,
    counts: [u32; 7],
    alert: bool,
    blocked: bool,
}
struct Ticket {
    player: usize,
    owner: Option<usize>,
    doc: Value,
    chosen: Option<Options>,
}
struct Watch {
    player: usize,
    owner: Option<usize>,
    name: String,
    contract: Value,
    retirement: Value,
    history: Value,
    age: u64,
    settings: Options,
}
struct Receipt {
    player: usize,
    owner: Option<usize>,
    expected: Value,
    steps: Vec<Step>,
    initial: bool,
}
#[derive(Clone, Debug)]
struct Step {
    key: String,
    was: Value,
    now: Value,
    slot: usize,
}
impl Step {
    fn new(key: &str, was: Value, now: Value, slot: usize) -> Self {
        Self {
            key: key.into(),
            was,
            now,
            slot,
        }
    }
    fn reversed(&self) -> Self {
        Self::new(&self.key, self.now.clone(), self.was.clone(), self.slot)
    }
}
fn read(ctx: &StableServerCtx<'_>, id: usize) -> Option<Value> {
    let v = records::read_document(ctx, RecordKind::Athlete, id).ok()?;
    (v["id"].as_u64() == Some(id as u64) && v.get("became_staff_id") == Some(&Value::Null))
        .then_some(v)
}
fn club_exists(ctx: &StableServerCtx<'_>, d: &Value) -> bool {
    ident(&d["contract"]["InContract"]["team_id"])
        .is_some_and(|id| field(ctx, K::Team, id, "id").as_ref().and_then(ident) == Some(id))
}
fn valid(d: &Value) -> bool {
    let c = &d["contract"]["InContract"];
    d["name"]
        .as_str()
        .is_some_and(|v| !v.is_empty() && v.len() <= 192)
        && d["age"].as_u64().is_some_and(|v| (1..100).contains(&v))
        && c["team_id"].is_u64()
        && d["past_contracts"].is_array()
        && [
            "loan",
            "loan_team_id",
            "loan_from",
            "loan_to",
            "on_loan",
            "is_loan",
            "academy",
        ]
        .iter()
        .all(|k| d.get(*k).is_none())
        && c["start_date"]
            .as_str()
            .zip(c["end_date"].as_str())
            .is_some_and(|(a, b)| crate::economy::contract_dates_in_order(a, b) == Some(true))
        && d["contract"].as_object().is_some_and(|c| c.len() == 1)
        && d.get("academy_of") == Some(&Value::Null)
        && c.as_object().is_some_and(|m| m.len() == 8)
        && ["transfer_requests", "recruit_requests", "incentives"]
            .iter()
            .all(|&k| c[k].is_array())
        && ["start_date", "end_date"].iter().all(|&k| c[k].is_string())
        && ["weekly_salary", "transfer_fee"]
            .iter()
            .all(|&k| c[k].as_f64().is_some_and(|x| x >= 0. && x.is_finite()))
        && c.get("loan").is_none()
        && c.get("loan_team_id").is_none()
        && c.get("academy").is_none()
        && (d["retirement"] == "Active"
            || records::decided_year(&d["retirement"])
                .is_some_and(|y| d["retirement"] == json!({"Decided":{"retire_after_year":y}})))
}
// v0.8.0 spells can look ordinary until the return. An immediate
// change of club at zero fee or unchanged wage is ambiguous. Do not
// label it a loan, infer the parent, or write through that ambiguity.
fn uncertain_dates(d: &Value) -> bool {
    super::employment::risk(d)
        || d["past_contracts"].as_array().is_none_or(|rows| {
            rows.iter().any(|h| h["loan"] != false || h["academy"] != false)
        })
}
// Only clean, signed, ordinary terms qualify for lifecycle changes.
// A historical loan return cannot be reconstructed reliably from a date.
fn clear_for_dates(d: &Value) -> bool {
    let c = &d["contract"]["InContract"];
    valid(d)
        && !uncertain_dates(d)
        && ["transfer_requests", "recruit_requests", "incentives"]
            .iter()
            .all(|&k| c[k].as_array().is_some_and(Vec::is_empty))
        && d["past_contracts"].as_array().is_some_and(|rows| {
            rows.iter().all(|h| {
                h["loan"] == false
                    && h["academy"] == false
                    && h["team_id"].is_u64()
                    && h["start_date"]
                        .as_str()
                        .zip(h["end_date"].as_str())
                        .is_some_and(|(a, b)| {
                            crate::economy::contract_dates_in_order(a, b) == Some(true)
                        })
            })
        })
}
fn plain(d: &Value) -> Option<String> {
    let c = &d["contract"]["InContract"];
    if !clear_for_dates(d) || d["retirement"] != "Active" {
        return None;
    }
    let end = c["end_date"].as_str()?;
    if crate::economy::contract_dates_in_order(c["start_date"].as_str()?, end) != Some(true) {
        return None;
    }
    let date = crate::economy::contract_date_only(end)?;
    let year = date.get(..4)?.parse::<u16>().ok()?;
    if !(1900..9998).contains(&year) || date.get(4..) != Some("-12-31") {
        return None;
    }
    crate::economy::rewrite_contract_date(end, &format!("{}-12-31", year + 1))
}
fn can_delay(d: &Value) -> Option<u16> {
    let y = records::decided_year(&d["retirement"])?;
    (clear_for_dates(d)
        && (1900..9998).contains(&y)
        && d["retirement"] == json!({"Decided":{"retire_after_year":y}}))
    .then_some(y)
}
fn annual(d: &Value, opts: Options) -> Option<Vec<Step>> {
    if !opts.enabled()
        || (opts.one_year && opts.extend)
        || !valid(d)
        || (opts.protect && d["age"].as_u64()? < 25)
    {
        return None;
    }
    let mut steps = Vec::new();
    if opts.has_term() {
        let end = plain(d)?;
        steps.push(Step::new(
            "contract.InContract.end_date",
            d["contract"]["InContract"]["end_date"].clone(),
            json!(end),
            5,
        ));
    }
    if opts.delay {
        let year = can_delay(d)?;
        steps.push(Step::new(
            "retirement.Decided.retire_after_year",
            json!(year),
            json!(year + 1),
            6,
        ));
    }
    Some(steps)
}
fn score(v: &Value, limit: i64) -> Option<i64> {
    v.as_i64().filter(|x| (0..=limit).contains(x))
}
// v0.8.0 training_setting.need_exp_table. Use the five-point bands as
// conservative exclusion thresholds, never as an instruction to level up.
const XP_BOUND: [i64; 20] = [
    125, 210, 375, 540, 710, 920, 1125, 1335, 1585, 1875, 2210, 2500, 2920, 3335, 3750, 4170, 4540,
    5000, 5375, 5835,
];
fn changes(a: &Value, b: &Value, o: Options) -> Vec<Step> {
    let mut out = vec![];
    let same_sets =
        a["season_statistics"] == b["season_statistics"] && a["season_statistics"].is_array();
    for &key in &records::PLAYER_STATS[..8] {
        let (Some(x), Some(y)) = (score(&a["stat"][key], 100), score(&b["stat"][key], 100)) else {
            continue;
        };
        if o.protect && b["age"].as_u64().is_some_and(|n| n >= 25) && y < x {
            out.push(Step::new(&format!("stat.{key}"), json!(y), json!(x), 4));
        }
        // A session bonus on a clean positive, same-level XP increment only.
        // Skip resets, signed debt, level changes, match activity and full ratings.
        if o.training && same_sets && x == y && x < 100 {
            let (Some(old), Some(new)) = (
                score(&a["training_exp"][key], 5835),
                score(&b["training_exp"][key], 5835),
            ) else {
                continue;
            };
            let gain = new - old;
            if (1..=1000).contains(&gain) && new + gain < XP_BOUND[x as usize / 5] {
                out.push(Step::new(
                    &format!("training_exp.{key}"),
                    json!(new),
                    json!(new + gain),
                    0,
                ));
            }
        }
    }
    if o.trait_gain {
        for id in ["0", "1", "2", "3"] {
            let (Some(x), Some(y)) = (
                a["trait_values"][id].as_i64(),
                b["trait_values"][id].as_i64(),
            ) else {
                continue;
            };
            let low = if id == "0" { -100 } else { 0 };
            if !(low..=100).contains(&x)
                || !(low..=100).contains(&y)
                || x * y < 0
                || y.abs() <= x.abs()
            {
                continue;
            }
            let next = (y + y - x).clamp(low, 100);
            if next != y {
                out.push(Step::new(
                    &format!("trait_values.{id}"),
                    json!(y),
                    json!(next),
                    1,
                ))
            }
        }
    }
    if o.mastery || o.decay {
        if let (Some(from), Some(to)) = (
            a["champion_proficiency"].as_object(),
            b["champion_proficiency"].as_object(),
        ) {
            for (k, cur) in to {
                if k.is_empty()
                    || k.len() > 80
                    || !k
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                {
                    continue;
                }
                let Some(old) = from.get(k) else { continue };
                let (Some(x), Some(y), Some(f)) = (
                    score(&old["value"], 1000),
                    score(&cur["value"], 1000),
                    score(&cur["floor"], 1000),
                ) else {
                    continue;
                };
                if old["floor"] != cur["floor"] || x < f || y < f {
                    continue;
                }
                let (next, slot) = if o.mastery && y > x {
                    ((y + y - x).min(1000), 2)
                } else if o.decay && y < x {
                    (x, 3)
                } else {
                    continue;
                };
                if y != next {
                    out.push(Step::new(
                        &format!("champion_proficiency.{k}.value"),
                        json!(y),
                        json!(next),
                        slot,
                    ))
                }
            }
        }
    }
    out
}
fn path(v: &mut Value, key: &str, old: &Value, new: &Value) -> Option<()> {
    let slot = key.split('.').try_fold(v, |s, k| s.get_mut(k))?;
    if slot != old {
        return None;
    }
    *slot = new.clone();
    Some(())
}
fn commit(
    ctx: &mut StableServerCtx<'_>,
    player: usize,
    doc: &Value,
    steps: &[Step],
) -> Result<Value, String> {
    let mut expected = doc.clone();
    if steps.len() > 300 || !club_exists(ctx, doc) || read(ctx, player).as_ref() != Some(doc) {
        return Err("stale_preview".into());
    }
    for s in steps {
        path(&mut expected, &s.key, &s.was, &s.now).ok_or("stale_preview")?;
    }
    let mut touched = 0;
    let mut accepted = true;
    for s in steps {
        touched += 1;
        if !ctx.record_set_json(K::Athlete, player, &s.key, &s.now.to_string()) {
            accepted = false;
            break;
        }
    }
    let current = read(ctx, player);
    if accepted && current.as_ref() == Some(&expected) && touched == steps.len() {
        return Ok(expected);
    }
    // Undo only our own observed writes. Never overwrite an unrelated third value.
    if let Some(mut cur) = current {
        for s in steps[..touched].iter().rev() {
            if path(&mut cur, &s.key, &s.now, &s.was).is_some() {
                ctx.record_set_json(K::Athlete, player, &s.key, &s.was.to_string());
            }
        }
    }
    if read(ctx, player).as_ref() == Some(doc) {
        Err("stale_preview".into())
    } else {
        Err("rollback_failed_restore_backup".into())
    }
}
fn field(ctx: &StableServerCtx<'_>, kind: K, id: usize, key: &str) -> Option<Value> {
    serde_json::from_str(&ctx.record_get_json(kind, id, key)?).ok()
}
fn ident(v: &Value) -> Option<usize> {
    v.as_u64()?.try_into().ok()
}
fn name(v: &Value) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect()
}
fn directory(ctx: &StableServerCtx<'_>, panel: &mut Panel) {
    for id in ctx.record_ids(K::League) {
        let Some(row) = field(ctx, K::League, id, "") else {
            continue;
        };
        if ident(&row["id"]) != Some(id) {
            continue;
        }
        panel.leagues.push(League {
            id,
            name: name(&row["name"]),
            region: ident(&row["region_id"]),
        })
    }
    for id in ctx.record_ids(K::Team) {
        if field(ctx, K::Team, id, "id").as_ref().and_then(ident) != Some(id) {
            continue;
        }
        let Some(label) = field(ctx, K::Team, id, "name") else {
            continue;
        };
        panel.teams.push(Team {
            id,
            name: name(&label),
            league: field(ctx, K::Team, id, "league_id")
                .as_ref()
                .and_then(ident),
        })
    }
    panel
        .teams
        .sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    for staff in ctx.record_ids(K::Staff) {
        let Some(player) = field(ctx, K::Staff, staff, "former_athlete_id")
            .as_ref()
            .and_then(ident)
        else {
            continue;
        };
        if field(ctx, K::Athlete, player, "became_staff_id")
            .as_ref()
            .and_then(ident)
            != Some(staff)
            || field(ctx, K::Athlete, player, "retirement") != Some(json!("Retired"))
            || field(ctx, K::Athlete, player, "id")
                .as_ref()
                .and_then(ident)
                != Some(player)
            || field(ctx, K::Staff, staff, "id").as_ref().and_then(ident) != Some(staff)
        {
            continue;
        }
        let Some(label) = field(ctx, K::Staff, staff, "name") else {
            continue;
        };
        panel.alumni.push(Alumni {
            player,
            staff,
            name: name(&label),
        })
    }
}
impl Engine {
    pub(super) fn expire_start(&mut self) {
        if self.ticket.as_ref().is_some_and(|t| t.chosen.is_some()) {
            self.ticket = None;
        }
    }

    pub(super) fn running(&self) -> bool {
        self.active.is_some()
    }
    pub(super) fn lock_after_failure(&mut self) {
        self.fail();
        self.receipt = None;
        self.blocked = true;
    }
    fn fail(&mut self) {
        self.active = None;
        self.previous = None;
        self.ticket = None;
        self.alert = true
    }
    fn remember(
        &mut self,
        id: usize,
        owner: Option<usize>,
        expected: Value,
        steps: Vec<Step>,
        initial: bool,
    ) {
        for s in &steps {
            self.counts[s.slot] = self.counts[s.slot].saturating_add(1)
        }
        self.receipt = Some(Receipt {
            player: id,
            owner,
            expected,
            steps,
            initial,
        })
    }
    pub(super) fn before(&mut self, ctx: &StableServerCtx<'_>) {
        self.previous = None;
        let Some(w) = &self.active else { return };
        let Some(d) = read(ctx, w.player) else {
            self.fail();
            return;
        };
        if !club_exists(ctx, &d)
            || !w.matches(&d)
            || d["age"] != w.age
            || w.retirement != d["retirement"]
        {
            self.fail();
            return;
        }
        self.previous = Some(d)
    }
    pub(super) fn after(&mut self, ctx: &mut StableServerCtx<'_>) -> Result<bool, String> {
        let Some(a) = self.previous.take() else {
            return Ok(false);
        };
        let Some(w) = &self.active else {
            return Ok(false);
        };
        let (id, owner, o) = (w.player, w.owner, w.settings);
        let Some(b) = read(ctx, id) else {
            self.fail();
            return Ok(false);
        };
        if !club_exists(ctx, &b)
            || !w.matches(&b)
            || a["retirement"] != b["retirement"]
            || !(b["age"] == w.age || b["age"] == w.age + 1)
        {
            self.fail();
            return Ok(false);
        }
        let mut steps = changes(&a, &b, o);
        if b["age"] != w.age && o.extend {
            let Some(mut extra) = annual(&b, o) else {
                self.fail();
                return Ok(false);
            };
            steps.append(&mut extra)
        }
        if let Some(w) = self.active.as_mut() {
            w.age = b["age"].as_u64().unwrap_or_default()
        }
        if steps.is_empty() {
            return Ok(false);
        }
        match commit(ctx, id, &b, &steps) {
            Ok(result) => {
                if let Some(w) = self.active.as_mut() {
                    w.contract = result["contract"].clone()
                }
                self.remember(id, owner, result, steps, false);
                self.ticket = None;
                Ok(true)
            }
            Err(e) => {
                if e == "rollback_failed_restore_backup" {
                    self.lock_after_failure()
                } else {
                    self.fail()
                }
                Err(e)
            }
        }
    }
    fn preview_steps(&self, id: usize, doc: &Value, opts: Options) -> Option<Vec<Step>> {
        if (opts.has_term() && self.extended.contains(&id))
            || (opts.delay && self.postponed.contains(&id))
        {
            return None;
        }
        annual(doc, opts)
    }
    fn run(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        id: usize,
        owner: Option<usize>,
        cmd: Command,
    ) -> Result<Panel, String> {
        let mut selected = None;
        if self.serial == 0 {
            // A different server or career must not reuse previous review IDs.
            let mut bytes = [0u8; 8];
            getrandom::fill(&mut bytes).map_err(|_| "editor_unavailable")?;
            self.serial = u64::from_le_bytes(bytes) >> 1;
        }
        if !matches!(cmd, Command::Read) {
            if self.blocked {
                return Err("rollback_failed_restore_backup".into());
            }
            let Some(t) = self.ticket.take() else {
                return Err("stale_preview".into());
            };
            let serial = match cmd {
                Command::Start(v) | Command::Stop(v) | Command::Review(v, _) | Command::Undo(v) => {
                    v
                }
                Command::Read => 0,
            };
            if t.player != id || t.owner != owner || serial != self.serial {
                return Err("stale_preview".into());
            }
            if matches!(cmd, Command::Stop(_)) {
                if self.active.as_ref().is_none_or(|w| w.owner != owner) {
                    return Err("stale_preview".into());
                }
                self.active = None;
                self.previous = None;
            } else {
                let d = read(ctx, id).ok_or("record_unavailable")?;
                if d != t.doc || !club_exists(ctx, &d) || self.active.is_some() {
                    return Err("stale_preview".into());
                }
                match cmd {
                    Command::Review(_, o) => {
                        self.preview_steps(id, &d, o).ok_or("stale_preview")?;
                        selected = Some(o)
                    }
                    Command::Start(_) => {
                        let opts = t.chosen.ok_or("stale_preview")?;
                        let steps = self.preview_steps(id, &d, opts).ok_or("stale_preview")?;
                        let expected = if !steps.is_empty() {
                            commit(ctx, id, &d, &steps)?
                        } else {
                            d
                        };
                        self.counts = [0; 7];
                        self.receipt = None;
                        self.alert = false;
                        if !steps.is_empty() {
                            if opts.has_term() {
                                self.extended.insert(id);
                            }
                            if opts.delay {
                                self.postponed.insert(id);
                            }
                            self.remember(id, owner, expected.clone(), steps, true)
                        }
                        if opts.needs_watch() {
                            self.active = Some(Watch {
                                player: id,
                                owner,
                                name: expected["name"].as_str().unwrap_or_default().into(),
                                contract: expected["contract"].clone(),
                                retirement: expected["retirement"].clone(),
                                history: expected["past_contracts"].clone(),
                                age: expected["age"].as_u64().unwrap_or_default(),
                                settings: opts,
                            })
                        }
                    }
                    Command::Undo(_) => {
                        let r = self
                            .receipt
                            .as_ref()
                            .filter(|r| r.player == id && r.owner == owner && r.expected == d)
                            .ok_or("stale_preview")?;
                        let inverse: Vec<_> = r.steps.iter().rev().map(Step::reversed).collect();
                        commit(ctx, id, &d, &inverse)?;
                        if r.initial {
                            if r.steps.iter().any(|s| s.slot == 5) {
                                self.extended.remove(&id);
                            }
                            if r.steps.iter().any(|s| s.slot == 6) {
                                self.postponed.remove(&id);
                            }
                        }
                        self.receipt = None;
                        self.counts = [0; 7];
                        self.alert = false
                    }
                    _ => return Err("stale_preview".into()),
                }
            }
        }
        let doc = read(ctx, id).ok_or("record_unavailable")?;
        self.serial = self.serial.checked_add(1).ok_or("editor_unavailable")?;
        let mut panel = Panel {
            player: id,
            name: name(&doc["name"]),
            team: ident(&doc["contract"]["InContract"]["team_id"]),
            ticket: self.serial,
            ambush: score(&doc["trait_values"]["4"], 100).map(|n| n as u8),
            age: score(&doc["age"], 100).map(|n| n as u8),
            until: doc["contract"]["InContract"]["end_date"]
                .as_str()
                .map(str::to_owned),
            later: plain(&doc).filter(|_| !self.extended.contains(&id)),
            decision: records::decided_year(&doc["retirement"]),
            uncertain_dates: valid(&doc) && uncertain_dates(&doc),
            delay_available: can_delay(&doc).is_some() && !self.postponed.contains(&id),
            available: valid(&doc) && club_exists(ctx, &doc) && !self.blocked,
            blocked: self.blocked,
            reviewed: selected,
            counts: self.counts,
            alert: self.alert,
            ..Panel::default()
        };
        if let Some(w) = &self.active {
            panel.running = Some((w.player, w.name.clone(), w.settings))
        }
        if let Some(r) = self
            .receipt
            .as_ref()
            .filter(|r| r.player == id && r.owner == owner)
        {
            panel.undo = panel.available && r.expected == doc && self.active.is_none();
            panel.last = r
                .steps
                .iter()
                .map(|s| {
                    (
                        s.key.clone(),
                        s.was
                            .as_str()
                            .unwrap_or_default()
                            .get(..10)
                            .map_or_else(|| s.was.to_string(), str::to_owned),
                        s.now
                            .as_str()
                            .unwrap_or_default()
                            .get(..10)
                            .map_or_else(|| s.now.to_string(), str::to_owned),
                    )
                })
                .collect();
        }
        directory(ctx, &mut panel);
        self.ticket = Some(Ticket {
            player: id,
            owner,
            doc,
            chosen: selected,
        });
        Ok(panel)
    }
}
impl Watch {
    fn matches(&self, d: &Value) -> bool {
        valid(d)
            && d["name"] == self.name
            && d["contract"] == self.contract
            && d["past_contracts"] == self.history
    }
}
impl EditorState {
    pub(super) fn support(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        id: usize,
        owner: Option<usize>,
        cmd: Command,
    ) -> Result<Response, String> {
        let changes = matches!(cmd, Command::Start(_) | Command::Undo(_));
        let panel = self.assist.run(ctx, id, owner, cmd)?;
        if changes {
            self.clear_browse();
            self.preview = None
        }
        Ok(Response::Support(Box::new(panel)))
    }
}
