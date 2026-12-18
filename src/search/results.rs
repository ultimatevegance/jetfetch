use super::{Entry, MAX_RESULTS, Page, Source};
use crate::feeds::Resolution;
use std::{cmp::Ordering, collections::HashSet};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    #[default]
    Relevance,
    Size,
    Seeds,
    Leechers,
}

pub struct Group {
    pub label: String,
    pub entries: Vec<Entry>,
    pub matching: usize,
    pub next: Option<u64>,
    pub pending: bool,
    pub failed: bool,
}

#[derive(Default)]
pub struct Results {
    pub query: String,
    pub groups: Vec<Group>,
    pub filter: Option<usize>,
    pub resolution: Option<Resolution>,
    pub has_video: bool,
    pub order: Order,
    pub descending: bool,
    pub rows: Vec<(usize, usize)>,
    pub total: usize,
}

fn key(item: &Entry) -> &str {
    item.hash.as_deref().unwrap_or(&item.target)
}

impl Results {
    pub fn new(query: String, sources: &[Source]) -> Self {
        let mut custom = 0;
        let groups = sources
            .iter()
            .map(|source| {
                let mut label = source.label();
                if matches!(source, Source::Torznab(_)) {
                    custom += 1;
                    label = format!("{custom} · {label}");
                }
                Group {
                    label,
                    entries: Vec::new(),
                    matching: 0,
                    next: Some(0),
                    pending: false,
                    failed: false,
                }
            })
            .collect();
        Self {
            query,
            groups,
            ..Default::default()
        }
    }

    pub fn finish(&mut self, index: usize, result: anyhow::Result<Page>) {
        let group = &mut self.groups[index];
        group.pending = false;
        group.failed = result.is_err();
        if let Ok(page) = result {
            let before = group.entries.len();
            let mut seen: HashSet<_> = group.entries.iter().map(|e| key(e).to_owned()).collect();
            group.entries.extend(
                page.entries
                    .into_iter()
                    .filter(|item| seen.insert(key(item).to_owned()))
                    .take(MAX_RESULTS - before),
            );
            // Some endpoints ignore the offset. Stop offering a page that
            // contains no new results, even if it claims there is more.
            group.next = if group.entries.len() > before && group.entries.len() < MAX_RESULTS {
                page.next
            } else {
                None
            };
            self.rebuild();
        }
    }

    pub fn sort(&mut self, order: Order) {
        self.descending = self.order != order || !self.descending;
        self.order = order;
        self.rebuild();
    }

    pub fn filter(&mut self, index: Option<usize>) {
        self.filter = index;
        self.rebuild();
    }

    pub fn set_resolution(&mut self, resolution: Option<Resolution>) {
        self.resolution = resolution;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        // Stable source priority, independent of which request finished first.
        // A source-specific view keeps its own copy of a cross-site duplicate.
        let mut seen = HashSet::new();
        self.rows.clear();
        self.has_video = false;
        for (i, group) in self.groups.iter_mut().enumerate() {
            group.matching = 0;
            for (j, entry) in group.entries.iter().enumerate() {
                let resolution = entry.resolution();
                self.has_video |= resolution.is_some();
                if self.resolution.is_some() && resolution != self.resolution {
                    continue;
                }
                group.matching += 1;
                let first = seen.insert(key(entry));
                if self.filter.map_or(first, |selected| selected == i) {
                    self.rows.push((i, j));
                }
            }
        }
        self.total = seen.len();
        if self.order == Order::Relevance {
            // Interleave each provider's best matches, favoring title matches.
            let phrase = self.query.to_lowercase();
            self.rows.sort_by_cached_key(|&(i, j)| {
                let title = self.groups[i].entries[j].title.to_lowercase();
                (!title.starts_with(&phrase), !title.contains(&phrase), j, i)
            });
        } else {
            let value = |&(i, j): &(usize, usize)| {
                let item = &self.groups[i].entries[j];
                match self.order {
                    Order::Size => item.size,
                    Order::Seeds => item.seeders,
                    Order::Leechers => item.leechers,
                    Order::Relevance => unreachable!(),
                }
            };
            self.rows.sort_by(|a, b| match (value(a), value(b)) {
                (Some(a), Some(b)) if self.descending => b.cmp(&a),
                (Some(a), Some(b)) => a.cmp(&b),
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (None, None) => Ordering::Equal,
            });
        }
    }
}
