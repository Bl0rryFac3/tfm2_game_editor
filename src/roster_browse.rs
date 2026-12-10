use std::cell::OnceCell;
use std::cmp::Ordering;
use std::time::Instant;

use crate::protocol::{BrowseFilters, BrowseSort, RecordId, RecordSummary};

pub(crate) struct RosterIndex {
    pub(crate) read_at: Instant,
    pub(crate) records: Vec<RecordSummary>,
    normalized: Vec<String>,
    rating: OnceCell<Vec<usize>>,
    potential: OnceCell<Vec<usize>>,
    salary: OnceCell<Vec<usize>>,
    contract_end: OnceCell<Vec<usize>>,
}

impl RosterIndex {
    pub(crate) fn new(records: Vec<RecordSummary>) -> Self {
        let normalized = records
            .iter()
            .map(|row| {
                format!(
                    "{}\n{}",
                    row.name.to_lowercase(),
                    row.subtitle.to_lowercase()
                )
            })
            .collect();
        Self {
            read_at: Instant::now(),
            records,
            normalized,
            rating: OnceCell::new(),
            potential: OnceCell::new(),
            salary: OnceCell::new(),
            contract_end: OnceCell::new(),
        }
    }

    pub(crate) fn matching(
        &self,
        query: &str,
        filters: &BrowseFilters,
        sort: BrowseSort,
    ) -> Vec<&RecordSummary> {
        let query = query.trim().to_lowercase();
        let id = query
            .strip_prefix('#')
            .unwrap_or(&query)
            .parse::<RecordId>()
            .ok();
        let matches = |index: &usize| {
            let row = &self.records[*index];
            (id == Some(row.id) || self.normalized[*index].contains(&query)) && filters.matches(row)
        };
        let record = |index| &self.records[index];
        match self.order(sort) {
            Some(order) => order.iter().copied().filter(matches).map(record).collect(),
            None => (0..self.records.len())
                .filter(matches)
                .map(record)
                .collect(),
        }
    }

    fn order(&self, sort: BrowseSort) -> Option<&[usize]> {
        let cache = match sort {
            BrowseSort::Name => return None, // The source records are already name sorted.
            BrowseSort::Rating => &self.rating,
            BrowseSort::Potential => &self.potential,
            BrowseSort::Salary => &self.salary,
            BrowseSort::ContractEnd => &self.contract_end,
        };
        Some(cache.get_or_init(|| {
            let mut order: Vec<_> = (0..self.records.len()).collect();
            // Stable sorting keeps the source order for tied or missing values.
            order.sort_by(|left, right| compare(&self.records[*left], &self.records[*right], sort));
            order
        }))
    }
}

fn compare(left: &RecordSummary, right: &RecordSummary, sort: BrowseSort) -> Ordering {
    match sort {
        BrowseSort::Name => Ordering::Equal,
        BrowseSort::Rating => right
            .rating
            .partial_cmp(&left.rating)
            .unwrap_or(Ordering::Equal),
        BrowseSort::Potential => right.potential.cmp(&left.potential),
        BrowseSort::Salary => right
            .salary
            .partial_cmp(&left.salary)
            .unwrap_or(Ordering::Equal),
        BrowseSort::ContractEnd => right.contract_end.cmp(&left.contract_end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{RecordKind, PAGE_SIZE};
    use std::cmp::Reverse;
    use std::hint::black_box;
    use std::time::Duration;

    const SORTS: [BrowseSort; 5] = [
        BrowseSort::Name,
        BrowseSort::Rating,
        BrowseSort::Potential,
        BrowseSort::Salary,
        BrowseSort::ContractEnd,
    ];

    fn legacy_matching<'a>(
        index: &'a RosterIndex,
        query: &str,
        filters: &BrowseFilters,
        sort: BrowseSort,
    ) -> Vec<&'a RecordSummary> {
        let query = query.trim().to_lowercase();
        let id = query
            .strip_prefix('#')
            .unwrap_or(&query)
            .parse::<RecordId>()
            .ok();
        let mut matches: Vec<_> = index
            .records
            .iter()
            .zip(&index.normalized)
            .filter(|(row, name)| {
                (id == Some(row.id) || name.contains(&query)) && filters.matches(row)
            })
            .map(|(row, _)| row)
            .collect();
        match sort {
            BrowseSort::Name => {}
            BrowseSort::Rating => matches.sort_by(|left, right| {
                right
                    .rating
                    .partial_cmp(&left.rating)
                    .unwrap_or(Ordering::Equal)
            }),
            BrowseSort::Potential => matches.sort_by_key(|row| Reverse(row.potential)),
            BrowseSort::Salary => matches.sort_by(|left, right| {
                right
                    .salary
                    .partial_cmp(&left.salary)
                    .unwrap_or(Ordering::Equal)
            }),
            BrowseSort::ContractEnd => {
                matches.sort_by(|left, right| right.contract_end.cmp(&left.contract_end))
            }
        }
        matches
    }

    fn fixture(size: usize) -> RosterIndex {
        let records = (0..size)
            .map(|id| {
                let team = id % 17;
                let value = ((id * 57) % 101) as i64;
                let free_agent = id % 13 == 0;
                RecordSummary {
                    kind: RecordKind::Athlete,
                    id,
                    name: format!("Player {id:04}"),
                    subtitle: format!("Team {team:02}"),
                    team_id: (!free_agent).then_some(team),
                    region_id: Some(id % 5),
                    age: Some((18 + id % 19) as i64),
                    rating: (id % 7 != 0).then_some(value as f64 + (id % 7) as f64 / 12.0),
                    potential: (id % 11 != 0).then_some(value),
                    salary: (!free_agent)
                        .then_some((2_000_000 + (id * 123_457) % 13_000_000) as f64),
                    contract_end: (!free_agent).then(|| format!("20{}-12-31", 27 + id % 4)),
                    positions: vec![if id % 3 == 0 { "mid" } else { "top" }.to_owned()],
                    free_agent,
                }
            })
            .collect();
        RosterIndex::new(records)
    }

    #[test]
    fn cached_orders_preserve_v02_results_for_filters_and_ties() {
        let index = fixture(181);
        let filters = [
            BrowseFilters::default(),
            BrowseFilters {
                team: Some(4),
                ..BrowseFilters::default()
            },
            BrowseFilters {
                region: Some(3),
                age_min: Some(21),
                ..BrowseFilters::default()
            },
            BrowseFilters {
                position: Some("top".into()),
                ..BrowseFilters::default()
            },
            BrowseFilters {
                potential_max: Some(42),
                free_agents: true,
                ..BrowseFilters::default()
            },
            BrowseFilters {
                ids: Some([0, 3, 98, 180].into_iter().collect()),
                ..BrowseFilters::default()
            },
        ];
        for sort in SORTS {
            for query in ["", "TEAM 0", "#3", "  player 00  ", "unknown"] {
                for filter in &filters {
                    let ids = |rows: Vec<&RecordSummary>| {
                        rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
                    };
                    assert_eq!(
                        ids(index.matching(query, filter, sort)),
                        ids(legacy_matching(&index, query, filter, sort))
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "timing benchmark for warm sorted editor pages"]
    fn benchmark_cached_sorted_browse() {
        let index = fixture(2_097);
        let filters = BrowseFilters::default();
        for sort in SORTS.into_iter().skip(1) {
            assert_eq!(
                index.matching("", &filters, sort).len(),
                index.records.len()
            );
            let sample = |warm: bool| {
                let start = Instant::now();
                for page in 0..30 {
                    let matches = if warm {
                        index.matching("", &filters, sort)
                    } else {
                        legacy_matching(&index, "", &filters, sort)
                    };
                    black_box(&matches[page * PAGE_SIZE..(page + 1) * PAGE_SIZE]);
                }
                start.elapsed() / 30
            };
            let mut baseline: Vec<Duration> = Vec::new();
            let mut cached: Vec<Duration> = Vec::new();
            for sample_number in 0..15 {
                if sample_number % 2 == 0 {
                    baseline.push(sample(false));
                    cached.push(sample(true));
                } else {
                    cached.push(sample(true));
                    baseline.push(sample(false));
                }
            }
            baseline.sort();
            cached.sort();
            eprintln!(
                "{sort:?} warm editor page (median of 15 × 30): baseline={:?}, cached={:?}",
                baseline[7], cached[7]
            );
        }
    }
}
