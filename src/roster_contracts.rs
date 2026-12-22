//! Design A contracts. The original agreement stays immutable throughout review.
use super::*;
use crate::{
    economy,
    protocol::{Edit, Field, RecordKind, Request},
    records,
};
use serde_json::Value;

const WAGE: &str = records::WAGE_KEY;
const COST: &str = "contract.transfer_fee";
const START: &str = "contract.start_date";
const END: &str = "contract.end_date";
const STATUS: &str = "contract.squad_status";
use crate::economy::{LEAGUE, RANK};
use crate::fixtures::{self, Game, AMOUNT, ID};
const TERMS: [&str; 11] = [
    WAGE,
    START,
    END,
    COST,
    STATUS,
    "contract.pog_bonus",
    LEAGUE,
    RANK,
    "contract.match_bonus",
    "contract.win_bonus",
    ID,
];
fn fixture_label(g: &Game) -> String {
    format!(
        "#{}   {}   #{} vs #{}",
        g.id,
        g.date.get(..10).unwrap_or("—"),
        g.home,
        g.away
    )
}
fn typed(v: &Value) -> String {
    if v.is_null() {
        String::new()
    } else {
        text(v)
    }
}
fn shown(l: Locale, k: &str, v: &Value) -> String {
    if k == STATUS && v.is_string() {
        l.text(&format!("contract_role_{}", text(v).to_lowercase()))
            .into()
    } else {
        display(l, v)
    }
}

pub(super) fn text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return economy::contract_date_only(s).unwrap_or(s).to_owned();
    }
    if v.is_null() {
        return "—".into();
    }
    if v.is_f64() {
        return v.as_f64().unwrap().to_string();
    }
    v.to_string()
}

// Group whole units for readability. Keep every fractional digit in review
// and leave the native editing string in ungrouped decimal form.
pub(super) fn display(l: Locale, v: &Value) -> String {
    let raw = text(v);
    if !v.is_number() {
        return raw;
    }
    let (i, f) = raw.split_once('.').unwrap_or((&raw, ""));
    let Ok(whole) = i.parse::<i64>() else {
        return raw;
    };
    let mut out = l.format_integer(whole);
    if i == "-0" && !f.is_empty() {
        out.insert(0, '-')
    }
    if !f.is_empty() {
        out.push(if l == Locale::Vietnamese { ',' } else { '.' });
        out.push_str(f);
    }
    out
}

fn field<'a>(s: &'a Snapshot, key: &str) -> Option<&'a Field> {
    s.fields
        .iter()
        .find(|f| f.editable && f.section == Section::Contracts && f.key == key)
}

fn label(l: Locale, k: &str) -> String {
    if k == COST {
        l.text("ct_stored").to_owned()
    } else {
        l.text(&format!("field.{k}")).to_owned()
    }
}

// Avoid silent rounding to a different amount. Plain, nonnegative decimal
// notation only. Allow harmless leading/trailing zeros.
pub(super) fn money(raw: &str) -> Option<f64> {
    if raw.len() > 32 || !raw.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    let v = raw.parse::<f64>().ok()?;
    if !(0.0..=economy::MAX_MONEY as f64).contains(&v) {
        return None;
    }
    let (i, f) = raw.split_once('.').unwrap_or((raw, ""));
    if i.is_empty() || raw.ends_with('.') {
        return None;
    }
    let i = i.trim_start_matches('0');
    let f = f.trim_end_matches('0');
    let mut canonical = if i.is_empty() {
        "0".to_string()
    } else {
        i.to_string()
    };
    if !f.is_empty() {
        canonical.push('.');
        canonical.push_str(f);
    }
    (v.to_string() == canonical).then_some(v)
}
pub(super) struct Terms {
    selected: usize,
    raw: [String; 11],
    games: Vec<Game>,
    extra: bool,
    pub(super) token: Option<u64>,
}
impl Terms {
    fn new(s: &Snapshot) -> Option<Self> {
        Self::group(s, false)
    }
    fn group(s: &Snapshot, extra: bool) -> Option<Self> {
        let selected =
            (if extra { 4..10 } else { 0..4 }).find(|i| field(s, TERMS[*i]).is_some())?;
        Some(Self {
            selected,
            extra,
            games: Vec::new(),
            raw: TERMS.map(|key| field(s, key).map(|f| typed(&f.value)).unwrap_or_default()),
            token: None,
        })
    }
    pub(super) fn entry(&self) -> Option<String> {
        (self.token.is_none() && !matches!(TERMS[self.selected], STATUS | ID))
            .then(|| self.raw[self.selected].clone())
    }
    pub(super) fn type_text(&mut self, s: String) -> bool {
        if self.token.is_some()
            || matches!(TERMS[self.selected], STATUS | ID)
            || self.raw[self.selected] == s
        {
            return false;
        }
        self.raw[self.selected] = s;
        true
    }
    fn projected(&self, s: &Snapshot, i: usize) -> Option<Edit> {
        let key = TERMS[i];
        let f = field(s, key)?;
        let raw = self.raw[i].trim();
        let after = if key == RANK && self.raw[6].trim().is_empty() {
            Value::Null
        } else if key == RANK && raw.is_empty() && f.value.is_null() {
            Value::from(1)
        } else if key == ID && self.raw[8].trim().is_empty() && !f.value.is_null() {
            Value::Null
        } else if raw == typed(&f.value) {
            f.value.clone()
        } else if self.extra && !matches!(key, STATUS | RANK | ID) {
            if raw.is_empty() {
                Value::Null
            } else {
                Value::from(money(raw)?)
            }
        } else {
            if matches!(key, WAGE | COST) {
                money(raw)?;
            } else if !self.extra && raw.len() != 10 {
                return None;
            }
            super::super::parse_value(f, raw)?
        };
        let mut e = Edit {
            kind: RecordKind::Athlete,
            id: s.id,
            key: key.into(),
            before: f.value.clone(),
            after,
        };
        e.after = records::preview_value(f, &e).ok()?;
        Some(e)
    }
    fn selected_game(&self) -> Option<&Game> {
        let id = self.raw[10].parse::<usize>().ok()?;
        self.games.iter().find(|g| g.id == id)
    }
    fn target(&self, edits: &[Edit]) -> Option<&Game> {
        if !fixtures::touched(edits) || self.raw[8].trim().is_empty() {
            None
        } else {
            self.selected_game()
        }
    }
    fn edits(&self, s: &Snapshot) -> Result<Vec<Edit>, &'static str> {
        let mut changes = Vec::new();
        let mut signed = s.agreement["InContract"].clone();
        let mut dates = false;
        for (i, k) in TERMS.iter().enumerate() {
            if (i >= 4) != self.extra || field(s, k).is_none() {
                continue;
            }
            let e = self.projected(s, i).ok_or("invalid_edit_value")?;
            if e.before != e.after {
                if matches!(*k, START | END) {
                    dates = true;
                }
                if matches!(*k, WAGE | COST) {
                    crate::contract_wire::encode(&e.before).map_err(|_| "ct_precision")?;
                    crate::contract_wire::encode(&e.after).map_err(|_| "ct_precision")?;
                }
                if let Some(clause) = economy::BonusClause::for_key(k) {
                    clause.rewrite(
                        signed["incentives"]
                            .as_array_mut()
                            .ok_or("unsupported_contract_bonus")?,
                        &e.after,
                    )?;
                } else if *k != STATUS {
                    signed[k.trim_start_matches("contract.")] = e.after.clone();
                }
                changes.push(e);
            }
        }
        if self.extra && self.raw[6].trim().is_empty() && !self.raw[7].trim().is_empty()
            && field(s, RANK).is_some_and(|f| f.value.is_null()) {
            return Err("invalid_edit_value");
        }
        fixtures::validate(&s.agreement, &changes, self.target(&changes))?;
        if dates
            && signed["start_date"]
                .as_str()
                .zip(signed["end_date"].as_str())
                .and_then(|(a, b)| economy::contract_dates_in_order(a, b))
                != Some(true)
        {
            return Err("contract_end_before_start");
        }
        if changes.len() > 1 && changes.iter().any(|e| e.key == STATUS) {
            return Err("mk_separate");
        }
        if changes.len() > 1
            || changes
                .iter()
                .any(|e| economy::BonusClause::for_key(&e.key).is_some())
        {
            crate::contract_wire::encode(&s.agreement).map_err(|_| "ct_precision")?;
            crate::contract_wire::encode(&signed).map_err(|_| "ct_precision")?;
        }
        Ok(changes)
    }
    pub(super) fn request(&self, s: &Snapshot) -> Option<Request> {
        let edits = self.edits(s).ok()?;
        if self.token.is_some() || edits.is_empty() {
            return None;
        }
        if self.extra {
            return Some(Request::RosterClauses {
                fixture: self.target(&edits).cloned(),
                player: s.id,
                club: s.team_id?,
                agreement: s.agreement.clone(),
                edits,
            });
        }
        Some(Request::RosterDraft {
            player: s.id,
            club: s.team_id,
            agreement: s.agreement.clone(),
            edits,
            floors: vec![],
        })
    }
}
impl View {
    pub(in crate::client) fn fixture_request(&self) -> Option<usize> {
        let t = self.terms.as_ref()?;
        (t.extra && t.token.is_none()).then_some(self.data.as_ref()?.id)
    }
    pub(in crate::client) fn set_fixtures(&mut self, player: usize, games: Vec<Game>) -> bool {
        if self.fixture_request() != Some(player) {
            return false;
        }
        if let Some(t) = &mut self.terms {
            t.games = games;
            return true;
        }
        false
    }
    pub(super) fn term_input(&mut self, input: Input) {
        let Some(s) = &self.data else { return };
        if s.contract_notice.is_some() {
            if input == Input::Clauses {
                self.protected_clauses = !self.protected_clauses;
            }
            return;
        }
        let Some(t) = &mut self.terms else {
            if matches!(input, Input::Terms | Input::Clauses) {
                self.terms = Terms::group(s, input == Input::Clauses);
                self.notice = None;
            }
            return;
        };
        match input {
            Input::CancelReview => t.token = None,
            _ if t.token.is_some() => {}
            Input::Discard => self.terms = None,
            Input::Restore => {
                if let Some(f) = field(s, TERMS[t.selected]) {
                    t.raw[t.selected] = typed(&f.value)
                }
            }
            Input::CycleFixture(next) if TERMS[t.selected] == ID && !t.games.is_empty() => {
                let n = t.games.len();
                let i = t.games.iter().position(|g| g.id.to_string() == t.raw[10]);
                let index = if next {
                    i.map_or(0, |i| (i + 1) % n)
                } else {
                    i.map_or(n - 1, |i| (i + n - 1) % n)
                };
                t.raw[10] = t.games[index].id.to_string();
            }
            Input::NextRole if TERMS[t.selected] == STATUS => {
                let roles = economy::SQUAD_STATUSES;
                if let Some(i) = roles.iter().position(|&r| r == t.raw[t.selected]) {
                    t.raw[t.selected] = roles[(i + 1) % roles.len()].into()
                }
            }
            Input::Select(i)
                if i < TERMS.len() && (i >= 4) == t.extra && field(s, TERMS[i]).is_some() =>
            {
                t.selected = i
            }
            _ => {}
        }
    }
    pub(super) fn contract_header(&self, u: &mut Ui, l: Locale, p: &Member) {
        let reviewing = self.terms.as_ref().is_some_and(|t| t.token.is_some());
        u.left(
            264,
            14,
            410,
            48,
            24,
            TEXT,
            l.text(if reviewing {
                "review_changes"
            } else {
                "ct_edit"
            }),
        );
        u.left(696, 17, 337, 41, 21, MINT, super::super::short(&p.name, 16));
        if reviewing {
            u.button(
                1461,
                17,
                392,
                41,
                l.text("rv_resume"),
                false,
                Input::CancelReview,
            )
        } else {
            u.button(
                1461,
                17,
                392,
                41,
                l.text("rv_discard"),
                false,
                Input::Discard,
            )
        }
    }

    pub(super) fn contract_panel(&self, u: &mut Ui, l: Locale, s: &Snapshot) {
        let signed = &s.agreement["InContract"];
        let draft = self.terms.as_ref();
        let reviewing = draft.is_some_and(|t| t.token.is_some());
        u.panel(260, 328, 962, 690);
        let extra = if s.contract_notice.is_some() {
            self.protected_clauses
        } else {
            draft.is_some_and(|t| t.extra)
        };
        u.left(
            296,
            355,
            510,
            49,
            29,
            TEXT,
            l.text(if extra { "mk_clauses" } else { "contracts" }),
        );
        if draft.is_none() {
            if Terms::group(s, true).is_some() {
                u.button(
                    665,
                    350,
                    268,
                    55,
                    l.text(if extra { "contracts" } else { "mk_clauses" }),
                    false,
                    Input::Clauses,
                )
            }
            u.button(
                945,
                350,
                250,
                55,
                l.text("economy"),
                false,
                Input::Market(market::Cmd::Open(false)),
            );
        }
        u.left(607, 426, 275, 34, 19, SOFT, l.text("current"));
        if draft.is_some() {
            u.left(907, 426, 280, 34, 19, VIOLET, l.text("proposed"))
        }
        for (i, key) in TERMS.iter().enumerate() {
            if (i >= 4) != extra {
                continue;
            }
            let height = if extra { 67 } else { 73 };
            let y = 477
                + if extra {
                    (match i {
                        9 => 6,
                        10 => 5,
                        _ => i as i32 - 4,
                    }) * 75
                } else {
                    i as i32 * 88
                };
            let current = if extra {
                field(s, key).map(|f| &f.value).unwrap_or(&Value::Null)
            } else {
                &signed[key.trim_start_matches("contract.")]
            };
            let selected = draft.is_some_and(|t| t.selected == i) && !reviewing;
            let projection = draft.and_then(|t| t.projected(s, i));
            let changed = projection.as_ref().is_some_and(|e| e.before != e.after);
            u.block(
                284,
                y,
                914,
                height,
                if selected { "#204b4eff" } else { INK },
                8,
            );
            u.left(
                305,
                y,
                280,
                height,
                21,
                if selected { MINT } else { TEXT },
                label(l, key),
            );
            u.left(
                607,
                y,
                272,
                height,
                22,
                if draft.is_some() { SOFT } else { TEXT },
                shown(l, key, current),
            );
            if draft.is_some() {
                if !reviewing && field(s, key).is_some() {
                    u.hit(284, y, 914, height, Input::Select(i))
                }
                let valid = projection.is_some() || field(s, key).is_none();
                u.left(
                    907,
                    y,
                    280,
                    height,
                    22,
                    if !valid {
                        GOLD
                    } else if changed {
                        VIOLET
                    } else {
                        SOFT
                    },
                    projection
                        .map(|e| shown(l, key, &e.after))
                        .unwrap_or_else(|| {
                            if valid {
                                "—".into()
                            } else {
                                l.text("invalid_edit_value").into()
                            }
                        }),
                );
            }
        }
        if !extra {
            u.block(292, 820, 892, 1, LINE, 0);
            let span = |a: &Value, b: &Value| {
                a.as_str()
                    .zip(b.as_str())
                    .and_then(|(a, b)| economy::contract_span(a, b))
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into())
            };
            u.left(305, 829, 280, 47, 20, MINT, l.text("ct_span"));
            u.left(
                607,
                829,
                275,
                47,
                22,
                TEXT,
                span(&signed["start_date"], &signed["end_date"]),
            );
            if let Some(t) = draft {
                let proposed = t
                    .projected(s, 1)
                    .zip(t.projected(s, 2))
                    .map(|(a, b)| span(&a.after, &b.after))
                    .unwrap_or_else(|| "—".into());
                u.left(907, 829, 280, 47, 22, VIOLET, proposed);
            }
            u.left(
                305,
                877,
                280,
                53,
                21,
                MINT,
                l.text("field.contract.annual_salary"),
            );
            let annual = |v: &Value| {
                economy::annual_wage(v)
                    .map(|v| l.format_decimal(v))
                    .unwrap_or_else(|| "—".into())
            };
            u.left(
                607,
                877,
                275,
                53,
                23,
                TEXT,
                annual(&signed["weekly_salary"]),
            );
            if let Some(t) = draft {
                u.left(
                    907,
                    877,
                    280,
                    53,
                    23,
                    VIOLET,
                    t.projected(s, 0)
                        .map(|e| annual(&e.after))
                        .unwrap_or_else(|| "—".into()),
                );
            }
            u.left(305, 941, 865, 42, 18, SOFT, l.text("ct_units"));
        }
        u.panel(1242, 328, 614, 690);
        if let Some(lock) = &s.contract_notice {
            u.left(1280, 360, 538, 52, 26, GOLD, l.text("guard_title"));
            let reason = match lock.previous {
                Some((_, true)) => "guard_return",
                Some((_, false)) => "guard_change",
                None => "guard_history",
            };
            u.left(1280, 434, 538, 45, 21, TEXT, l.text(reason));
            let path = match (lock.previous, s.team_id) {
                (Some((prior, _)), Some(team)) => {
                    format!("{}    #{prior}  →  #{team}", l.text("guard_club"))
                }
                _ => l.text("guard_verify").into(),
            };
            u.left(1280, 487, 538, 45, 20, SOFT, path);
            u.block(1280, 561, 538, 1, LINE, 0);
            for (i, key) in ["guard_terms", "guard_moves", "guard_wages"]
                .iter()
                .enumerate()
            {
                u.left(1280, 596 + i as i32 * 50, 538, 44, 19, SOFT, l.text(key));
            }
            u.left(1280, 768, 538, 48, 19, TEXT, l.text("guard_game"));
            u.button(
                1280,
                884,
                538,
                68,
                l.text("mk_offers"),
                false,
                Input::Market(market::Cmd::Open(true)),
            );
            return;
        }
        if let Some(t) = draft {
            if reviewing {
                u.left(1280, 364, 538, 53, 26, MINT, l.text("review_changes"));
                u.left(
                    1280,
                    465,
                    538,
                    39,
                    22,
                    TEXT,
                    format!(
                        "{}   ·   {}",
                        l.text("rv_changes"),
                        t.edits(s).unwrap().len()
                    ),
                );
                u.left(1280, 551, 538, 48, 20, SOFT, l.text("rv_confirm"));
                u.left(1280, 616, 538, 48, 20, GOLD, l.text("rv_save_hint"));
                u.button(
                    1280,
                    895,
                    538,
                    65,
                    l.text("cancel"),
                    false,
                    Input::CancelReview,
                );
                if let Some(game) = t.edits(s).ok().and_then(|e| t.target(&e)) {
                    u.left(1280, 689, 538, 46, 21, TEXT, fixture_label(game));
                }
                u.primary(1280, 770, 538, 72, l.text("apply"), Input::Apply);
            } else {
                let k = TERMS[t.selected];
                u.left(1280, 358, 538, 52, 26, MINT, label(l, k));
                u.left(1280, 433, 538, 40, 20, VIOLET, l.text("proposed"));
                if k == ID && !t.games.is_empty() {
                    u.button(1280, 488, 80, 66, "‹", false, Input::CycleFixture(false));
                    u.mid(
                        1366,
                        488,
                        366,
                        66,
                        18,
                        TEXT,
                        t.selected_game()
                            .map(fixture_label)
                            .unwrap_or_else(|| l.text("fx_pick").into()),
                    );
                    u.button(1738, 488, 80, 66, "›", false, Input::CycleFixture(true));
                }
                if k == STATUS {
                    u.button(
                        1280,
                        488,
                        538,
                        66,
                        l.text("field_choice_next"),
                        false,
                        Input::NextRole,
                    )
                }
                u.left(
                    1280,
                    572,
                    538,
                    43,
                    20,
                    SOFT,
                    if k == STATUS {
                        l.text("mk_separate")
                    } else if k == AMOUNT {
                        l.text("fx_clear")
                    } else if k == ID {
                        l.text(if t.games.is_empty() {
                            "fx_none"
                        } else {
                            "fx_pay"
                        })
                    } else if k == RANK {
                        "1 – 10"
                    } else if extra {
                        l.text("mk_blank")
                    } else if matches!(k, START | END) {
                        "YYYY-MM-DD"
                    } else {
                        "0  –  1 000 000 000 000 000"
                    },
                );
                u.button(1280, 641, 538, 59, l.text("reset"), false, Input::Restore);
                if extra && k == LEAGUE && field(s, RANK).is_some_and(|f| f.value.is_null()) && t.raw[7].is_empty() {
                    u.left(1280, 714, 538, 48, 18, GOLD, l.text("mk_rank"))
                }
                if k == AMOUNT {
                    if !t.games.is_empty() && field(s, ID).is_some() {
                        let action = t
                            .selected_game()
                            .map(fixture_label)
                            .unwrap_or_else(|| l.text("fx_pick").into());
                        u.button(1280, 712, 538, 54, action, false, Input::Select(10));
                    } else {
                        u.left(1280, 714, 538, 48, 18, GOLD, l.text("fx_none"))
                    }
                }
                if k == COST {
                    u.left(1280, 714, 538, 48, 18, GOLD, l.text("ct_history"))
                }
                match t.edits(s) {
                    Err(key) => u.left(1280, 780, 538, 53, 19, GOLD, l.text(key)),
                    Ok(e) => u.left(
                        1280,
                        780,
                        538,
                        53,
                        20,
                        SOFT,
                        format!("{}   ·   {}", l.text("rv_changes"), e.len()),
                    ),
                }
                if t.request(s).is_some() {
                    u.primary(1280, 892, 538, 72, l.text("preview"), Input::Preview)
                } else {
                    u.passive(1280, 892, 538, 72, l.text("preview"))
                }
            }
        } else {
            u.left(1280, 361, 538, 49, 26, TEXT, l.text("ct_terms"));
            u.left(1280, 430, 538, 41, 18, SOFT, l.text("rv_save_hint"));
            if Terms::new(s).is_some() {
                u.primary(1280, 506, 538, 68, l.text("ct_edit"), Input::Terms)
            } else {
                u.passive(
                    1280,
                    506,
                    538,
                    68,
                    l.text(if s.team_id.is_none() {
                        "rv_free"
                    } else {
                        "rv_missing"
                    }),
                )
            }
            u.block(1280, 620, 538, 1, LINE, 0);
            u.left(1280, 647, 538, 46, 24, GOLD, l.text("ct_final"));
            u.left(1280, 710, 538, 41, 18, SOFT, l.text("ct_news"));
            if s.team_id.is_some() || s.agreement["FreeAgent"]["requests"].is_array() {
                u.button(1280, 781, 254, 67, l.text("transfer"), false, Input::Clubs);
                u.button(
                    1546,
                    781,
                    272,
                    67,
                    l.text("mk_offers"),
                    false,
                    Input::Market(market::Cmd::Open(true)),
                );
            }
            if s.team_id.is_some() {
                if moves::releasable(s) {
                    u.button(
                        1280,
                        889,
                        538,
                        67,
                        l.text("release_contract"),
                        false,
                        Input::Release,
                    )
                } else {
                    u.passive(1280, 889, 538, 67, l.text("release_pending_offers"))
                }
            }
        }
    }
}
