//! The grouped menu and the roster share one rail. Only real, non-writing
//! workspace destinations are representable here. Drafts keep a passive rail.
use super::*;
use crate::protocol::RecordKind::{self, Athlete, Staff, Team};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::client) enum Tool {
    Search(RecordKind),
    Transfers,
    Economy,
    Graphics,
    Queue,
}

impl Tool {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Search(Athlete) => "players",
            Self::Search(Staff) => "staff",
            Self::Search(Team) => "teams",
            Self::Transfers => "transfers",
            Self::Economy => "economy",
            Self::Graphics => "performance",
            Self::Queue => "ws_queue",
        }
    }
}

impl View {
    pub(super) fn allows_tool(&self, tool: Tool) -> bool {
        self.data.is_some()
            && !self.editing()
            && !self.quick_roster
            && self.tab != 3
            && self.slots.contains(&Input::Tool(tool))
    }

    pub(super) fn rail(&self, u: &mut Ui, l: Locale, d: &Snapshot, index: usize) {
        if self.tab == 3 {
            self.draw_picker(u, l, d);
            return;
        }
        let locked = self.editing();
        let quick = locked || self.quick_roster;
        u.block(13, 90, 212, 48, INK, 8);
        for (x, list, key) in [(17, true, "roster_source"), (122, false, "rv_tools")] {
            if quick == list {
                u.block(x, 94, 99, 40, "#26394eff", 6);
            }
            u.mid(
                x + 3,
                94,
                93,
                40,
                17,
                if quick == list { TEXT } else { SOFT },
                l.text(key),
            );
            if !locked && quick != list {
                u.hit(x, 92, 99, 44, Input::Sidebar(list));
            }
        }
        if !quick {
            self.tools(u, l, d);
            return;
        }
        let pages = d.members.len().div_ceil(SLOT);
        let page = if locked { index / SLOT } else { self.rail_page };
        if pages > 1 && !locked {
            u.button(14, 145, 46, 42, "<", false, Input::RailPage(false));
            u.mid(
                61,
                145,
                115,
                42,
                17,
                SOFT,
                format!("{} / {pages}", page + 1),
            );
            u.button(178, 145, 46, 42, ">", false, Input::RailPage(true));
        } else {
            u.left(23, 145, 141, 42, 15, SOFT, l.text("rv_squad"));
            u.mid(
                165,
                145,
                60,
                42,
                15,
                SOFT,
                format!("{}/{}", index + 1, d.members.len()),
            );
        }
        for (i, m) in d.members.iter().skip(page * SLOT).take(SLOT).enumerate() {
            let y = 191 + 50 * i as i32;
            let chosen = m.id == d.id;
            if chosen {
                u.selection(y);
            }
            u.mini(d, m, 22, y + 7);
            let color = if chosen {
                MINT
            } else if locked {
                SOFT
            } else {
                TEXT
            };
            let id = format!("#{}", m.id);
            if id.len() <= 5 {
                u.left(56, y, 112, 46, 18, color, &m.name);
                u.mid(170, y, 53, 46, 15, SOFT, id);
            } else {
                u.left(52, y, 164, 46, 17, color, format!("{id}  {}", m.name));
            }
            if !locked {
                u.hit(14, y, 210, 46, Input::Player(m.id));
            }
        }
        if locked {
            u.image(25, 902, 22, 22, "lock");
            u.left(
                56,
                892,
                164,
                42,
                17,
                GOLD,
                format!("#{}  {}", d.id, d.members[index].name),
            );
        }
    }

    fn tools(&self, u: &mut Ui, l: Locale, d: &Snapshot) {
        use Port::*;
        u.menu(l, Page(Tool::Search(Athlete)), self.queued, |p| match p {
            Overview => Some(Input::Back),
            Scout => Some(Input::Scouting),
            Club if d.team_id.is_some() => Some(Input::Club),
            Page(tool) => Some(Input::Tool(tool)),
            _ => None,
        });
    }
}
impl Ui {
    fn selection(&mut self, y: i32) {
        self.block(14, y, 210, 46, "#183939ff", 8);
    }
}

/// Only read-only destinations may be shared between surfaces. Each caller
/// maps them to its own command type and rechecks that the slot is live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::client) enum Port {
    Overview,
    Roster,
    Scout,
    Club,
    Page(Tool),
}
impl Ui {
    pub(super) fn chrome(&mut self) {
        self.block(0, 0, 238, 1040, "#111925ff", 12);
        self.block(237, 0, 1, 1040, LINE, 0);
        self.block(238, 0, 1642, 75, "#111925ff", 10);
        self.block(238, 74, 1642, 1, LINE, 0);
        self.logo();
    }

    pub(super) fn return_to(&mut self, name: &str, input: Input) {
        self.button(260, 14, 187, 46, format!("←  {name}"), false, input);
    }

    fn menu(
        &mut self,
        l: Locale,
        active: Port,
        count: usize,
        route: impl Fn(Port) -> Option<Input>,
    ) {
        use Port::*;
        use Tool::*;
        for (y, key) in [(152, "ws_title"), (392, "rv_club"), (633, "rv_tools")] {
            self.left(24, y, 196, 35, 14, SOFT, l.text(key).to_uppercase());
        }
        for (y, icon, dest) in [
            (190, "home", Overview),
            (239, "scouting", Scout),
            (288, "squad", Page(Search(Athlete))),
            (337, "coach", Page(Search(Staff))),
            (430, "team_info", Page(Search(Team))),
            (479, "finance", Club),
            (528, "transfer_in", Page(Transfers)),
            (577, "chart", Page(Economy)),
            (671, "inbox", Page(Queue)),
            (720, "setting", Page(Graphics)),
        ] {
            let action = route(dest);
            if action.is_none() && dest != active {
                continue;
            }
            let key = match dest {
                Page(t) => t.label(),
                Club => "cb_open",
                Scout => "sc_title",
                Overview => "rv_overview",
                Roster => unreachable!(),
            };
            let selected = active == dest;
            let queue = dest == Page(Queue);
            if selected {
                self.selection(y);
            }
            self.image(26, y + 12, 22, 22, icon);
            self.left(
                59,
                y,
                if queue { 119 } else { 161 },
                46,
                18,
                if selected { MINT } else { TEXT },
                l.text(key),
            );
            if queue {
                self.mid(
                    178,
                    y,
                    44,
                    46,
                    16,
                    if count == 0 { SOFT } else { VIOLET },
                    count.to_string(),
                );
            }
            if let Some(input) = action {
                self.hit(14, y, 210, 46, input);
            }
        }
    }

    pub(super) fn tool_rail(
        &mut self,
        l: Locale,
        active: Port,
        count: usize,
        route: impl Fn(Port) -> Option<Input>,
    ) {
        self.block(13, 90, 212, 48, INK, 8);
        self.block(119, 94, 102, 40, "#26394eff", 5);
        self.mid(17, 92, 99, 44, 16, SOFT, l.text("roster_source"));
        self.mid(119, 92, 102, 44, 16, TEXT, l.text("rv_tools"));
        if let Some(back) = route(Port::Roster) {
            self.hit(14, 90, 104, 48, back);
        }
        self.menu(l, active, count, route);
    }

    pub(super) fn club_foot(
        &mut self,
        team: usize,
        name: &str,
        crest: Option<&str>,
        date_text: &str,
    ) {
        self.block(18, 942, 202, 1, LINE, 0);
        if let Some(key) = crest {
            self.art(23, 960, 48, key, true);
        } else {
            self.image(34, 973, 24, 24, "team_info");
        }
        self.left(79, 951, 146, 38, 19, TEXT, name);
        self.left(
            79,
            987,
            146,
            31,
            16,
            SOFT,
            format!("#{team}  ·  {date_text}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p49_active_row_has_one_tinted_background_and_no_stripe() {
        for scale in [0.53, 0.67, 1.] {
            let mut ui = Ui::new(scale);
            let layers = ui.id;
            ui.selection(190);
            assert_eq!(ui.id, layers + 1);
            assert!(ui.rects.is_empty());
        }
    }
}
