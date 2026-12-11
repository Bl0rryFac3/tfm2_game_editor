use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub const COMMAND: &str = "game_editor.command.v1";
pub const EVENT: &str = "game_editor.response.v1";
pub const PAGE_SIZE: usize = 12;
pub const PREVIEW_PAGE_SIZE: usize = 16;
const MAX_COMMAND_BYTES: usize = 128 * 1024;

pub type RecordId = usize;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum RecordKind {
    Athlete,
    Team,
    Staff,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Section {
    Traits,
    Stats,
    Hidden,
    Mastery,
    Positions,
    Languages,
    Contracts,
    Team,
    Staff,
    Averages,
}

impl Section {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Traits => "traits",
            Self::Stats => "stats",
            Self::Hidden => "hidden_stats",
            Self::Mastery => "mastery",
            Self::Positions => "positions",
            Self::Languages => "communication_languages",
            Self::Contracts => "contracts",
            Self::Team => "teams",
            Self::Staff => "staff",
            Self::Averages => "team_averages",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RecordSummary {
    pub kind: RecordKind,
    pub id: RecordId,
    pub name: String,
    pub subtitle: String,
    pub team_id: Option<RecordId>,
    pub region_id: Option<RecordId>,
    pub age: Option<i64>,
    pub rating: Option<f64>,
    pub potential: Option<i64>,
    pub salary: Option<f64>,
    pub contract_end: Option<String>,
    pub positions: Vec<String>,
    pub free_agent: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub section: Section,
    pub value: Value,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub editable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RecordDetail {
    pub summary: RecordSummary,
    pub fields: Vec<Field>,
    pub communication: Option<crate::communication::Communication>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct BrowseFilters {
    #[serde(default)]
    pub ids: Option<BTreeSet<RecordId>>,
    pub team: Option<RecordId>,
    pub region: Option<RecordId>,
    pub position: Option<String>,
    pub age_min: Option<i64>,
    pub age_max: Option<i64>,
    pub potential_min: Option<i64>,
    pub potential_max: Option<i64>,
    pub free_agents: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum BrowseSort {
    #[default]
    Name,
    Rating,
    Potential,
    Salary,
    ContractEnd,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum EditScope {
    Ids(Vec<RecordId>),
    Roster(RecordId),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SectionBatchAction {
    Max,
    Set(i64),
    Adjust(i64),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum OfferAction { Accept, ClearCooldown, LimitWage }

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Edit {
    pub kind: RecordKind,
    pub id: RecordId,
    pub key: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Change {
    pub name: String,
    pub label: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Request {
    List { kind: RecordKind, query: String, page: usize },
    Browse { kind: RecordKind, query: String, page: usize, #[serde(default)] page_size: Option<usize>, filters: BrowseFilters,
        sort: BrowseSort, selected: Vec<RecordId> },
    Detail { kind: RecordKind, id: RecordId },
    Preview { edits: Vec<Edit> },
    BulkPreview { kind: RecordKind, ids: Vec<RecordId>, key: String, after: Value },
    SectionPreview { kind: RecordKind, scope: EditScope, section: Section, action: SectionBatchAction },
    MasteryPreview { scope: EditScope, keys: Vec<String>, action: SectionBatchAction },
    SalaryPreview { min: Option<i64>, max: Option<i64> },
    ScopedSalaryPreview { min: Option<i64>, max: Option<i64>, scope: Option<EditScope> },
    GetSigningPolicy,
    SetSigningPolicy(Option<crate::signing_policy::SigningPolicy>),
    TransferPreview { athlete: RecordId, team: RecordId },
    OfferPreview { athlete: RecordId, action: OfferAction },
    ReleasePreview { kind: RecordKind, id: RecordId },
    StaffMovePreview { staff: RecordId, team: RecordId },
    PaidTransferPreview { athlete: RecordId, team: RecordId, fee: f64 },
    PreviewPage { token: u64, page: usize },
    Apply { token: u64 },
    Undo,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Response {
    List {
        kind: RecordKind,
        query: String,
        page: usize,
        pages: usize,
        total: usize,
        records: Vec<RecordSummary>,
    },
    Browse {
        kind: RecordKind,
        query: String,
        page: usize,
        pages: usize,
        total: usize,
        records: Vec<RecordSummary>,
        hidden_selected: usize,
    },
    Detail(RecordDetail),
    Preview { token: u64, page: usize, pages: usize, total: usize, affected: usize, changes: Vec<Change> },
    Applied { count: usize },
    SigningPolicy(Option<crate::signing_policy::SigningPolicy>),
    Error(String),
}

#[derive(Deserialize, Serialize)]
struct Envelope {
    local_key: [u8; 32],
    request: Request,
}

fn local_key() -> Option<[u8; 32]> {
    static KEY: OnceLock<Option<[u8; 32]>> = OnceLock::new();
    *KEY.get_or_init(|| {
        let mut key = [0; 32];
        getrandom::fill(&mut key).ok()?;
        Some(key)
    })
}

// The local client and its in-process career server share this capability.
// Remote peers have their own capability and cannot write this server's records.
pub fn encode_request(request: &Request) -> Option<Vec<u8>> {
    #[derive(Serialize)]
    struct BorrowedEnvelope<'a> {
        local_key: [u8; 32],
        request: &'a Request,
    }

    let envelope = BorrowedEnvelope { local_key: local_key()?, request };
    let bytes = serde_json::to_vec(&envelope).ok()?;
    (bytes.len() <= MAX_COMMAND_BYTES).then_some(bytes)
}

pub fn decode_request(bytes: &[u8]) -> Option<Request> {
    if bytes.len() > MAX_COMMAND_BYTES {
        return None;
    }
    let envelope: Envelope = serde_json::from_slice(bytes).ok()?;
    if Some(envelope.local_key) != local_key() {
        return None;
    }
    Some(envelope.request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_require_the_local_capability() {
        let bytes = encode_request(&Request::Undo).unwrap();
        assert!(matches!(decode_request(&bytes), Some(Request::Undo)));
        let mut envelope: Envelope = serde_json::from_slice(&bytes).unwrap();
        envelope.local_key[0] ^= 1;
        assert!(decode_request(&serde_json::to_vec(&envelope).unwrap()).is_none());
        assert!(decode_request(&vec![0; MAX_COMMAND_BYTES + 1]).is_none());
    }
}
