//! Torrent discovery is separate from peer discovery. Only explicit searches
//! contact indexers. A result is inert until the user opens it for review.
mod results;
mod rss;
#[cfg(test)]
mod tests;
pub use results::{Order, Results};

use crate::{
    feeds::{self, Entry, Kind, Page, archive, bay},
    i18n::t,
    video::web_url,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;

const PAGE: usize = 50;
const CSV_PAGE: usize = 25;
const MAX_CUSTOM: usize = 4;
pub const MAX_RESULTS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    TorrentsCsv,
    ApiBay,
    Nyaa,
    Mikan,
    InternetArchive,
    FossTorrents,
    AcademicTorrents,
    Subscriptions,
    Torznab(String),
}

// Session-only snapshots. Never cache searches or Torznab responses.
#[derive(Default)]
pub struct Catalogs {
    foss: Arc<Mutex<Option<Catalog>>>,
    academic: Arc<Mutex<Option<Catalog>>>,
    subscriptions: Vec<(String, Mutex<Option<Catalog>>)>,
}

#[derive(Clone)]
struct Catalog {
    loaded: Instant,
    entries: Arc<[Entry]>,
}

impl Catalogs {
    pub fn new(feeds: Vec<String>) -> Self {
        Self {
            subscriptions: feeds
                .into_iter()
                .map(|url| (url, Mutex::default()))
                .collect(),
            ..Self::default()
        }
    }

    // Editing one subscription must not drop every other feed's snapshot.
    // Never wait for a network fetch in a public catalog from the UI thread.
    pub fn with_feeds(&self, feeds: Vec<String>) -> Self {
        let mut next = Self {
            foss: self.foss.clone(),
            academic: self.academic.clone(),
            ..Self::new(feeds)
        };
        for (url, slot) in &mut next.subscriptions {
            if let Some((_, old)) = self.subscriptions.iter().find(|(key, _)| key == url) {
                *slot = Mutex::new(old.lock().unwrap_or_else(|e| e.into_inner()).clone());
            }
        }
        next
    }

    /// Only a manual refresh of a configured feed populates its snapshot.
    pub fn remember_feed(&self, url: &str, entries: &[Entry]) {
        let Some((_, slot)) = self.subscriptions.iter().find(|(feed, _)| feed == url) else {
            return;
        };
        let entries = entries
            .iter()
            .filter(|e| e.kind.bittorrent())
            .take(MAX_RESULTS)
            .cloned()
            .collect();
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Catalog {
            loaded: Instant::now(),
            entries,
        });
    }

    fn subscriptions(&self, query: &str, start: usize) -> Page {
        let snapshots: Vec<_> = self
            .subscriptions
            .iter()
            .filter_map(|(_, slot)| {
                let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
                if guard.as_ref()?.loaded.elapsed() >= Duration::from_secs(1800) {
                    *guard = None;
                    return None;
                }
                Some(guard.as_ref()?.entries.clone())
            })
            .collect();
        filter_catalog(
            snapshots.iter().flat_map(|entries| entries.iter()),
            query,
            start,
        )
    }
}

pub fn query(input: &str) -> Result<String> {
    let value = input.trim();
    ensure!(
        !value.is_empty() && value.chars().count() <= 160 && !value.contains(char::is_control),
        t("torrent_query_error")
    );
    Ok(value.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Accept the API URL from a Torznab client, including its API key. Discard
/// any pasted search and pagination parameters before saving the endpoint.
fn endpoint(raw: &str) -> Result<String> {
    let error = t("indexer_invalid");
    ensure!(
        raw.len() <= 2048
            && raw
                .split_once("://")
                .is_some_and(|(_, rest)| !rest.starts_with('/'))
            && !raw.contains(['\\', '#'])
            && !raw.contains(char::is_whitespace),
        error
    );
    let mut url = web_url(raw).map_err(|_| anyhow::anyhow!(error))?;
    ensure!(url.port() != Some(0), error);
    let keep: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| {
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "q" | "t" | "limit" | "offset" | "extended" | "o"
            )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    url.set_query(None);
    if !keep.is_empty() {
        url.query_pairs_mut().extend_pairs(keep);
    }
    ensure!(url.as_str().len() <= 2048, error);
    Ok(url.into())
}

pub fn normalize(sources: &[Source]) -> Result<Vec<Source>> {
    let mut out = Vec::new();
    let mut custom = 0;
    let mut line = 0;
    for source in sources {
        let item = match source {
            Source::Torznab(raw) => {
                line += 1;
                let raw = raw.trim();
                if raw.is_empty() {
                    continue;
                }
                Source::Torznab(endpoint(raw).map_err(|_| {
                    anyhow::anyhow!("{} {} · {}", t("line"), line, t("indexer_invalid"))
                })?)
            }
            builtin => builtin.clone(),
        };
        if !out.contains(&item) {
            if matches!(item, Source::Torznab(_)) {
                custom += 1;
                ensure!(custom <= MAX_CUSTOM, t("indexer_limit"));
            }
            out.push(item);
        }
    }
    Ok(out)
}

impl Source {
    pub const BUILTINS: [Self; 8] = [
        Self::TorrentsCsv,
        Self::ApiBay,
        Self::Nyaa,
        Self::Mikan,
        Self::InternetArchive,
        Self::FossTorrents,
        Self::AcademicTorrents,
        Self::Subscriptions,
    ];

    pub fn defaults() -> Vec<Self> {
        Self::BUILTINS
            .into_iter()
            .filter(|s| !matches!(s, Self::AcademicTorrents | Self::Subscriptions))
            .collect()
    }

    pub fn label(&self) -> String {
        match self {
            Self::TorrentsCsv => "Torrents-CSV".into(),
            Self::ApiBay => "APIBay".into(),
            Self::Nyaa => "Nyaa".into(),
            Self::Mikan => "Mikan".into(),
            Self::Subscriptions => t("recent_feeds").into(),
            Self::InternetArchive => "Internet Archive".into(),
            Self::FossTorrents => "FOSS Torrents".into(),
            Self::AcademicTorrents => "Academic Torrents".into(),
            Self::Torznab(raw) => web_url(raw)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_else(|| "Torznab".into()),
        }
    }

    fn url(&self, query: &str, cursor: u64) -> Result<Url> {
        let mut url = web_url(match self {
            Self::TorrentsCsv => "https://torrents-csv.com/service/search",
            Self::ApiBay => bay::SEARCH,
            Self::Nyaa => "https://nyaa.si/?page=rss",
            Self::Mikan => "https://mikanani.me/RSS/Search",
            Self::Subscriptions => anyhow::bail!("local subscriptions have no search endpoint"),
            Self::InternetArchive => {
                // Quote each term for the archive's Lucene query parser.
                let terms = query
                    .split_whitespace()
                    .map(|word| format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\"")))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                return archive::url(&format!("title:({terms})"), cursor);
            }
            Self::FossTorrents => feeds::BUILTINS[1].1,
            Self::AcademicTorrents => "https://academictorrents.com/database.xml",
            Self::Torznab(raw) => raw,
        })?;
        match self {
            Self::ApiBay | Self::Nyaa => {
                url.query_pairs_mut().append_pair("q", query);
            }
            Self::Mikan => {
                url.query_pairs_mut().append_pair("searchstr", query);
            }
            Self::TorrentsCsv => {
                let mut pairs = url.query_pairs_mut();
                pairs
                    .append_pair("q", query)
                    .append_pair("size", &CSV_PAGE.to_string());
                if cursor != 0 {
                    pairs.append_pair("after", &cursor.to_string());
                }
            }
            Self::Torznab(_) => {
                url.query_pairs_mut()
                    .append_pair("t", "search")
                    .append_pair("q", query)
                    .append_pair("extended", "1")
                    .append_pair("limit", &PAGE.to_string())
                    .append_pair("offset", &cursor.to_string());
            }
            Self::FossTorrents
            | Self::AcademicTorrents
            | Self::InternetArchive
            | Self::Subscriptions => (),
        }
        Ok(url)
    }

    pub fn search(
        &self,
        query: &str,
        cursor: u64,
        proxy: &str,
        catalogs: &Catalogs,
    ) -> Result<Page> {
        if *self == Self::Subscriptions {
            return Ok(catalogs.subscriptions(query, cursor as usize));
        }
        let url = self.url(query, cursor)?;
        if matches!(self, Self::AcademicTorrents | Self::FossTorrents) {
            let entries = self.catalog(&url, proxy, catalogs)?;
            return Ok(filter_catalog(entries.iter(), query, cursor as usize));
        }
        let data = feeds::request(&url, 4 * 1024 * 1024, proxy)?;
        match self {
            Self::ApiBay => Ok(Page {
                entries: bay::parse(&data, None)?,
                next: None,
            }),
            Self::Nyaa | Self::Mikan => rss::parse(&data, self),
            Self::InternetArchive => archive::parse(&data, cursor),
            Self::TorrentsCsv => csv(&data, cursor),
            Self::Torznab(_) => torznab(std::str::from_utf8(&data)?, &url, cursor),
            _ => unreachable!(),
        }
    }

    fn catalog(&self, url: &Url, proxy: &str, catalogs: &Catalogs) -> Result<Arc<[Entry]>> {
        let academic = *self == Self::AcademicTorrents;
        let (slot, ttl) = if academic {
            (&catalogs.academic, Duration::from_secs(6 * 3600))
        } else {
            (&catalogs.foss, Duration::from_secs(1800))
        };
        let mut guard = slot.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(catalog) = &*guard
            && catalog.loaded.elapsed() < ttl
        {
            return Ok(catalog.entries.clone());
        }
        let data = feeds::request(url, 8 * 1024 * 1024, proxy)?;
        let mut entries = feeds::entries(std::str::from_utf8(&data)?, url, 10_000)?;
        if academic {
            for entry in &mut entries {
                if let Some(hash) = &entry.hash {
                    entry.target = format!("https://academictorrents.com/download/{hash}.torrent");
                    entry.kind = Kind::Torrent;
                }
            }
        }
        entries.retain(|item| item.kind.bittorrent());
        ensure!(!entries.is_empty(), "empty catalog");
        let entries: Arc<[Entry]> = entries.into();
        *guard = Some(Catalog {
            loaded: Instant::now(),
            entries: entries.clone(),
        });
        Ok(entries)
    }
}

fn torznab(xml: &str, url: &Url, cursor: u64) -> Result<Page> {
    // Keep the scan within the requested window even if the provider ignores limit.
    let (mut entries, consumed) = feeds::entries_with_count(xml, url, PAGE, PAGE)?;
    entries.retain(|item| item.kind.bittorrent());
    let next = cursor
        .checked_add(consumed as u64)
        .filter(|_| consumed == PAGE && !entries.is_empty());
    Ok(Page { entries, next })
}

fn filter_catalog<'a>(
    catalog: impl IntoIterator<Item = &'a Entry>,
    query: &str,
    start: usize,
) -> Page {
    let query = query.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut matches = catalog
        .into_iter()
        .filter(|item| {
            let text = format!("{} {}", item.title, item.summary).to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .filter(|entry| seen.insert(entry.hash.as_deref().unwrap_or(&entry.target)))
        .skip(start);
    let entries = matches.by_ref().take(PAGE).cloned().collect();
    let next = matches.next().map(|_| (start + PAGE) as u64);
    Page { entries, next }
}

fn title(record: &Value, field: &str) -> Option<String> {
    let title = feeds::clean(record[field].as_str()?, 220);
    (!title.is_empty()).then_some(title)
}

fn csv(data: &[u8], cursor: u64) -> Result<Page> {
    let json: Value = serde_json::from_slice(data)?;
    let records = json["torrents"].as_array().context("missing torrents")?;
    let entries = records
        .iter()
        .take(CSV_PAGE)
        .filter_map(|record| {
            let title = title(record, "name")?;
            let (hash, target) = feeds::indexed_magnet(record["infohash"].as_str()?, &title)?;
            Some(Entry {
                title,
                target,
                hash: Some(hash),
                kind: Kind::Magnet,
                size: record["size_bytes"].as_u64(),
                seeders: record["seeders"].as_u64(),
                leechers: record["leechers"].as_u64(),
                date: record["created_unix"]
                    .as_i64()
                    .and_then(|n| jiff::Timestamp::from_second(n).ok())
                    .map(|ts| ts.strftime("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
                summary: String::new(),
                cover: None,
                page: None,
            })
        })
        .collect();
    let next = json["next"]
        .as_u64()
        .filter(|n| *n != cursor && records.len() >= CSV_PAGE);
    Ok(Page { entries, next })
}
