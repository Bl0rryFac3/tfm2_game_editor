//! One explicit group of players. Presets have no player IDs or career state.
use crate::protocol::{Edit, RecordKind};
use crate::records::PLAYER_STATS;
use serde::{Deserialize, Serialize};

pub const LIMIT: usize = 64;
pub const ROWS: usize = 9;
pub const FIELDS: usize = 12;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    Set(u8),
    Adjust(i16),
}
impl Rule {
    pub fn valid(self) -> bool {
        match self {
            Self::Set(x) => x <= 100,
            Self::Adjust(x) => (-100..=100).contains(&x) && x != 0,
        }
    }
    pub fn apply(self, before: u8) -> (u8, bool) {
        let n = match self {
            Self::Set(x) => x as i32,
            Self::Adjust(x) => before as i32 + x as i32,
        };
        (n.clamp(0, 100) as u8, !(0..=100).contains(&n))
    }
}
pub type Recipe = [Option<Rule>; FIELDS];
pub fn valid(r: &Recipe) -> bool {
    r.iter().any(Option::is_some) && r.iter().flatten().all(|x| x.valid())
}
pub fn valid_ids(ids: &[usize]) -> bool {
    (1..=LIMIT).contains(&ids.len()) && ids.windows(2).all(|w| w[0] < w[1])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: usize,
    pub name: String,
    pub team: Option<(usize, String)>,
    pub age: Option<u64>,
    pub stats: [u8; crate::bulk::FIELDS],
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub players: Vec<Player>,
    pub rules: Recipe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub player: usize,
    pub field: usize,
    pub before: u8,
    pub after: u8,
    pub capped: bool,
}
impl Plan {
    pub fn ids(&self) -> Vec<usize> {
        self.players.iter().map(|p| p.id).collect()
    }
    pub fn cells(&self) -> Vec<Cell> {
        let mut cells = vec![];
        for p in &self.players {
            for (field, rule) in self.rules.iter().enumerate() {
                if let Some(rule) = rule {
                    let before = p.stats[field];
                    let (after, capped) = rule.apply(before);
                    cells.push(Cell {
                        player: p.id,
                        field,
                        before,
                        after,
                        capped,
                    });
                }
            }
        }
        cells
    }
    pub fn updated(&self) -> Vec<Player> {
        let mut players = self.players.clone();
        for p in &mut players {
            for (v, rule) in p.stats.iter_mut().zip(self.rules) {
                if let Some(r) = rule {
                    *v = r.apply(*v).0
                }
            }
        }
        players
    }
    pub fn edits(&self) -> Vec<Edit> {
        self.cells()
            .into_iter()
            .filter(|c| c.before != c.after)
            .map(|c| Edit {
                kind: RecordKind::Athlete,
                id: c.player,
                key: format!("stat.{}", PLAYER_STATS[c.field]),
                before: c.before.into(),
                after: c.after.into(),
            })
            .collect()
    }
}
