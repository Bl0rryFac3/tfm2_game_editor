use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};
use std::time::Instant;

use crate::protocol::{BrowseFilters, BrowseSort, RecordId, RecordSummary};

// One result per roster snapshot. New queries replace it. Expiry, edits and
// management ticks discard the owning index, including both lookup tables.
struct SearchResult {
    query: String,
    filters: BrowseFilters,
    sort: BrowseSort,
    rows: Vec<usize>,
    matching_ids: OnceCell<HashSet<RecordId>>,
}

pub(crate) struct BrowsePage {
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub records: Vec<RecordSummary>,
    pub hidden_selected: usize,
}

pub(crate) struct RosterIndex {
    last: Option<SearchResult>,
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
            last: None,
            read_at: Instant::now(),
            records,
            normalized,
            rating: OnceCell::new(),
            potential: OnceCell::new(),
            salary: OnceCell::new(),
            contract_end: OnceCell::new(),
        }
    }

    pub(crate) fn page(
        &mut self,
        query: &str,
        filters: &BrowseFilters,
        sort: BrowseSort,
        requested: usize,
        size: usize,
        selected: &BTreeSet<RecordId>,
    ) -> BrowsePage {
        let query = query.trim().to_lowercase();
        if self
            .last
            .as_ref()
            .is_none_or(|last| last.query != query || last.filters != *filters || last.sort != sort)
        {
            let id = query
                .strip_prefix('#')
                .unwrap_or(&query)
                .parse::<RecordId>()
                .ok();
            // Parse once per query, never for each page or record. A malformed
            // explicit list must not silently select a partial set of targets.
            let ids = query.strip_prefix("id:").map(|s| {
                s.split(',').map(|x| {
                    let v=x.trim();
                    (!v.is_empty() && v.bytes().all(|b|b.is_ascii_digit())).then(|| v.parse::<RecordId>().ok()).flatten()
                }).collect::<Option<BTreeSet<_>>>().unwrap_or_default()
            });
            let name = query.strip_prefix("name:").map(str::trim);
            let team = query.strip_prefix("team:").map(str::trim);
            let matches = |&i: &usize| {
                let row = &self.records[i];
                let hit = if let Some(set)=&ids {
                    set.contains(&row.id)
                } else if let Some(q)=name {
                    !q.is_empty() && self.normalized[i].split_once('\n').is_some_and(|(s,_)|s.contains(q))
                } else if let Some(q)=team {
                    row.team_id.is_some() && !q.is_empty() && if let Some(num)=q.strip_prefix('#'){
                        num.parse::<RecordId>().is_ok_and(|n|Some(n)==row.team_id)
                    }else{self.normalized[i].split_once('\n').is_some_and(|(_,s)|s.contains(q))}
                } else {
                    id == Some(row.id) || self.normalized[i].contains(&query)
                };
                hit && filters.matches(row)
            };
            let rows = match self.order(sort) {
                Some(order) => order.iter().copied().filter(matches).collect(),
                None => (0..self.records.len()).filter(matches).collect(),
            };
            self.last = Some(SearchResult {
                query,
                filters: filters.clone(),
                sort,
                rows,
                matching_ids: OnceCell::new(),
            });
        }
        let result = self.last.as_ref().expect("search initialized above");
        let total = result.rows.len();
        let size = size.clamp(1, 32);
        let (page, pages, offset) = crate::server::page_range(total, requested, size);
        let records = result.rows[offset..total.min(offset + size)]
            .iter()
            .map(|&i| self.records[i].clone())
            .collect();
        // Hidden means missing from the entire filtered pool, not just this page.
        let hidden_selected = if selected.is_empty() {
            0
        } else {
            let ids = result
                .matching_ids
                .get_or_init(|| result.rows.iter().map(|&i| self.records[i].id).collect());
            selected.iter().filter(|&id| !ids.contains(id)).count()
        };
        BrowsePage {
            page,
            pages,
            total,
            records,
            hidden_selected,
        }
    }

    // Priority 12 reference implementation for parity and timing checks.
    #[cfg(test)]
    fn matching(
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
    fn explicit_lists_are_exact_filtered_deduplicated_and_paged() {
        let mut pool=fixture(120);
        let get=|p:&mut RosterIndex,q:&str,page:usize|p.page(q,&BrowseFilters::default(),BrowseSort::Name,page,2,&BTreeSet::from([1,9,11]));
        let first=get(&mut pool,"ID:1,11, 101,1",0);
        assert_eq!(first.total,3);
        assert_eq!(first.hidden_selected,1);
        assert_eq!(first.records.iter().map(|r|r.id).collect::<Vec<_>>(),[1,11]);
        assert_eq!(get(&mut pool,"ID:1,11, 101,1",1).records[0].id,101);
        for bad in ["id:1,","id:","id:3,4a","id:3,+5","id:1,2,9999999999999999999999999"]{
            assert_eq!(get(&mut pool,bad,0).total,0)
        }
        let f=BrowseFilters{team:Some(1), ..Default::default()};
        assert_eq!(pool.page("id:1,2,3",&f,BrowseSort::Name,0,5,&BTreeSet::new()).total,1);
    }

    #[test]
    fn club_and_name_queries_use_separate_fields() {
        let mut pool=fixture(40);
        for (q,expected) in [("TEAM:#1",3),("team:team 01",3),("team:#0",2),("name:Team 01",0),("NAME:Player 0001",1),("team:Player",0),("team:",0)]{
            assert_eq!(pool.page(q,&BrowseFilters::default(),BrowseSort::Name,0,32,&BTreeSet::new()).total,expected,"{q}");
        }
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

    #[test]
    fn changing_query_filters_order_or_selection_matches_uncached_pages() {
        let mut index = fixture(181);
        let selected = BTreeSet::from([1, 4, 13, 150, 999]);
        let empty = BTreeSet::new();
        for sort in SORTS {
            for query in ["", "  TEAM 0 ", "#4", "Player", "unknown"] {
                for filters in [
                    BrowseFilters::default(),
                    BrowseFilters {
                        region: Some(3),
                        age_min: Some(20),
                        ..Default::default()
                    },
                    BrowseFilters {
                        ids: Some([1, 4, 150].into()),
                        ..Default::default()
                    },
                    BrowseFilters {
                        ids: Some([4, 13].into()),
                        ..Default::default()
                    },
                    BrowseFilters {
                        position: Some("mid".into()),
                        free_agents: true,
                        ..Default::default()
                    },
                ] {
                    let expected: Vec<_> = index
                        .matching(query, &filters, sort)
                        .iter()
                        .map(|row| row.id)
                        .collect();
                    for (requested, size, checks) in [
                        (0, 12, &empty),
                        (1, 1, &selected),
                        (usize::MAX, 70, &selected),
                        (0, 0, &empty),
                    ] {
                        let result = index.page(query, &filters, sort, requested, size, checks);
                        let size = size.clamp(1, 32);
                        let pages = expected.len().div_ceil(size).max(1);
                        let page = requested.min(pages - 1);
                        assert_eq!(
                            (result.total, result.page, result.pages),
                            (expected.len(), page, pages)
                        );
                        assert_eq!(
                            result.hidden_selected,
                            checks.iter().filter(|id| !expected.contains(id)).count()
                        );
                        assert!(result.records.iter().map(|r| r.id).eq(expected
                            .iter()
                            .copied()
                            .skip(size * page)
                            .take(size)));
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_last_search_is_retained_and_membership_is_lazy() {
        let mut index = fixture(512);
        let filters = BrowseFilters::default();
        let browse = |index: &mut RosterIndex, query, page, checks: BTreeSet<_>| {
            index.page(query, &filters, BrowseSort::Salary, page, 12, &checks)
        };
        browse(&mut index, "PLAYER ", 0, BTreeSet::new());
        let last = index.last.as_ref().unwrap();
        let rows = last.rows.as_ptr();
        assert!(last.matching_ids.get().is_none());
        assert_eq!(
            browse(&mut index, " player", 9, [5, 999].into()).hidden_selected,
            1
        );
        let last = index.last.as_ref().unwrap();
        assert_eq!(rows, last.rows.as_ptr());
        assert_eq!(last.matching_ids.get().unwrap().len(), 512);
        assert_eq!(
            browse(&mut index, "#7", 0, [5, 7].into()).hidden_selected,
            1
        );
        assert_eq!(index.last.as_ref().unwrap().rows, vec![7]);
    }

    #[test]
    #[ignore = "synthetic large-roster repeated page timing"]
    fn benchmark_repeated_page_search() {
        for size in [2_097, 10_000, 50_000] {
            let mut index = fixture(size);
            for filtered in [false, true] {
                let filters = BrowseFilters {
                    age_min: filtered.then_some(23),
                    ..Default::default()
                };
                let query = if filtered { "Team 0" } else { "" };
                let selected = if filtered {
                    BTreeSet::from([1, 17, 33, 87, 109, 304, 506, 823])
                } else {
                    BTreeSet::new()
                };
                let sort = BrowseSort::Potential;
                let mut run = |cached: bool, page| {
                    if cached {
                        index.page(query, &filters, sort, page, PAGE_SIZE, &selected)
                    } else {
                        let matches = index.matching(query, &filters, sort);
                        let visible = matches
                            .iter()
                            .filter(|row| selected.contains(&row.id))
                            .count();
                        let hidden_selected = selected.len().saturating_sub(visible);
                        let total = matches.len();
                        let (page, pages, offset) =
                            crate::server::page_range(total, page, PAGE_SIZE);
                        let records = matches
                            .into_iter()
                            .skip(offset)
                            .take(PAGE_SIZE)
                            .cloned()
                            .collect();
                        BrowsePage {
                            page,
                            pages,
                            total,
                            records,
                            hidden_selected,
                        }
                    }
                };
                for p in [0, 1, 11, 29, usize::MAX] {
                    let a = run(false, p);
                    let b = run(true, p);
                    assert_eq!(
                        (a.total, a.page, a.pages, a.hidden_selected),
                        (b.total, b.page, b.pages, b.hidden_selected)
                    );
                    assert_eq!(
                        serde_json::to_value(&a.records).unwrap(),
                        serde_json::to_value(&b.records).unwrap()
                    );
                }
                let mut sample = |cached| {
                    let begin = Instant::now();
                    for p in 0..30 {
                        black_box(run(cached, p));
                    }
                    begin.elapsed() / 30
                };
                let mut baseline = Vec::new();
                let mut cached = Vec::new();
                for round in 0..9 {
                    if round % 2 == 0 {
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
                    "pages size={size} filtered={filtered} before_ns={} after_ns={}",
                    baseline[4].as_nanos(),
                    cached[4].as_nanos()
                );
            }
        }
    }
}
