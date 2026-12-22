//! Extra player sections. Input is always in exact record units, even for
//! fractional mastery. Editing a mirrored trait stages just one canonical key.
use super::*;
use crate::protocol::{Section, PREVIEW_PAGE_SIZE};

const ROWS: usize = 10;

#[derive(Clone, Debug)]
struct Row {
    key: String,
    before: i64,
    value: i64,
    min: i64,
    max: i64,
    floor: Option<u16>,
}
impl Row {
    fn title(&self, l: Locale) -> String {
        match self.key.strip_prefix("mastery.") {
            Some(champ) => metric(champ),
            None => l.text(&format!("field.{}", self.key)).to_owned(),
        }
    }
    fn changed(&self) -> bool {
        self.before != self.value
    }
}

#[derive(Debug)]
pub(in super::super) struct Sheet {
    pub(super) section: Section,
    rows: Vec<Row>,
    selected: usize,
    entry: Option<String>,
    typing: bool,
    invalid: bool,
    review_page: usize,
    through: usize,
    order: Vec<usize>,
}

impl Sheet {
    pub(super) fn new(data: &Snapshot, section: Section) -> Option<Self> {
        let rows: Vec<_> = if section == Section::Mastery {
            data.champs
                .iter()
                .filter(|m| m.floor.unwrap_or(0) <= m.value)
                .map(|m| {
                    let before = i64::from(m.value);
                    Row {
                        key: format!("mastery.{}", m.key),
                        min: i64::from(m.floor.unwrap_or(0)),
                        max: 1000,
                        value: before,
                        before,
                        floor: m.floor,
                    }
                })
                .collect()
        } else {
            data.fields
                .iter()
                .filter(|f| f.section == section && f.editable)
                .filter_map(|f| {
                    let before = f.value.as_i64()?;
                    Some(Row {
                        key: f.key.clone(),
                        min: f.min?,
                        max: f.max?,
                        value: before,
                        before,
                        floor: None,
                    })
                })
                .collect()
        };
        if rows.is_empty() {
            return None;
        }
        Some(Self {
            section,
            rows,
            selected: 0,
            entry: None,
            typing: false,
            invalid: false,
            review_page: 0,
            through: 0,
            order: Vec::new(),
        })
    }

    pub(super) fn text(&self) -> String {
        self.entry
            .clone()
            .unwrap_or_else(|| self.rows[self.selected].value.to_string())
    }
    pub(super) fn type_text(&mut self, raw: String) -> bool {
        if raw == self.text() {
            return false;
        }
        let row = &self.rows[self.selected];
        let digits = raw.strip_prefix('-').unwrap_or(&raw);
        let parsed = raw.parse::<i64>().ok().filter(|x| {
            (row.min < 0 || digits == raw)
                && (row.min..=row.max).contains(x)
                && digits.len() <= row.max.to_string().len()
                && digits.bytes().all(|b| b.is_ascii_digit())
        });
        self.set(parsed.unwrap_or(row.before));
        self.entry = Some(raw);
        self.invalid = parsed.is_none();
        self.typing = false;
        true
    }
    fn set(&mut self, value: i64) {
        let row = &mut self.rows[self.selected];
        row.value = value;
        if crate::records::canonical_key(&row.key) == "trait.playstyle" {
            for (i, r) in self.rows.iter_mut().enumerate() {
                if i != self.selected && crate::records::canonical_key(&r.key) == "trait.playstyle"
                {
                    r.value = -value;
                }
            }
        }
    }
    fn changes(&self) -> impl Iterator<Item = (usize, &Row)> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.changed() && r.key != "trait.defensive_play")
    }
    pub(super) fn count(&self) -> usize {
        self.changes().count()
    }
    pub(super) fn issue(&self) -> Option<&'static str> {
        if self.invalid {
            return Some("rv_bounds");
        }
        if self.section == Section::Positions
            && self.rows.iter().filter(|r| r.value > 0).count() > 3
        {
            return Some("max_three_positions");
        }
        if self.section == Section::Hidden {
            for pair in ["hidden.stamina_recovery", "hidden.stamina_cost_per_set"] {
                let find = |suffix: &str| {
                    self.rows
                        .iter()
                        .find(|r| r.key == format!("{pair}_{suffix}"))
                };
                let (a, b) = (find("min"), find("max"));
                if (a.is_some_and(Row::changed) || b.is_some_and(Row::changed))
                    && !matches!((a,b),(Some(lo),Some(hi)) if lo.value <= hi.value)
                {
                    return Some("invalid_stamina_range");
                }
            }
        }
        None
    }
    pub(super) fn edits(&self, id: usize) -> Vec<Edit> {
        self.changes()
            .map(|(_, r)| Edit {
                kind: RecordKind::Athlete,
                id,
                key: r.key.clone(),
                before: Value::from(r.before),
                after: Value::from(r.value),
            })
            .collect()
    }
    pub(super) fn project(&self, data: &mut Snapshot, i: usize) {
        for (_, r) in self.changes() {
            match r.key.as_str() {
                "hidden.potential" => data.potential = Some(r.value as u8),
                "management.stamina" => data.status[0] = Some(r.value as u8),
                "management.condition" => data.status[1] = Some(r.value as u8),
                "management.stress" => data.status[2] = Some(r.value as u8),
                k if self.section == Section::Positions => {
                    if let Some(j) = POSITIONS
                        .iter()
                        .position(|p| k.strip_prefix("position.") == Some(*p))
                    {
                        data.members[i].roles[j] = Some(r.value as u8);
                    }
                }
                _ => {}
            }
        }
    }
    pub(super) fn move_input(&mut self, input: Input, locked: bool) {
        if locked {
            if let Input::SheetPage(forward) = input {
                self.review_page = if forward {
                    (self.review_page + 1).min(self.order.len().saturating_sub(1) / ROWS)
                } else {
                    self.review_page.saturating_sub(1)
                };
                self.through = self.through.max(self.review_page);
            }
            return;
        }
        if let Input::SheetPage(next) = input {
            if self.invalid {
                return;
            }
            let page = self.selected / ROWS;
            let page = if next {
                (page + 1).min((self.rows.len() - 1) / ROWS)
            } else {
                page.saturating_sub(1)
            };
            self.selected = page * ROWS;
            self.typing = false;
            self.entry = None;
            return;
        }
        if let Input::Select(i) | Input::Step(i, _) = input {
            if i >= self.rows.len() || self.invalid && i != self.selected {
                return;
            }
            self.selected = i;
        }
        let r = &self.rows[self.selected];

        let value = match input {
            Input::Select(_) => r.value,
            Input::Step(_, up) => (r.value + if up { 1 } else { -1 }).clamp(r.min, r.max),
            Input::Restore => r.before,
            Input::Sign if r.min < 0 => -r.value,
            Input::StepMax => r.max,
            Input::Digit(n) if n < 10 => {
                let mut raw = if self.typing {
                    self.text()
                } else {
                    String::new()
                };
                if raw == "0" {
                    raw.clear();
                }
                raw.push(char::from(b'0' + n));
                self.type_text(raw);
                self.typing = true;
                return;
            }
            Input::Erase => {
                let mut raw = self.text();
                raw.pop();
                if raw.is_empty() || raw == "-" {
                    raw = "0".to_owned();
                }
                self.type_text(raw);

                self.typing = true;
                return;
            }
            _ => return,
        };
        self.set(value);
        self.typing = false;
        self.invalid = false;
        self.entry = None;
    }
    pub(super) fn reviewed(&self) -> bool {
        !self.order.is_empty() && (self.through + 1) * ROWS >= self.order.len()
    }
}

impl View {
    pub(in super::super) fn begin_sheet(&mut self, section: Section) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let Some(sheet) = Sheet::new(data, section) else {
            return;
        };
        let Some(member) = data.members.iter().find(|p| p.id == data.id) else {
            return;
        };
        self.show_original = false;
        self.tab = if section == Section::Positions { 2 } else { 0 };
        self.draft = Some(Draft {
            before: member.skills,
            values: member.skills,
            selected: 0,
            typing: false,
            entry: None,
            limit: false,
            review: None,
            sheet: Some(sheet),
        });
    }

    pub(in crate::client) fn guarded_preview(&self) -> Option<Request> {
        if let Some(m)=&self.movement{return m.request(self.data.as_ref()?)}
        if let Some(t) = &self.terms { return t.request(self.data.as_ref()?); }
        let d = self.draft.as_ref()?;
        if d.review.is_some() {
            return None;
        }
        let s = self.data.as_ref()?;
        let mut floors = Vec::new();
        let mut edits: Vec<Edit> = if let Some(sh) = &d.sheet {
            if sh.issue().is_some() {
                return None;
            }
            for (_, r) in sh.changes() {
                if let Some(key) = r.key.strip_prefix("mastery.") {
                    floors.push((key.to_owned(), r.floor));
                }
            }
            sh.edits(s.id)
        } else {
            let Request::DraftPreview { drafts } = self.preview()? else {
                return None;
            };
            drafts.into_iter().map(|(e, _)| e).collect()
        };
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(crate::records::write_order);
        Some(Request::RosterDraft {
            player: s.id,
            club: s.team_id,
            agreement: s.agreement.clone(),
            edits,
            floors,
        })
    }

    // The client already knows the complete expected, ordered batch. Every
    // server page must match its exact slice. No partially reviewed token
    // enters the draft. Serial numbers are checked by the client dispatcher.
    pub(in crate::client) fn verify_page(
        &mut self,
        token: u64,
        page: usize,
        total: usize,
        got: &[Edit],
    ) -> Result<Option<Request>, ()> {
        let Some(Request::RosterDraft { edits, .. } | Request::RosterClauses { edits, .. }) = self.guarded_preview() else {
            return Err(());
        };
        if token == 0 || total != edits.len() || page >= total.div_ceil(PREVIEW_PAGE_SIZE) {
            return Err(());
        }
        let start = page * PREVIEW_PAGE_SIZE;
        let end = (start + PREVIEW_PAGE_SIZE).min(total);
        if got != &edits[start..end] {
            return Err(());
        }
        if end != total {
            return Ok(Some(Request::RosterPage {
                token,
                page: page + 1,
            }));
        }
        if let Some(t) = &mut self.terms {
            t.token=Some(token);
            return Ok(None);
        }
        let d = self.draft.as_mut().ok_or(())?;
        if let Some(sh) = &mut d.sheet {
            sh.order = edits
                .iter()
                .map(|e| sh.rows.iter().position(|r| r.key == e.key).ok_or(()))
                .collect::<Result<_, _>>()?;
            sh.review_page = 0;
            sh.through = 0;
            d.review = Some(token);
            d.typing = false;
        } else {
            let changes: Vec<_> = edits
                .into_iter()
                .map(|e| Change {
                    name: String::new(),
                    label: format!("field.{}", e.key),
                    before: e.before,
                    after: e.after,
                })
                .collect();
            if !self.review(token, &changes) {
                return Err(());
            }
        }
        Ok(None)
    }
}

impl View {
    pub(in super::super) fn sheet_tabs(&self, u: &mut Ui, l: Locale, d: &Draft) {
        let s = d.sheet.as_ref().unwrap();
        let locked = d.review.is_some();
        let hint = if locked {
            "rv_confirm"
        } else if let Some(key) = s.issue() {
            key
        } else {
            match s.section {
                Section::Traits => "rv_mirror",
                Section::Mastery => "rv_precision",
                Section::Positions => "rv_positions_hint",
                _ => "rv_local",
            }
        };
        u.block(260, 259, 1596, 49, "#152637ff", 8);
        u.mid(
            269,
            259,
            219,
            49,
            18,
            MINT,
            l.text(if locked { "review_changes" } else { "rv_draft" }),
        );
        u.block(494, 269, 2, 29, LINE, 0);
        u.left(
            527,
            259,
            1280,
            49,
            19,
            if !locked && s.issue().is_some() {
                GOLD
            } else {
                SOFT
            },
            l.text(hint),
        );
    }

    pub(in super::super) fn draw_sheet(
        &self,
        u: &mut Ui,
        l: Locale,
        data: &Snapshot,
        p: &Member,
        d: &Draft,
    ) {
        let s = d.sheet.as_ref().unwrap();
        let locked = d.review.is_some();
        let pos = s.section == Section::Positions && !locked;
        let mastery = s.section == Section::Mastery;
        let page = if locked {
            s.review_page
        } else {
            s.selected / ROWS
        };
        let pages = if locked { s.order.len() } else { s.rows.len() }.div_ceil(ROWS);
        let width = if pos { 584 } else { 1167 };
        u.panel(260, 328, width, 691);
        u.left(
            284,
            348,
            if pos { 520 } else { 740 },
            43,
            26,
            TEXT,
            l.text(s.section.key()),
        );
        if pages > 1 {
            if page > 0 && !s.invalid {
                u.button(1152, 348, 52, 43, "<", false, Input::SheetPage(false));
            }
            u.mid(
                1208,
                348,
                134,
                43,
                20,
                TEXT,
                format!("{} / {pages}", page + 1),
            );
            if page + 1 < pages && !s.invalid {
                u.button(1348, 348, 52, 43, ">", false, Input::SheetPage(true));
            }
        }
        u.left(
            285,
            404,
            if pos { 180 } else { 370 },
            35,
            17,
            SOFT,
            l.text(if mastery {
                "rv_champ"
            } else if pos {
                "position"
            } else {
                "rv_attribute"
            }),
        );
        if pos {
            u.mid(449, 404, 104, 35, 17, SOFT, l.text("current"));
            u.mid(580, 404, 235, 35, 17, MINT, l.text("proposed"));
        } else {
            u.mid(
                666,
                404,
                158,
                35,
                17,
                SOFT,
                if mastery {
                    l.text("rv_raw")
                } else {
                    l.text("current")
                },
            );
            u.mid(858, 404, 168, 35, 17, MINT, l.text("proposed"));
            u.mid(1032, 404, 148, 35, 17, SOFT, l.text("rv_delta"));
            if mastery {
                u.mid(1238, 404, 104, 35, 17, SOFT, l.text("rv_floor"));
                u.mid(546, 404, 111, 35, 17, VIOLET, "/ 100");
            }
        }
        for j in 0..ROWS {
            let offset = page * ROWS + j;
            let i = if locked {
                let Some(&i) = s.order.get(offset) else { break };
                i
            } else {
                offset
            };
            let Some(r) = s.rows.get(i) else { break };
            let y = 444
                + j as i32
                    * if pos {
                        76
                    } else if s.section == Section::Traits {
                        72
                    } else {
                        55
                    };
            let h = if pos || s.section == Section::Traits {
                61
            } else {
                52
            };
            let selected = !locked && s.selected == i;
            u.block(
                277,
                y,
                width - 34,
                h,
                if selected {
                    "#20454aff"
                } else if r.changed() {
                    "#19343fff"
                } else {
                    "#1b293cff"
                },
                7,
            );
            let delta = r.value - r.before;
            let color = if delta < 0 {
                GOLD
            } else if delta > 0 {
                MINT
            } else {
                TEXT
            };
            if pos {
                if let Some(role) = r.key.strip_prefix("position.") {
                    u.image(293, y + 18, 25, 25, role);
                }
                u.left(329, y, 118, h, 19, TEXT, r.title(l));
                u.mid(449, y, 104, h, 22, SOFT, r.before.to_string());
                u.mid(625, y, 128, h, 24, color, r.value.to_string());
            } else {
                if let Some(key) = r.key.strip_prefix("mastery.") {
                    u.art(290, y, 52, key, false);
                    u.left(357, y, 187, h, 18, TEXT, r.title(l));
                    u.mid(546, y, 111, h, 21, VIOLET, score(r.value as u16));
                    u.mid(
                        1238,
                        y,
                        104,
                        h,
                        18,
                        SOFT,
                        r.floor.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                    );
                } else {
                    u.left(299, y, 337, h, 20, TEXT, r.title(l));
                    let x = 646;
                    let len = 324;
                    let min = r.min.min(0);
                    let px = |v: i64| ((v - min) * len / (r.max - min)) as i32;
                    let start = px(0);
                    let end = px(r.value);
                    u.block(x - 347, y + h - 6, len as i32, 3, LINE, 4);
                    if start != end {
                        u.block(
                            x - 347 + start.min(end),
                            y + h - 6,
                            (end - start).abs(),
                            3,
                            if r.value < 0 { VIOLET } else { MINT },
                            4,
                        );
                    }
                    u.block(x - 348 + px(r.before), y + h - 9, 3, 9, TEXT, 1);
                }
                u.mid(666, y, 158, h, 21, SOFT, r.before.to_string());
                u.mid(823, y, 35, h, 18, SOFT, "→");
                u.mid(858, y, 168, h, 22, color, r.value.to_string());
                u.mid(
                    1032,
                    y,
                    148,
                    h,
                    19,
                    color,
                    if delta == 0 {
                        "—".into()
                    } else {
                        format!("{delta:+}")
                    },
                );
            }
            if !locked {
                let (minus, plus) = if pos { (567, 763) } else { (1180, 1350) };
                u.hit(279, y, minus - 282, h, Input::Select(i));
                u.button(
                    minus,
                    y + (h - 44) / 2,
                    50,
                    44,
                    "−",
                    false,
                    Input::Step(i, false),
                );
                u.button(
                    plus,
                    y + (h - 44) / 2,
                    50,
                    44,
                    "+",
                    false,
                    Input::Step(i, true),
                );
            }
        }
        if pos {
            let count = s.rows.iter().filter(|r| r.value > 0).count();
            u.block(279, 856, 544, 138, "#101e30ff", 10);
            u.left(305, 875, 336, 42, 21, TEXT, l.text("rv_active_roles"));
            u.mid(
                671,
                875,
                120,
                42,
                25,
                if count > 3 { GOLD } else { MINT },
                format!("{count} / 3"),
            );
            u.left(305, 938, 498, 34, 18, SOFT, l.text("rv_zero_role"));
            u.panel(861, 328, 566, 691);
            self.chart(u, l, data, p);
        }
        if s.section == Section::Traits {
            if let Some(axis) = s.rows.iter().find(|r| r.key == "trait.aggressive_play") {
                u.block(279, 842, 1128, 151, "#101e30ff", 10);
                u.left(
                    308,
                    855,
                    420,
                    40,
                    20,
                    VIOLET,
                    l.text("field.trait.defensive_play"),
                );
                u.mid(711, 854, 259, 40, 22, TEXT, format!("{:+}", axis.value));
                u.mid(
                    1071,
                    855,
                    323,
                    40,
                    20,
                    MINT,
                    l.text("field.trait.aggressive_play"),
                );
                u.block(314, 916, 1050, 9, LINE, 5);
                let dist = axis.value as i32 * 525 / 100;
                if dist != 0 {
                    u.block(
                        839 + dist.min(0),
                        916,
                        dist.abs(),
                        9,
                        if dist < 0 { VIOLET } else { MINT },
                        4,
                    );
                }
                u.block(837, 907, 4, 27, TEXT, 2);
                u.mid(298, 932, 1085, 29, 18, SOFT, l.text("rv_axis"));
                u.mid(298, 961, 1085, 28, 17, TEXT, l.text("pf_roles"));
            }
        }
        if locked {
            u.panel(1444, 328, 412, 691);
            u.left(1468, 354, 363, 47, 24, TEXT, l.text("review_changes"));
            u.mid(1468, 451, 363, 74, 42, MINT, s.count().to_string());
            u.mid(1468, 527, 363, 36, 19, SOFT, l.text("rv_changes"));
            u.mid(
                1468,
                599,
                363,
                49,
                22,
                TEXT,
                super::super::super::short(&p.name, 24),
            );
            u.mid(1468, 651, 363, 41, 19, VIOLET, l.text(s.section.key()));
            u.mid(1468, 739, 363, 42, 18, SOFT, l.text("rv_review_hint"));
            if mastery {
                u.mid(1468, 793, 363, 40, 18, GOLD, l.text("rv_raw"));
            }
            u.mid(1468, 861, 363, 46, 18, SOFT, l.text("rv_save_hint"));
            u.button(
                1466,
                935,
                164,
                57,
                l.text("cancel"),
                false,
                Input::CancelReview,
            );
            if s.reviewed() {
                u.primary(1642, 935, 191, 57, l.text("apply"), Input::Apply);
            } else {
                u.primary(
                    1642,
                    935,
                    191,
                    57,
                    l.text("rv_next"),
                    Input::SheetPage(true),
                );
            }
        } else {
            s.keypad(u, l);
        }
    }
}

impl Sheet {
    fn keypad(&self, u: &mut Ui, l: Locale) {
        let r = &self.rows[self.selected];
        u.panel(1444, 328, 412, 221);
        u.left(1466, 346, 363, 43, 22, TEXT, r.title(l));
        u.mid(1465, 396, 152, 33, 17, SOFT, l.text("current"));
        u.mid(1660, 396, 170, 33, 17, MINT, l.text("proposed"));
        u.mid(1465, 431, 154, 60, 26, SOFT, r.before.to_string());
        u.mid(1619, 431, 37, 60, 20, MINT, "→");
        u.block(
            1657,
            429,
            176,
            63,
            if self.invalid { GOLD } else { "#398c83ff" },
            8,
        );
        u.mid(
            1465,
            498,
            364,
            38,
            19,
            if self.invalid { GOLD } else { SOFT },
            format!(
                "{} – {}{}",
                r.min,
                r.max,
                if self.section == Section::Mastery {
                    format!("   ·   {}", l.text("rv_raw"))
                } else {
                    String::new()
                }
            ),
        );
        u.panel(1444, 563, 412, 456);
        u.left(1466, 581, 225, 41, 21, TEXT, l.text("rv_enter"));
        u.button(1707, 581, 124, 39, l.text("reset"), false, Input::Restore);
        for (n, k) in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 11]
            .into_iter()
            .enumerate()
        {
            let (title, input) = match k {
                10 => ("←".into(), Input::Erase),
                11 if r.min < 0 => ("±".into(), Input::Sign),
                11 if r.max > 1000 => ("−1".into(), Input::Step(self.selected, false)),
                11 => (r.max.to_string(), Input::StepMax),
                _ => (k.to_string(), Input::Digit(k)),
            };
            u.button(
                1466 + 125 * (n as i32 % 3),
                641 + 76 * (n as i32 / 3),
                115,
                65,
                title,
                false,
                input,
            );
        }
        u.mid(
            1464,
            951,
            371,
            48,
            17,
            if self.invalid { GOLD } else { SOFT },
            l.text(if self.invalid { "rv_bounds" } else { "rv_type" }),
        );
    }
}

#[cfg(test)]
#[path = "roster_field_tests.rs"]
mod tests;
