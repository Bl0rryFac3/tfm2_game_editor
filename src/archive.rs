//! Stable ABI 13 can expose league fixtures to a client while withholding all
//! Match documents. Read them on the host, only for the requested competition.
//! Never transmit replay data, match JSON, player identities or write authority.
use crate::economy::contract_date_only;
use mod_api_stable::{RecordKindV1 as K, StableServerCtx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub(crate) const LIMIT: usize = 384;
pub(crate) const UNAVAILABLE: &str = "p_archive_unavailable";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub league: usize,
    pub rows: Vec<ResultRow>,
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultRow {
    pub id: usize,
    pub date: String,
    pub winner: usize,
    pub loser: usize,
    pub won: u32,
    pub lost: u32,
    pub refs: usize,
}

impl Report {
    pub(crate) fn valid_for(&self, league: usize) -> bool {
        let mut seen = BTreeSet::new();
        self.league == league
            && self.rows.len() <= LIMIT
            && self.rows.iter().all(|r| {
                seen.insert(r.id)
                    && r.won > r.lost
                    && r.winner != r.loser
                    && contract_date_only(&r.date) == Some(r.date.as_str())
            })
    }
}

fn number(v: &Value) -> Option<usize> {
    v.as_u64()?.try_into().ok()
}

pub(crate) fn completed(id: usize, m: &Value) -> Option<ResultRow> {
    let end = &m["running_state"]["End"];
    let winner = number(&end["winner"])?;
    let loser = number(&end["loser"])?;
    let a = u32::try_from(end["team1_score"].as_u64()?).ok()?;
    let b = u32::try_from(end["team2_score"].as_u64()?).ok()?;
    if number(&m["id"])? != id
        || winner == loser
        || a == b
        || m.get("need_win")
            .is_some_and(|v| v.as_u64() != Some(a.max(b) as u64))
    {
        return None;
    }
    // Resolved fixtures carry both Normal IDs. Check the score orientation
    // before displaying a winner-first result, including team two victories.
    let (first, second) = if a > b {
        (winner, loser)
    } else {
        (loser, winner)
    };
    for (key, team) in [("team1", first), ("team2", second)] {
        if let Some(side) = m.get(key) {
            if number(&side["Normal"]) != Some(team) {
                return None;
            }
        }
    }
    Some(ResultRow {
        id,
        date: contract_date_only(m["date"].as_str()?)?.to_owned(),
        winner,
        loser,
        won: a.max(b),
        lost: a.min(b),
        refs: m["replays"].as_array()?.len(),
    })
}

pub(crate) fn read(ctx: &StableServerCtx<'_>, league: usize) -> Result<Report, String> {
    let get = |k, id| serde_json::from_str::<Value>(&ctx.record_get_json(k, id, "")?).ok();
    if !ctx.record_ids(K::LeagueCompetition).contains(&league) {
        return Err(UNAVAILABLE.into());
    }
    let doc = get(K::LeagueCompetition, league).ok_or(UNAVAILABLE)?;
    summarize(league, &doc, |id| get(K::Match, id))
}

fn summarize(
    league: usize,
    doc: &Value,
    mut get: impl FnMut(usize) -> Option<Value>,
) -> Result<Report, String> {
    if number(&doc["id"]) != Some(league) {
        return Err(UNAVAILABLE.into());
    }
    let mut report = Report {
        league,
        rows: Vec::new(),
        partial: false,
    };
    let mut seen = BTreeSet::new();
    'scan: for field in ["playoffs", "matches"] {
        let Some(ids) = doc[field].as_array() else {
            report.partial = true;
            continue;
        };
        for raw in ids {
            let Some(id) = number(raw) else {
                report.partial = true;
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            if seen.len() > LIMIT {
                report.partial = true;
                break 'scan;
            }
            let Some(m) = get(id) else {
                report.partial = true;
                continue;
            };
            if number(&m["id"]) == Some(id) && m["running_state"] == "Wait" {
                continue;
            }
            match completed(id, &m) {
                Some(row) => report.rows.push(row),
                None => report.partial = true,
            }
        }
    }
    report
        .rows
        .sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ended(id: usize) -> Value {
        json!({"id":id,"date":"2026-02-11T16:00:00","team1":{"Normal":5},"team2":{"Normal":1},
            "need_win":3, "replays":[{"private":"example"}],
            "running_state":{"End":{"winner":1,"loser":5,"team1_score":2,"team2_score":3}}})
    }

    #[test]
    fn host_reads_only_the_selected_league_once_per_fixture() {
        let doc = json!({"id":4,"matches":[4,5,6],"playoffs":[6,7]});
        let mut read = Vec::new();
        let result = summarize(4, &doc, |id| {
            read.push(id);
            Some(if id == 4 {
                json!({"id":4,"running_state":"Wait"})
            } else {
                ended(id)
            })
        })
        .unwrap();
        assert_eq!(read, [6, 7, 4, 5]);
        assert!(!result.partial);
        assert_eq!(
            result.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            [7, 6, 5]
        );
        let row = &result.rows[0];
        assert_eq!(
            (row.winner, row.loser, row.won, row.lost, row.refs),
            (1, 5, 3, 2, 1)
        );
        assert!(!serde_json::to_string(&result).unwrap().contains("private"));
        assert!(summarize(5, &doc, |_| panic!()).is_err());
    }

    #[test]
    fn archive_cap_is_applied_before_host_reads_and_indicates_truncation() {
        let doc = json!({"id":0,"matches":(0..500).collect::<Vec<_>>(),"playoffs":[499]});
        let mut n = 0;
        let mut result = summarize(0, &doc, |id| {
            n += 1;
            Some(ended(id))
        })
        .unwrap();
        assert_eq!(n, LIMIT);
        assert!(result.partial && result.valid_for(0));
        assert_eq!(result.rows[0].id, 499);
        assert!(serde_json::to_vec(&result).unwrap().len() < 64 * 1024);
        result.rows.push(ended_row(500));
        assert!(!result.valid_for(0));
    }

    fn ended_row(id: usize) -> ResultRow {
        completed(id, &ended(id)).unwrap()
    }

    #[test]
    fn missing_or_inconsistent_data_never_looks_like_a_clean_empty_season() {
        let doc = json!({"id":2, "matches":[1,2,3,"unknown",7], "playoffs":[]});
        let result = summarize(2, &doc, |id| match id {
            1 => None,
            2 => Some(ended(20)),
            3 => Some(json!({"id":3,"running_state":"Wait"})),
            _ => Some(ended(id)),
        })
        .unwrap();
        assert!(result.partial);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].id, 7);
        for (path, bad) in [
            ("/team1/Normal", json!(1)),
            ("/team2/Normal", json!(5)),
            ("/running_state/End/team1_score", json!(3)),
            ("/running_state/End/team2_score", json!(4)),
            ("/running_state/End/loser", json!(1)),
            ("/replays", json!(false)),
            ("/date", json!("bad")),
        ] {
            let mut broken = ended(3);
            *broken.pointer_mut(path).unwrap() = bad;
            assert!(completed(3, &broken).is_none(), "{path}");
        }
    }

    #[test]
    fn stale_league_duplicate_and_invalid_response_rows_are_rejected() {
        let mut report = Report {
            league: 1,
            rows: vec![ended_row(0)],
            partial: false,
        };
        assert!(!report.valid_for(2));
        report.rows.push(ended_row(0));
        assert!(!report.valid_for(1));
        report.rows.pop();
        report.rows[0].date = "2026-02-29".to_owned();
        assert!(!report.valid_for(1));
    }
}
