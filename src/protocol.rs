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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retirement_year: Option<u16>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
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

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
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

pub const OFFICE_ROWS:usize=9;
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct Subject(pub RecordKind,pub usize);
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub enum OfficeScope { One, Checked(Vec<usize>), Club(usize) }
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub enum OfficeTask { Fields(Vec<Edit>), Section(SectionBatchAction),
    // None selects the twelve standard stats. Champions always use explicit keys.
    PlayerRule {champions:Option<Vec<String>>,action:SectionBatchAction}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct OfficePlan {pub subject:Subject,pub ticket:u64,pub scope:OfficeScope,pub task:OfficeTask}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct OfficeLine {pub floor:Option<i64>,pub edit:Edit,pub name:String,pub label:String}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct OfficeReview {pub subject:Subject,pub ticket:u64,pub token:u64,pub page:usize,pub total:usize,pub affected:usize,pub scoped:usize,pub lines:Vec<OfficeLine>}
impl OfficeReview {
    pub fn last(&self)->usize {self.total.saturating_sub(1)/OFFICE_ROWS}
    pub fn needs_ack(&self,plan:&OfficePlan)->bool {
        self.last()>0 || !matches!(plan.scope,OfficeScope::One) || !matches!(plan.task,OfficeTask::Fields(_))
    }
}

/// Echo every identity and the exact fee at both review and confirmation.
/// Only an absent destination represents release.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct MovePlan {
    pub player: RecordId,
    pub source: Option<RecordId>,
    pub destination: Option<(RecordId, String)>,
    pub fee: f64,
}
/// A read-only view of the exact agreement used by both negotiation screens.
/// Never infer the negotiating club from the player’s employer.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct OfferContext {
    pub athlete: RecordId,
    pub owner: Option<RecordId>,
    pub agreement: Value,
    pub policy: Option<crate::signing_policy::SigningPolicy>,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Request {
    Support(usize,crate::support::Command),
    OfferRead { athlete: RecordId },
    WorkspaceTransfer { basis: Box<OfferContext>, team: RecordId, fee: Option<f64> },
    OfficeRead(Subject),
    OfficePreview(Box<OfficePlan>),
    OfficePage { token:u64, page:usize },
    OfficeConfirm { token:u64, plan:Box<OfficePlan>, acknowledged:bool },
    OfficeUndo { token:u64, subject:Subject, count:usize },
    Group(Vec<usize>),
    GroupPreview(Box<crate::bulk::Plan>),
    GroupPage {token:u64,page:usize},
    GroupConfirm {token:u64,plan:Box<crate::bulk::Plan>},
    GroupUndo {token:u64,ids:Vec<usize>},
    StaffCard(crate::staff::Selection),
    StaffDestinations { staff:RecordId },
    StaffPreview(Box<crate::staff::Plan>),
    StaffConfirm { token:u64, plan:Box<crate::staff::Plan> },
    StaffUndo { staff:RecordId, token:u64 },
    Club { team: RecordId },
    ClubDraft { baseline: Box<crate::club::Accounts>, inputs: [f64; 2] },
    ClubUndo { team: RecordId, token: u64 },
    Archive { league: RecordId },
    Fixtures { player: RecordId },
    RosterClubs { player: RecordId },
    RosterMove { plan: MovePlan, agreement: Value },
    ConfirmMove { token: u64, plan: MovePlan },
    RosterClauses { #[serde(default)] fixture: Option<crate::fixtures::Game>, player: RecordId, club: RecordId, agreement: Value, edits: Vec<Edit> },
    ClubOffer { athlete: RecordId, club: RecordId, agreement: Value, action: OfferAction, policy: Option<crate::signing_policy::SigningPolicy> },
    ComparePolicy { expected: Option<crate::signing_policy::SigningPolicy>, next: Option<crate::signing_policy::SigningPolicy> },
    WageUndo { token: u64 },
    RosterDraft { player: RecordId, club: Option<RecordId>, agreement: Value, edits: Vec<Edit>, floors: Vec<(String, Option<u16>)> },
    RosterPage { token: u64, page: usize },
    Roster { player: Option<usize>, club: Option<usize>, #[serde(default)] navigating: bool },
    List { kind: RecordKind, query: String, page: usize },
    Browse { #[serde(default)] refresh: bool, kind: RecordKind, query: String, page: usize, #[serde(default)] page_size: Option<usize>, filters: BrowseFilters,
        sort: BrowseSort, selected: Vec<RecordId> },
    Detail { kind: RecordKind, id: RecordId },
    Preview { edits: Vec<Edit> },
    DraftPreview { drafts: Vec<(Edit, Option<RecordId>)> },
    BulkPreview { kind: RecordKind, ids: Vec<RecordId>, key: String, after: Value },
    SectionPreview { kind: RecordKind, scope: EditScope, section: Section, action: SectionBatchAction },
    MasteryPreview { scope: EditScope, keys: Vec<String>, action: SectionBatchAction },
    SalaryPreview { min: Option<i64>, max: Option<i64> },
    ScopedSalaryPreview { min: Option<i64>, max: Option<i64>, scope: Option<EditScope> },
    RenewalPreview { min: Option<i64>, max: Option<i64>, scope: Option<EditScope> },
    GetSigningPolicy,
    SetSigningPolicy(Option<crate::signing_policy::SigningPolicy>),
    TransferPreview { athlete: RecordId, team: RecordId },
    OfferPreview { athlete: RecordId, action: OfferAction },
    ReleasePreview { kind: RecordKind, id: RecordId },
    WorkspaceStaff { staff: RecordId, employer: RecordId, team: RecordId },
    StaffMovePreview { staff: RecordId, team: RecordId },
    PaidTransferPreview { athlete: RecordId, team: RecordId, fee: f64 },
    PreviewPage { token: u64, page: usize },
    Apply { token: u64 },
    ConfirmReview { token: u64 },
    RosterUndo { player: RecordId, token: u64 },
    Undo,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Response {
    Support(Box<crate::support::Panel>),
    OfferInfo(Box<OfferContext>),
    OfficeCard { ticket:u64, detail:Box<RecordDetail> },
    OfficeReview(Box<OfficeReview>),
    Group(Vec<crate::bulk::Player>),
    GroupReview {token:u64,page:usize,total:usize,cells:Vec<crate::bulk::Cell>},
    StaffCard(Box<crate::staff::Report>),
    StaffDestinations { staff:RecordId, clubs:Vec<crate::staff::Club> },
    StaffReview { token:u64, plan:Box<crate::staff::Plan> },
    Club(Box<crate::club::Report>),
    ClubReview { team: RecordId, token: u64, edits: Vec<Edit> },
    Archive(crate::archive::Report),
    Fixtures { player: RecordId, games: Vec<crate::fixtures::Game> },
    RosterClubs { player: RecordId, clubs: Vec<(RecordId, String)> },
    RosterQuote { token: u64, plan: MovePlan, changes: Vec<Change>, policy: Option<crate::signing_policy::SigningPolicy> },
    RosterReview { token: u64, page: usize, total: usize, edits: Vec<Edit> },
    Roster(Box<crate::roster::Snapshot>),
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
    serial: u64,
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
pub fn encode_request(request: &Request) -> Result<(u64, Vec<u8>), &'static str> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    #[derive(Serialize)]
    struct BorrowedEnvelope<'a> {
        serial: u64,
        local_key: [u8; 32],
        request: &'a Request,
    }

    // Stop serializing at the wire limit. Never split an atomic review into independent applies.
    let envelope = BorrowedEnvelope { serial, local_key: local_key().ok_or("connection_error")?, request };
    let mut out = LimitedWriter::default();
    serde_json::to_writer(&mut out, &envelope).map_err(|_| {
        if out.full { "request_too_large" } else { "connection_error" }
    })?;
    Ok((serial, out.bytes))
}

#[derive(Default)]
struct LimitedWriter {
    bytes: Vec<u8>,
    full: bool,
}

impl std::io::Write for LimitedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_COMMAND_BYTES - self.bytes.len() {
            self.full = true;
            return Err(std::io::Error::other("request_too_large"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WriteKind {
    Edit, Undo, Transfer, Release, StaffMove, Offer,
}

/// A bounded summary of the operation consumed by the server. For a multi-edit
/// only the first change is sent. A quoted fee is not a verified cash delta.
#[derive(Debug, Serialize, Deserialize)]
pub struct WriteReport {
    pub kind: WriteKind,
    pub subject: Option<(RecordKind, RecordId)>,
    pub affected: usize,
    pub first: Option<Change>,
    pub destination: Option<RecordId>,
    pub quoted_fee: Option<f64>,
    pub employer_checked: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Box<WriteReport>>,
    pub serial: u64,
    pub response: Response,
}

pub fn decode_request(bytes: &[u8]) -> Option<(u64, Request)> {
    if bytes.len() > MAX_COMMAND_BYTES {
        return None;
    }
    let envelope: Envelope = serde_json::from_slice(bytes).ok()?;
    if Some(envelope.local_key) != local_key() {
        return None;
    }
    Some((envelope.serial, envelope.request))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_wire_boundary_and_utf8_oversize_fail_closed() {
        use std::io::Write;
        let mut w = LimitedWriter::default();
        w.write_all(&vec![0; MAX_COMMAND_BYTES]).unwrap();
        assert!(!w.full);
        assert!(w.write_all(b"x").is_err() && w.full);
        let query = "한".repeat(MAX_COMMAND_BYTES / 3);
        let large = Request::List { kind: RecordKind::Athlete, query, page: 0 };
        assert_eq!(encode_request(&large).unwrap_err(), "request_too_large");
        let edit = Edit { kind: RecordKind::Athlete, id: 1, key: "stat.last_hit".into(),
            before: Value::from(1), after: Value::from(2) };
        let draft = Request::Preview { edits: vec![edit; 2500] };
        assert_eq!(encode_request(&draft).unwrap_err(), "request_too_large");
        let (a, _) = encode_request(&Request::Undo).unwrap();
        let (b, _) = encode_request(&Request::Undo).unwrap();
        assert_ne!(a,b);
    }

    #[test]
    fn requests_require_the_local_capability() {
        let (serial, bytes) = encode_request(&Request::Undo).unwrap();
        assert!(matches!(decode_request(&bytes), Some((id, Request::Undo)) if id == serial));
        let mut envelope: Envelope = serde_json::from_slice(&bytes).unwrap();
        envelope.local_key[0] ^= 1;
        assert!(decode_request(&serde_json::to_vec(&envelope).unwrap()).is_none());
        assert!(decode_request(&vec![0; MAX_COMMAND_BYTES + 1]).is_none());
    }
}
