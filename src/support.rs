//! Session-local player rules. Transport contains no save paths or image bytes.
use serde::{Deserialize, Serialize};
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Options {
    pub training: bool,
    pub trait_gain: bool,
    pub mastery: bool,
    pub decay: bool,
    pub protect: bool,
    // Deliberately distinct from the P57A recurring option. An older host
    // cannot mistake a one-time selection for permission to renew each year.
    #[serde(default)]
    pub one_year: bool,
    pub extend: bool,
    pub delay: bool,
}
impl Options {
    pub fn enabled(self) -> bool {
        self != Self::default()
    }
    pub fn flags(self) -> [bool; 7] {
        [
            self.training,
            self.trait_gain,
            self.mastery,
            self.decay,
            self.protect,
            self.has_term(),
            self.delay,
        ]
    }
    pub fn has_term(&self) -> bool {
        self.one_year || self.extend
    }
    pub fn needs_watch(&self) -> bool {
        self.extend || self.flags()[..5].contains(&true)
    }
    pub fn toggle(&mut self, i: usize) {
        if i == 5 || i == 7 {
            let repeat = i == 7;
            self.one_year = !repeat && !self.one_year;
            self.extend = repeat && !self.extend;
            return;
        }
        let Some(&value) = self.flags().get(i) else {
            return;
        };
        match i {
            0 => self.training = !value,
            1 => self.trait_gain = !value,
            2 => self.mastery = !value,
            3 => self.decay = !value,
            4 => self.protect = !value,
            6 => self.delay = !value,
            _ => {}
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Command {
    Read,
    Review(u64, Options),
    Start(u64),
    Stop(u64),
    Undo(u64),
}
#[derive(Debug, Serialize, Deserialize)]
pub struct League {
    pub id: usize,
    pub name: String,
    pub region: Option<usize>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Team {
    pub id: usize,
    pub name: String,
    pub league: Option<usize>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Alumni {
    pub player: usize,
    pub staff: usize,
    pub name: String,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Panel {
    pub player: usize,
    pub name: String,
    pub team: Option<usize>,
    pub ticket: u64,
    pub leagues: Vec<League>,
    pub teams: Vec<Team>,
    pub alumni: Vec<Alumni>,
    pub ambush: Option<u8>,
    pub age: Option<u8>,
    pub until: Option<String>,
    pub later: Option<String>,
    pub decision: Option<u16>,
    #[serde(default)]
    pub uncertain_dates: bool,
    pub delay_available: bool,
    pub available: bool,
    pub reviewed: Option<Options>,
    pub running: Option<(usize, String, Options)>,
    pub counts: [u32; 7],
    pub alert: bool,
    pub undo: bool,
    pub blocked: bool,
    pub last: Vec<(String, String, String)>,
}
