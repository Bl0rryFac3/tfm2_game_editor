//! Staged edits to the official New Game play-option document.
use std::sync::{Arc, Mutex};

use mod_api_stable::{SceneKindV1, StableClient};
use serde_json::Value;

use crate::client::{button, game_locale, label};
use crate::i18n::Locale;

const ROOT: &str = "new_game.tfm2_game_editor_new_game";
const LAUNCH: &str = "new_game.tfm2_game_editor_new_game.launch";
const OVERLAY: &str = "new_game.tfm2_game_editor_new_game.overlay";
const PANEL: &str = "new_game.tfm2_game_editor_new_game.overlay.panel";

#[derive(Clone, Copy)]
enum Choice {
    Variant(&'static str, &'static str),
    Switch(bool),
    Seconds(u64),
}

impl Choice {
    fn value(self) -> Value {
        match self {
            Self::Variant(value, _) => Value::from(value),
            Self::Switch(on) => Value::from(on),
            Self::Seconds(seconds) => Value::from(seconds),
        }
    }

    fn label(self, locale: Locale) -> String {
        match self {
            Self::Variant(_, key) => locale.text(key).to_owned(),
            Self::Switch(on) => locale
                .text(if on { "enabled" } else { "disabled" })
                .to_owned(),
            Self::Seconds(seconds) => format!("{seconds} s"),
        }
    }

    fn matches(self, value: &Value) -> bool {
        match self {
            Self::Variant(choice, _) => value.as_str() == Some(choice),
            Self::Switch(on) => value.as_bool() == Some(on),
            Self::Seconds(seconds) => value.as_u64() == Some(seconds),
        }
    }
}

struct Rule {
    field: &'static str,
    label: &'static str,
    choices: &'static [Choice],
}

impl Rule {
    fn known(&self, value: &Value) -> Option<usize> {
        self.choices.iter().position(|choice| choice.matches(value))
    }
}

const ELIMINATION: &[Choice] = &[
    Choice::Variant("DoubleElimination", "rules_double_elimination"),
    Choice::Variant("Tournament", "rules_single_elimination"),
];
const TOGGLE: &[Choice] = &[Choice::Switch(false), Choice::Switch(true)];

// The v0.7.4 GamePlayOption schema and its native option labels identify these
// fields. Older or unknown values stay unavailable until the schema is known.
const RULES: &[Rule] = &[
    Rule {
        field: "league_rule",
        label: "rules_league",
        choices: ELIMINATION,
    },
    Rule {
        field: "cup_rule",
        label: "rules_cup",
        choices: ELIMINATION,
    },
    Rule {
        field: "group_stage_format",
        label: "rules_groups",
        choices: &[
            Choice::Variant("LeagueGroup", "rules_round_robin"),
            Choice::Variant("Swiss", "rules_swiss"),
        ],
    },
    Rule {
        field: "banpick_style",
        label: "rules_draft",
        choices: &[
            Choice::Variant("Classic", "rules_classic"),
            Choice::Variant("Fearless", "rules_fearless"),
            Choice::Variant("FearlessHard", "rules_fearless_hard"),
        ],
    },
    Rule {
        field: "banpick_time_limit",
        label: "rules_timer",
        choices: &[
            Choice::Seconds(10),
            Choice::Seconds(20),
            Choice::Seconds(30),
            Choice::Seconds(40),
            Choice::Seconds(50),
            Choice::Seconds(60),
        ],
    },
    Rule {
        field: "show_banpick_showcase",
        label: "rules_showcase",
        choices: TOGGLE,
    },
    // Only documented enum values observed in the native creation schema.
    // A custom pool owns another list. Never silently change it or its mode.
    Rule {
        field: "champion_pool",
        label: "p_champs",
        choices: &[
            Choice::Variant("Classic", "rules_classic"),
            Choice::Variant("Random", "p_random"),
            Choice::Variant("RandomEven", "p_even"),
        ],
    },
    Rule {
        field: "patch_period",
        label: "p_period",
        choices: &[
            Choice::Variant("Normal", "p_normal"),
            Choice::Variant("Rare", "p_rare"),
            Choice::Variant("Frequent", "p_freq"),
        ],
    },
    Rule {
        field: "patch_intensity_setting",
        label: "p_strength",
        choices: &[
            Choice::Variant("Normal", "p_normal"),
            Choice::Variant("Weak", "p_light"),
            Choice::Variant("Strong", "p_heavy"),
        ],
    },
    Rule {
        field: "condense_competition_matchdays",
        label: "rules_condense",
        choices: TOGGLE,
    },
];

#[derive(Clone, Copy)]
enum Action {
    Open,
    Close,
    Reset,
    Apply,
    Undo,
    Cycle(usize),
}

#[derive(Default)]
pub(crate) struct NewGameRules {
    state: Mutex<State>,
    event: Arc<Mutex<Option<Action>>>,
}

#[derive(Default)]
struct State {
    mount_attempted: bool,
    open: bool,
    original: Value,
    draft: Value,
    undo: Vec<Change>,
    status: &'static str,
}

#[derive(Clone)]
struct Change {
    rule: &'static Rule,
    before: usize,
    after: usize,
}

impl Change {
    fn reverse(mut self) -> Self {
        std::mem::swap(&mut self.before, &mut self.after);
        self
    }
}

fn can_launch(open: bool, role: Option<bool>, roster: Option<bool>) -> bool {
    !open && role == Some(false) && roster == Some(true)
}
impl NewGameRules {
    pub(crate) fn update(&self, ctx: &mut StableClient<'_>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if ctx.scene_kind() != Some(SceneKindV1::NewGame) {
            if state.mount_attempted {
                *state = State::default();
                if let Ok(mut event) = self.event.lock() {
                    *event = None;
                }
            }
            return;
        }
        if !state.mount_attempted && ctx.ui_exists("new_game") {
            state.mount_attempted = true;
            self.mount(ctx);
        }

        // A native roster hover card can intercept clicks even through a
        // full-screen shade. Only take ownership of a visible roster, then
        // restore it on Close. Do not cover the native role chooser.
        let role = ctx.ui_visible("new_game.role_select");
        if state.open && role != Some(false) {
            ctx.ui_set_visible(OVERLAY, false);
            state.open = false;
            state.undo.clear();
        }
        let show = can_launch(state.open, role, ctx.ui_visible("new_game.mid"));
        if ctx.ui_visible(LAUNCH) != Some(show) {
            ctx.ui_set_visible(LAUNCH, show);
        }
        let Some(action) = self.event.lock().ok().and_then(|mut event| event.take()) else {
            return;
        };
        let locale = game_locale(ctx);
        match action {
            Action::Open => {
                if !show || !ctx.ui_set_visible("new_game.mid", false) {
                    return;
                }
                if !ctx.ui_set_visible(OVERLAY, true) {
                    ctx.ui_set_visible("new_game.mid", true);
                    return;
                }
                state.open = true;
                ctx.ui_set_visible(LAUNCH, false);
                state.read(ctx, "rules_hint");
            }
            Action::Close if state.open => {
                ctx.ui_set_visible("new_game.mid", true);
                state.open = false;
                ctx.ui_set_visible(OVERLAY, false);
            }
            Action::Cycle(id) if state.open => {
                let rule = &RULES[id];
                if let Some(current) = state.draft.get(rule.field).and_then(|v| rule.known(v)) {
                    state.draft[rule.field] =
                        rule.choices[(current + 1) % rule.choices.len()].value();
                }
                state.status = "rules_hint";
            }
            Action::Reset if state.open => state.read(ctx, "rules_hint"),
            Action::Apply if state.open => {
                let changes = changes(&state.original, &state.draft);
                match write_options(ctx, &changes) {
                    Ok(()) => {
                        state.undo = changes.into_iter().map(Change::reverse).collect();
                        state.read(ctx, "rules_applied");
                    }
                    Err(status) => state.read(ctx, status),
                }
            }
            Action::Undo if state.open => {
                let outcome = write_options(ctx, &state.undo);
                if outcome.is_ok() || outcome == Err("rules_changed") {
                    state.undo.clear();
                }
                state.read(ctx, outcome.err().unwrap_or("rules_restored"));
            }
            _ => return,
        }
        if state.open {
            state.draw(ctx, locale);
        }
    }

    fn mount(&self, ctx: &mut StableClient<'_>) {
        if !ctx.ui_spawn_source("new_game", &layout()) {
            return;
        }
        let mut events = vec![
            (LAUNCH.to_owned(), Action::Open),
            (format!("{PANEL}.close"), Action::Close),
            (format!("{PANEL}.reset"), Action::Reset),
            (format!("{PANEL}.apply"), Action::Apply),
            (format!("{PANEL}.undo"), Action::Undo),
        ];
        events.extend((0..RULES.len()).map(|id| (format!("{PANEL}.rule{id}"), Action::Cycle(id))));
        for (path, action) in events {
            let event = Arc::clone(&self.event);
            if !ctx.ui_register_click(&path, "", move |_| {
                if let Ok(mut event) = event.lock() {
                    *event = Some(action);
                }
            }) {
                ctx.ui_remove_node(ROOT);
                return;
            }
        }
        let locale = game_locale(ctx);
        ctx.ui_set_text(&format!("{LAUNCH}.caption"), locale.text("rules_title"));
    }
}

impl State {
    fn read(&mut self, ctx: &StableClient<'_>, status: &'static str) {
        self.original = read_options(ctx).unwrap_or_default();
        self.draft = self.original.clone();
        self.status = if self.original.is_object() {
            status
        } else {
            "rules_unavailable"
        };
    }

    fn draw(&self, ctx: &mut StableClient<'_>, locale: Locale) {
        let t = |key| locale.text(key);
        ctx.ui_set_text(&format!("{PANEL}.title"), t("rules_title"));
        ctx.ui_set_text(&format!("{PANEL}.hint"), t(self.status));
        for (name, key) in [
            ("close", "close"),
            ("reset", "rules_reset"),
            ("undo", "rules_undo"),
            ("apply", "apply"),
        ] {
            ctx.ui_set_text(&format!("{PANEL}.{name}.caption"), t(key));
        }
        let mut changed = false;
        for (id, rule) in RULES.iter().enumerate() {
            let row = format!("{PANEL}.rule{id}");
            let label = format!("{PANEL}.label{id}");
            let choice = self.draft.get(rule.field).and_then(|v| rule.known(v));
            ctx.ui_set_text(&label, t(rule.label));
            ctx.ui_set_visible(&row, choice.is_some());
            ctx.ui_set_visible(&label, true);
            if choice.is_none() {
                ctx.ui_set_text(&label, &format!("{}   ·   —", t(rule.label)));
            }
            if let Some(choice) = choice {
                let after = rule.choices[choice].label(locale);
                let before = self.original.get(rule.field).and_then(|v| rule.known(v));
                let caption = if let Some(before) = before.filter(|&old| old != choice) {
                    changed = true;
                    format!("{} → {after}", rule.choices[before].label(locale))
                } else {
                    after
                };
                ctx.ui_set_text(&format!("{row}.caption"), &caption);
            }
        }
        ctx.ui_set_visible(&format!("{PANEL}.reset"), changed);
        ctx.ui_set_visible(&format!("{PANEL}.apply"), changed);
        ctx.ui_set_visible(&format!("{PANEL}.undo"), !changed && !self.undo.is_empty());
    }
}

fn read_options(ctx: &StableClient<'_>) -> Option<Value> {
    serde_json::from_str::<Value>(&ctx.new_game_option_get_json("")?)
        .ok()
        .filter(Value::is_object)
}

fn changes(before: &Value, after: &Value) -> Vec<Change> {
    RULES
        .iter()
        .filter_map(|rule| {
            let from = rule.known(before.get(rule.field)?)?;
            let to = rule.known(after.get(rule.field)?)?;
            (from != to).then_some(Change {
                rule,
                before: from,
                after: to,
            })
        })
        .collect()
}

fn prepared_document(mut live: Value, changes: &[Change]) -> Result<Value, &'static str> {
    for change in changes {
        let now = live
            .get(change.rule.field)
            .and_then(|v| change.rule.known(v));
        if now != Some(change.before) {
            return Err("rules_changed");
        }
        live[change.rule.field] = change.rule.choices[change.after].value();
    }
    Ok(live)
}

fn write_options(ctx: &mut StableClient<'_>, changes: &[Change]) -> Result<(), &'static str> {
    if changes.is_empty() {
        return Ok(());
    }
    let live = read_options(ctx).ok_or("rules_unavailable")?;
    let proposed = prepared_document(live, changes)?;
    if !ctx.new_game_option_set_json("", &proposed.to_string()) {
        return Err("rules_rejected");
    }
    let actual = read_options(ctx).ok_or("rules_rejected")?;
    if changes
        .iter()
        .any(|change| actual.get(change.rule.field) != proposed.get(change.rule.field))
    {
        return Err("rules_rejected");
    }
    Ok(())
}

fn layout() -> String {
    let mut source = String::from("tfm2_game_editor_new_game:empty { width: 100%; height: 100%;");
    button(&mut source, "launch", (865, 56, 262, 42), true);
    source.push_str(
        r##"
#overlay:empty {
    width: 100%; height: 100%; visible: false;
    #shade:color_icon_button { width: 100%; height: 100%; btn: { color: #090c16ba; } }
    #panel:color {
        width: 790px; height: 690px; anchor_x: 0.5; anchor_y: 0.5; pivot_x: 0.5; pivot_y: 0.5;
        color: #161d2aff; rounding: Uniform { rounding: 18; }
"##,
    );
    label(
        &mut source,
        "title",
        (28, 17, 570, 38),
        25,
        "#ecf2f8ff",
        false,
    );
    label(
        &mut source,
        "hint",
        (28, 58, 734, 52),
        17,
        "#b0c1d1ff",
        false,
    );
    for (id, _) in RULES.iter().enumerate() {
        let y = 119 + id * 49;
        label(
            &mut source,
            &format!("label{id}"),
            (30, y, 358, 40),
            17,
            "#ecf2f8ff",
            false,
        );
        button(&mut source, &format!("rule{id}"), (394, y, 366, 40), false);
    }
    button(&mut source, "close", (653, 19, 108, 33), false);
    button(&mut source, "reset", (28, 631, 230, 35), false);
    button(&mut source, "undo", (28, 631, 230, 35), false);
    button(&mut source, "apply", (606, 631, 155, 35), true);
    source.push_str("} } }");
    source
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn applies_only_changed_known_fields_and_leaves_unrelated_options() {
        let original =
            json!({"league_rule": "Tournament", "banpick_style": "Unknown", "manager_name": "A"});
        let draft = json!({"league_rule": "DoubleElimination", "banpick_style": "Fearless", "manager_name": "B"});
        let edits = changes(&original, &draft);
        let concurrent = json!({"league_rule": "Tournament", "banpick_style": "Unknown", "manager_name": "C", "custom": true});
        let written = prepared_document(concurrent.clone(), &edits).unwrap();
        assert_eq!(
            written,
            json!({"league_rule": "DoubleElimination", "banpick_style": "Unknown", "manager_name": "C", "custom": true})
        );
        let undo = edits.into_iter().map(Change::reverse).collect::<Vec<_>>();
        assert_eq!(prepared_document(written, &undo), Ok(concurrent));
    }

    #[test]
    fn rejects_apply_or_undo_when_a_covered_field_has_changed() {
        let original = json!({"show_banpick_showcase": true, "banpick_time_limit": 30});
        let draft = json!({"show_banpick_showcase": false, "banpick_time_limit": 20});
        let edits = changes(&original, &draft);
        assert_eq!(
            prepared_document(
                json!({"show_banpick_showcase": true, "banpick_time_limit": 50}),
                &edits
            ),
            Err("rules_changed")
        );
        let undo = edits.into_iter().map(Change::reverse).collect::<Vec<_>>();
        assert_eq!(
            prepared_document(
                json!({"show_banpick_showcase": false, "banpick_time_limit": 60}),
                &undo
            ),
            Err("rules_changed")
        );
    }
}

#[test]
fn launcher_only_owns_a_visible_roster_after_role_selection() {
    for role in [Some(true), Some(false), None] {
        for roster in [Some(true), Some(false), None] {
            assert!(!can_launch(true, role, roster));
            assert_eq!(
                can_launch(false, role, roster),
                matches!((role, roster), (Some(false), Some(true)))
            );
        }
    }
}
#[cfg(test)]
#[test]
fn creation_options_are_known_only_and_reverse_as_a_batch() {
    let a = serde_json::json!({"champion_pool":"Classic","patch_period":"Normal","patch_intensity_setting":"Normal","custom_champions":["x"]});
    let b = serde_json::json!({"champion_pool":"RandomEven","patch_period":"Frequent","patch_intensity_setting":"Strong","custom_champions":["x"]});
    let edits = changes(&a, &b);
    assert_eq!(edits.len(), 3);
    assert_eq!(prepared_document(a.clone(), &edits).unwrap(), b);
    let mut custom = a.clone();
    custom["champion_pool"] = "Custom".into();
    assert_eq!(changes(&custom, &b).len(), 2);
    assert!(prepared_document(custom, &edits).is_err());
    let reverse = edits.into_iter().map(Change::reverse).collect::<Vec<_>>();
    assert_eq!(prepared_document(b, &reverse).unwrap(), a);
}
