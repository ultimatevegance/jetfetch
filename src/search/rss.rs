//! Single-page public RSS indexes. Ignore arbitrary links, trackers and images.
use super::{Entry, Kind, Page, Result, Source, feeds, web_url};
use roxmltree::Node;
use std::collections::HashSet;

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(name))?
        .text()
        .map(str::trim)
}

fn nyaa_size(raw: &str) -> Option<u64> {
    let mut parts = raw.split_whitespace();
    let amount = parts.next()?.parse::<f64>().ok()?;
    let exponent = match parts.next()? {
        "B" | "Bytes" => 0,
        "KiB" => 1,
        "MiB" => 2,
        "GiB" => 3,
        "TiB" => 4,
        _ => return None,
    };
    let bytes = (amount * 1024_f64.powi(exponent)).round();
    (parts.next().is_none() && bytes > 0. && bytes < u64::MAX as f64).then_some(bytes as u64)
}

fn mikan(node: Node<'_, '_>) -> Option<(String, String)> {
    let raw = node
        .children()
        .find(|n| n.has_tag_name("enclosure"))?
        .attribute("url")?;
    if raw.len() > 2048 || !raw.starts_with("https://mikanani.me/Download/") {
        return None;
    }
    let url = web_url(raw).ok()?;
    let (date, file) = url.path().strip_prefix("/Download/")?.split_once('/')?;
    if date.len() != 8
        || !date.bytes().all(|b| b.is_ascii_digit())
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let hash = feeds::indexed_hash(file.strip_suffix(".torrent")?)?;
    Some((hash, url.into()))
}

pub(super) fn parse(data: &[u8], source: &Source) -> Result<Page> {
    let doc = feeds::document(std::str::from_utf8(data)?)?;
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("item"))
        .take(2500)
    {
        let title = feeds::child_text(node, &["title"], 220);
        if title.is_empty() {
            continue;
        }
        let (hash, target, kind, size, date_node) = match source {
            Source::Nyaa => {
                let Some((hash, target)) =
                    text(node, "infoHash").and_then(|raw| feeds::indexed_magnet(raw, &title))
                else {
                    continue;
                };
                (
                    hash,
                    target,
                    Kind::Magnet,
                    text(node, "size").and_then(nyaa_size),
                    node,
                )
            }
            Source::Mikan => {
                let Some((hash, target)) = mikan(node) else {
                    continue;
                };
                let torrent = node
                    .children()
                    .find(|n| n.has_tag_name("torrent"))
                    .unwrap_or(node);
                let size = text(torrent, "contentLength")
                    .and_then(|s| s.parse().ok())
                    .filter(|n| *n > 0);
                (hash, target, Kind::Torrent, size, torrent)
            }
            _ => unreachable!(),
        };
        if !seen.insert(hash.clone()) {
            continue;
        }
        entries.push(Entry {
            title,
            target,
            kind,
            size,
            hash: Some(hash),
            seeders: text(node, "seeders").and_then(|s| s.parse().ok()),
            leechers: text(node, "leechers").and_then(|s| s.parse().ok()),
            date: feeds::child_text(date_node, &["pubDate"], 48),
            summary: String::new(),
            cover: None,
            page: None,
        });
        if entries.len() == 100 {
            break;
        }
    }
    Ok(Page {
        entries,
        next: None,
    })
}
