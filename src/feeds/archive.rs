//! Internet Archive's indexed item size includes derivatives. Always review
//! the actual .torrent before starting, even for a familiar collection.
use super::{Entry, Kind, Page, clean, web_url};
use anyhow::{Context, Result};
use serde_json::Value;
use url::Url;

const PAGE: usize = 50;
const SNAPSHOT: usize = 500;

pub(super) fn snapshot_url(expression: &str) -> Result<Url> {
    page_url(expression, 0, SNAPSHOT)
}

pub fn url(expression: &str, cursor: u64) -> Result<Url> {
    page_url(expression, cursor, PAGE)
}

fn page_url(expression: &str, cursor: u64, rows: usize) -> Result<Url> {
    let page = cursor.checked_add(1).context("invalid archive page")?;
    let mut url = web_url("https://archive.org/advancedsearch.php")?;
    let filter = format!(
        "{expression} AND format:\"Archive BitTorrent\" AND -access-restricted-item:true AND -mediatype:collection"
    );
    url.query_pairs_mut()
        .append_pair("q", &filter)
        .append_pair("fl[]", "identifier,title,item_size,publicdate,year,creator")
        .append_pair("sort[]", "downloads desc")
        .append_pair("sort[]", "identifier asc")
        .append_pair("rows", &rows.to_string())
        .append_pair("page", &page.to_string())
        .append_pair("output", "json");
    Ok(url)
}

pub(super) fn parse_snapshot(data: &[u8]) -> Result<Vec<Entry>> {
    Ok(parse_page(data, 0, SNAPSHOT)?.entries)
}

pub fn parse(data: &[u8], cursor: u64) -> Result<Page> {
    parse_page(data, cursor, PAGE)
}

fn parse_page(data: &[u8], cursor: u64, rows: usize) -> Result<Page> {
    let json: Value = serde_json::from_slice(data)?;
    let response = &json["response"];
    let records = response["docs"]
        .as_array()
        .context("missing archive results")?;
    let entries = records
        .iter()
        .take(rows)
        .filter_map(|record| {
            let id = record["identifier"].as_str()?;
            if id.len() > 255
                || !id.starts_with(|c: char| c.is_ascii_alphanumeric())
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return None;
            }
            let title = clean(record["title"].as_str()?, 220);
            if title.is_empty() {
                return None;
            }
            let date = match record["year"].as_u64() {
                Some(year @ 1000..=2999) => year.to_string(),
                _ => clean(record["publicdate"].as_str().unwrap_or_default(), 10),
            };
            Some(Entry {
                title,
                target: format!("https://archive.org/download/{id}/{id}_archive.torrent"),
                page: Some(format!("https://archive.org/details/{id}")),
                cover: Some(format!("https://archive.org/services/img/{id}")),
                kind: Kind::Torrent,
                hash: None,
                size: record["item_size"].as_u64(),
                seeders: None,
                leechers: None,
                date,
                summary: clean(record["creator"].as_str().unwrap_or_default(), 150),
            })
        })
        .collect();
    let total = response["numFound"].as_u64().unwrap_or_default();
    let next = cursor
        .checked_add(1)
        .filter(|&page| !records.is_empty() && page < total.div_ceil(rows as u64));
    Ok(Page { entries, next })
}
