//! Session-only comparison controls. A teammate is always a stable athlete ID.
//! No comparison action can select an edit target or issue a server request.
use super::*;

const LIMIT: usize = 3;
const PER_PAGE: usize = 11;

#[derive(Default)]
pub(super) struct Peers {
    picks: Vec<usize>,
    page: usize,
    return_tab: usize,
    touched: bool,
}

impl Peers {
    fn pages(data: &Snapshot) -> usize {
        data.members
            .len()
            .saturating_sub(1)
            .div_ceil(PER_PAGE)
            .max(1)
    }

    pub(super) fn reconcile(&mut self, data: &Snapshot) {
        self.picks
            .retain(|id| *id != data.id && data.members.iter().any(|m| m.id == *id));
        self.page = self.page.min(Self::pages(data) - 1);
    }

    pub(super) fn enter(&mut self, data: &Snapshot, from: usize, overlay: Option<usize>) {
        if from <= 2 {
            self.return_tab = from;
        }
        // The first visit follows a deliberate radar choice. After a pick or
        // Clear, opening the table never silently adds or replaces anyone.
        if !self.touched {
            self.picks.clear();
            if let Some(id) = overlay {
                if let Some(at) = data
                    .members
                    .iter()
                    .filter(|m| m.id != data.id)
                    .position(|m| m.id == id)
                {
                    self.picks.push(id);
                    self.page = at / PER_PAGE;
                }
            }
        }
    }

    fn toggle(&mut self, data: &Snapshot, id: usize) {
        if id == data.id || !data.members.iter().any(|p| p.id == id) {
            return;
        }
        if let Some(i) = self.picks.iter().position(|&v| v == id) {
            self.picks.remove(i);
        } else if self.picks.len() < LIMIT {
            self.picks.push(id);
        } else {
            return;
        }
        self.touched = true;
    }
}

pub(super) fn mean(values: impl Iterator<Item = Option<u8>>) -> Option<f64> {
    let (sum, count) = values
        .flatten()
        .fold((0usize, 0usize), |(s, n), v| (s + v as usize, n + 1));
    (count >= 2).then(|| sum as f64 / count as f64)
}

pub(super) fn display_name(d: &Snapshot, player: &Member) -> String {
    if player.name.trim().is_empty()
        || player.name.chars().count() > 10
        || d.members
            .iter()
            .any(|m| m.id != player.id && m.name.trim() == player.name.trim())
    {
        format!("#{}  {}", player.id, player.name)
    } else {
        player.name.clone()
    }
}

impl View {
    pub(super) fn reference_label(&self, l: Locale) -> &'static str {
        l.text(if self.draft.is_some() {
            "rv_projected_mean"
        } else {
            "rv_mean"
        })
    }

    pub(super) fn compare_input(&mut self, input: Input) {
        let Some(data) = self.data.as_deref() else {
            return;
        };
        if self.tab != 3 || data.members.len() < 2 {
            return;
        }
        match input {
            Input::Pick(id) => {
                let remove = self.peers.picks.contains(&id) && self.compare == Some(id);
                self.peers.toggle(data, id);
                if remove {
                    self.compare = None;
                }
            }
            Input::ClearPeers => {
                self.peers.picks.clear();
                self.compare = None;
                self.peers.touched = true;
            }
            Input::PeerPage(next) => {
                self.peers.page = step(self.peers.page, Peers::pages(data), next);
            }
            Input::Overlay(id) => {
                if let Some(n) = id {
                    if n == data.id
                        || !self.peers.picks.contains(&n)
                        || !data.members.iter().any(|p| p.id == n)
                    {
                        return;
                    }
                }
                self.show_original = false;
                self.compare = id;
                self.return_profile();
            }
            Input::Profile => self.return_profile(),
            _ => {}
        }
    }

    fn return_profile(&mut self) {
        self.tab = self
            .peers
            .return_tab
            .min(if self.draft.is_some() { 1 } else { 2 });
    }

    // Comparison repurposes the roster rail. Player switching remains in
    // the header outside edits, so a teammate row can only toggle a pick.
    pub(super) fn draw_picker(&self, u: &mut Ui, l: Locale, d: &Snapshot) {
        let picks = &self.peers.picks;
        let full = picks.len() == LIMIT;
        u.left(18, 88, 143, 42, 19, TEXT, l.text("rv_peers"));
        u.mid(161, 88, 65, 42, 18, VIOLET, format!("{} / 3", picks.len()));
        for (i, m) in d
            .members
            .iter()
            .filter(|m| m.id != d.id)
            .skip(self.peers.page * PER_PAGE)
            .take(PER_PAGE)
            .enumerate()
        {
            let y = 147 + 54 * i as i32;
            let selected = picks.iter().position(|&id| id == m.id);
            let enabled = selected.is_some() || !full;
            let (bg, fg, mark) = if let Some(k) = selected {
                ("#372f55ff", VIOLET, (k + 1).to_string())
            } else if full {
                ("#162233ff", SOFT, String::new())
            } else {
                ("#203149ff", TEXT, "+".into())
            };
            if selected.is_some() {
                u.block(14, y, 210, 46, bg, 8);
            } else {
                u.block(21, y + 46, 196, 1, LINE, 0);
            }
            u.mini(d, m, 19, y + 7);
            u.left(51, y, 102, 46, 17, fg, &m.name);
            u.mid(154, y, 44, 46, 15, SOFT, format!("#{}", m.id));
            u.mid(198, y, 23, 46, 20, fg, mark);
            if enabled {
                u.hit(14, y, 210, 46, Input::Pick(m.id));
            }
        }
        let pages = Peers::pages(d);
        if pages > 1 {
            u.button(14, 745, 46, 43, "<", false, Input::PeerPage(false));
            u.mid(
                61,
                745,
                115,
                43,
                18,
                SOFT,
                format!("{} / {pages}", self.peers.page + 1),
            );
            u.button(178, 745, 46, 43, ">", false, Input::PeerPage(true));
        }
    }

    fn column(u: &mut Ui, x: i32, width: i32, title: &str, input: Input, active: bool) {
        u.block(
            x + 4,
            407,
            width - 8,
            46,
            if active { "#493b6bff" } else { "#2b2846ff" },
            7,
        );
        u.mid(x + 10, 407, width - 42, 46, 19, VIOLET, title);
        u.mid(x + width - 34, 407, 27, 46, 20, VIOLET, ">");
        u.hit(x + 4, 407, width - 8, 46, input);
    }

    // One opponent fits alongside the full radar. Keep the wider table
    // for multi-picks, duplicate or long labels, and very small clients.
    fn paired_table(&self, u: &mut Ui, l: Locale, d: &Snapshot, p: &Member, peer: &Member) {
        let edit = self.draft.as_ref();
        u.panel(260, 328, 1014, 691);
        u.image(284, 357, 23, 23, "squad");
        u.left(319, 343, 490, 47, 25, TEXT, l.text("comparison"));
        u.button(
            1032,
            345,
            214,
            43,
            l.text("rv_clear_peers"),
            false,
            Input::ClearPeers,
        );
        u.left(282, 407, 235, 46, 17, SOFT, l.text("rv_attribute"));
        u.block(519, 407, 150, 46, "#1b4043ff", 7);
        u.mid(524, 407, 140, 46, 19, MINT, display_name(d, p));
        Self::column(
            u,
            674,
            229,
            &display_name(d, peer),
            Input::Overlay(Some(peer.id)),
            true,
        );
        Self::column(
            u,
            904,
            211,
            self.reference_label(l),
            Input::Overlay(None),
            false,
        );
        u.mid(1118, 407, 132, 46, 17, SOFT, l.text("rv_difference"));
        for n in 0..12 {
            let y = 462 + 42 * n as i32;
            u.block(280, y, 970, 1, LINE, 0);
            u.left(282, y, 235, 41, 18, TEXT, skill(l, n));
            let (a, b) = (p.skills[n], peer.skills[n]);
            let delta = a.zip(b).map(|(a, b)| i16::from(a) - i16::from(b));
            let proposal = edit.filter(|dr| dr.changed(n));
            let owner = proposal.map_or_else(
                || optional(a),
                |dr| format!("{} → {}", optional(dr.before[n]), optional(a)),
            );
            if proposal.is_some() {
                u.block(519, y + 3, 150, 35, "#1b4043ff", 5);
            }
            u.mid(
                519,
                y,
                150,
                41,
                19,
                if delta.is_some_and(|v| v > 0) {
                    MINT
                } else {
                    TEXT
                },
                owner,
            );
            u.mid(
                675,
                y,
                229,
                41,
                19,
                if delta.is_some_and(|v| v < 0) {
                    MINT
                } else {
                    TEXT
                },
                optional(b),
            );
            let avg = mean(d.members.iter().map(|m| m.skills[n]));
            u.mid(
                904,
                y,
                211,
                41,
                18,
                SOFT,
                avg.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
            );
            let (fg, gap) = match delta {
                None => (SOFT, "—".to_owned()),
                Some(0) => (SOFT, "0".to_owned()),
                Some(v) => (if v > 0 { MINT } else { GOLD }, format!("{v:+}")),
            };
            u.mid(1118, y, 132, 41, 18, fg, gap);
        }
        u.left(282, 968, 959, 38, 17, SOFT, l.text("rv_overlay_hint"));
        u.panel(1290, 328, 566, 691);
        u.left(1312, 344, 278, 45, 25, TEXT, l.text("rv_profile"));
        u.button(
            1591,
            345,
            239,
            43,
            l.text(if edit.is_some() {
                "rv_resume"
            } else {
                "rv_profile"
            }),
            false,
            Input::Profile,
        );
        u.block(1310, 407, 527, 46, INK, 8);
        u.left(1328, 407, 178, 46, 18, SOFT, l.text("rv_core"));
        u.mid(1510, 407, 310, 46, 17, VIOLET, l.text("rv_pick_peers"));
        self.draw_radar(u, l, d, p, None, Some(peer));
    }

    pub(super) fn compare_table(&self, u: &mut Ui, l: Locale, d: &Snapshot, id: usize) {
        if let [peer_id] = self.peers.picks.as_slice() {
            let current = &d.members[id];
            if let Some(peer) = d.members.iter().find(|m| m.id == *peer_id && m.id != d.id) {
                if u.scale >= 0.65
                    && [current, peer]
                        .iter()
                        .all(|m| display_name(d, m).chars().count() <= 12)
                {
                    self.paired_table(u, l, d, current, peer);
                    return;
                }
            }
        }
        u.panel(260, 328, 1596, 691);
        u.left(285, 341, 292, 51, 26, TEXT, l.text("comparison"));
        u.left(590, 342, 755, 50, 18, SOFT, l.text("rv_overlay_hint"));
        if self.peers.picks.is_empty() {
            u.passive(1363, 345, 203, 43, l.text("rv_clear_peers"));
        } else {
            u.button(
                1363,
                345,
                203,
                43,
                l.text("rv_clear_peers"),
                false,
                Input::ClearPeers,
            );
        }
        u.button(
            1582,
            345,
            249,
            43,
            l.text(if self.draft.is_some() {
                "rv_resume"
            } else {
                "rv_profile"
            }),
            false,
            Input::Profile,
        );
        let peers: Vec<_> = self
            .peers
            .picks
            .iter()
            .filter_map(|id| d.members.iter().find(|p| p.id == *id && p.id != d.id))
            .collect();
        let current = &d.members[id];
        let width = 980 / (peers.len() as i32 + 1);
        let full = peers.len() == LIMIT;
        u.left(
            286,
            407,
            346,
            46,
            18,
            if full { GOLD } else { SOFT },
            l.text(if full {
                "rv_replace_peer"
            } else {
                "rv_pick_peers"
            }),
        );
        u.block(645, 407, width - 8, 46, "#1b4043ff", 7);
        u.mid(651, 407, width - 20, 46, 20, MINT, display_name(d, current));
        for (i, peer) in peers.iter().enumerate() {
            let title = format!("{}  {}", i + 1, display_name(d, peer));
            Self::column(
                u,
                641 + (i as i32 + 1) * width,
                width,
                &title,
                Input::Overlay(Some(peer.id)),
                self.compare == Some(peer.id),
            );
        }
        Self::column(
            u,
            1621,
            212,
            self.reference_label(l),
            Input::Overlay(None),
            self.compare.is_none(),
        );
        for n in 0..12 {
            let y = 460 + 45 * n as i32;
            if n % 2 == 0 {
                u.block(278, y, 1558, 44, "#1d2c41ff", 5);
            }
            u.left(286, y, 346, 44, 20, TEXT, skill(l, n));
            let members = std::iter::once(current).chain(peers.iter().copied());
            let best = members.clone().filter_map(|m| m.skills[n]).max();
            for (col, m) in members.enumerate() {
                let x = 641 + col as i32 * width;
                let value = m.skills[n];
                let leads = best.is_some() && value == best && !peers.is_empty();
                let draft = self.draft.as_ref().filter(|dr| col == 0 && dr.changed(n));
                if let Some(dr) = draft {
                    u.block(x + 8, y + 4, width - 16, 36, "#1b4043ff", 6);
                    u.mid(
                        x + 9,
                        y,
                        width - 18,
                        44,
                        20,
                        MINT,
                        format!("{} → {}", optional(dr.before[n]), optional(value)),
                    );
                } else {
                    u.mid(
                        x,
                        y,
                        width,
                        44,
                        21,
                        if leads { MINT } else { TEXT },
                        optional(value),
                    );
                }
                if leads {
                    u.block(x + width / 2 - 14, y + 38, 28, 2, MINT, 1);
                }
            }
            let avg = mean(d.members.iter().map(|m| m.skills[n]));
            u.mid(
                1621,
                y,
                212,
                44,
                20,
                VIOLET,
                avg.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
            );
        }
    }
}

#[cfg(test)]
#[path = "roster_compare_tests.rs"]
mod tests;
