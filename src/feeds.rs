//! RSS, Atom and Torznab previews. Never render remote markup or automatically
//! submit feed entries to the queue.
use crate::{i18n::t, model::parse_url, torrent::Torrent, video::web_url};
use anyhow::{Context, Result, ensure};
use roxmltree::Node;
use std::{collections::HashSet, time::Duration};
use url::Url;

pub const BUILTINS: [(&str, &str); 2] = [
    ("DistroWatch", "https://distrowatch.com/news/torrents.xml"),
    (
        "FOSS Torrents",
        "https://fosstorrents.com/feed/torrents.xml",
    ),
];

#[derive(Clone, Debug)]
pub struct Entry {
    pub title: String,
    pub summary: String,
    pub date: String,
    pub size: Option<u64>,
    pub target: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Magnet,
    Torrent,
    Page,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Magnet => t("magnet_link"),
            Self::Torrent => t("bt_title"),
            Self::Page => t("webpage"),
        }
    }
}

fn request(url: &Url, max: u64) -> Result<Vec<u8>> {
    let mut config = ureq::Agent::config_builder()
        .max_redirects(4)
        .timeout_global(Some(Duration::from_secs(20)));
    if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    let mut result = agent
        .get(url.as_str())
        .header(
            "User-Agent",
            concat!(
                "JetFetch/",
                env!("CARGO_PKG_VERSION"),
                " (RSS + BitTorrent)"
            ),
        )
        .call()
        .map_err(|_| anyhow::anyhow!(t("feed_network")))?;
    result
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(|_| anyhow::anyhow!(t("feed_large")))
}

pub fn fetch(link: &str) -> Result<Vec<Entry>> {
    let base = web_url(link)?;
    let data = request(&base, 4 * 1024 * 1024)?;
    let xml = std::str::from_utf8(&data).context(t("invalid_feed"))?;
    parse(xml, &base)
}

// Preview is opt-in. A regular download still saves just the metadata.
pub fn torrent_url(raw: &str) -> Option<Url> {
    let link = raw.trim();
    if link.len() > 16_384 || !link.to_ascii_lowercase().contains(".torrent") {
        return None;
    }
    let url = web_url(link).ok()?;
    url.path()
        .to_ascii_lowercase()
        .ends_with(".torrent")
        .then_some(url)
}

#[test]
fn torrent_preview_recognizes_only_single_metadata_links() {
    assert!(torrent_url(" https://example.org/sample.TORRENT?key=1234 ").is_some());
    assert!(torrent_url("https://a.com/x.torrent\nhttps://b.com/y.torrent").is_none());
    assert!(torrent_url("https://example.org/page?name=x.torrent").is_none());
    assert!(torrent_url("file:///opt/x.torrent").is_none());
    assert!(torrent_url("https://user:pass@x.test/b.torrent").is_none());
}

pub fn torrent(link: &str) -> Result<Torrent> {
    let url = web_url(link)?;
    Torrent::parse(request(&url, 4 * 1024 * 1024)?).context(t("bad_torrent"))
}

fn clean(raw: &str, limit: usize) -> String {
    let mut text = String::new();
    let mut tag = false;
    for c in raw.chars().take(limit * 10) {
        match c {
            '<' => {
                tag = true;
                text.push(' ');
            }
            '>' => tag = false,
            _ if !tag
                && (!c.is_control() || c.is_whitespace())
                && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') =>
            {
                text.push(c)
            }
            _ => (),
        }
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

fn child_text(node: Node<'_, '_>, names: &[&str], limit: usize) -> String {
    node.children()
        .filter(Node::is_element)
        .find(|n| names.contains(&n.tag_name().name()))
        .and_then(|n| n.text())
        .map(|raw| clean(raw, limit))
        .unwrap_or_default()
}

fn parse(xml: &str, base: &Url) -> Result<Vec<Entry>> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 150_000,
            ..Default::default()
        },
    )
    .context(t("invalid_feed"))?;
    ensure!(
        matches!(doc.root_element().tag_name().name(), "rss" | "feed" | "RDF"),
        t("invalid_feed")
    );
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "item" | "entry"))
        .take(2500)
    {
        let mut best = None;
        let mut score = 0;
        let mut size = None;
        for tag in node.children().filter(Node::is_element) {
            let name = tag.tag_name().name();
            let attr = tag.attribute("name");
            if name == "attr" && attr == Some("size") {
                size = tag.attribute("value").and_then(|s| s.parse().ok());
            }
            if name == "size" {
                size = tag.text().and_then(|s| s.trim().parse().ok());
            }
            let raw = match name {
                "enclosure" => tag.attribute("url"),
                "link" => tag.attribute("href").or_else(|| tag.text()),
                "guid" | "magnetURI" | "magneturi" => tag.text(),
                "attr" if attr == Some("magneturl") => tag.attribute("value"),
                _ => continue,
            };
            let Some(raw) = raw
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() < 16384)
            else {
                continue;
            };
            let Ok(url) = base.join(raw) else { continue };
            let Ok(url) = parse_url(url.as_str()) else {
                continue;
            };
            let (weight, kind) = if url.scheme() == "magnet" {
                (3, Kind::Magnet)
            } else if !matches!(url.scheme(), "http" | "https") {
                continue;
            } else if tag
                .attribute("type")
                .is_some_and(|s| s.contains("bittorrent"))
                || url.path().to_ascii_lowercase().ends_with(".torrent")
            {
                (4, Kind::Torrent)
            } else if name == "link" && !matches!(tag.attribute("rel"), Some("self" | "enclosure"))
            {
                (1, Kind::Page)
            } else {
                continue;
            };
            if weight > score {
                score = weight;
                best = Some((url.to_string(), kind));
            }
        }
        let Some((target, kind)) = best else { continue };
        if !seen.insert(target.clone()) {
            continue;
        }
        let title = child_text(node, &["title"], 220);
        if title.is_empty() {
            continue;
        }
        result.push(Entry {
            title,
            summary: child_text(node, &["description", "summary", "content"], 450),
            date: child_text(node, &["pubDate", "published", "updated", "date"], 48),
            size,
            target,
            kind,
        });
        if result.len() == 500 {
            break;
        }
    }
    ensure!(!result.is_empty(), t("feed_empty"));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rss_atom_and_torznab() {
        let base = Url::parse("https://example.net/feed/list").unwrap();
        let rss = r#"<rss xmlns:t="http://torznab.com/schemas/2015/feed"><channel>
        <item><title>Linux &amp; BSD</title><link>https://example.net/details</link>
        <description><![CDATA[Release <b>notes</b>]]></description>
        <enclosure type="application/x-bittorrent" url="/download?file=1" length="4"/>
        <t:attr name="size" value="1024"/></item>
        <item><title>Duplicate</title><link>/download?file=1</link></item>
        <item><title>Test</title><link>magnet:?xt=urn:btih:0123456789012345678901234567890123456789</link></item>
        <item><title>No</title><link>javascript:bad()</link></item></channel></rss>"#;
        let list = parse(rss, &base).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, Kind::Torrent);
        assert_eq!(list[0].size, Some(1024));
        assert_eq!(list[0].title, "Linux & BSD");
        assert_eq!(list[0].summary, "Release notes");
        assert_eq!(list[1].kind, Kind::Magnet);
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Open data</title>
        <link href="a.torrent" rel="enclosure"/><updated>2026-01-01</updated></entry></feed>"#;
        assert_eq!(
            parse(atom, &base).unwrap()[0].target,
            "https://example.net/feed/a.torrent"
        );
        assert!(parse("<!DOCTYPE rss [<!ENTITY x 'abc'>]><rss><item><title>&x;</title><link>a</link></item></rss>",&base).is_err());
    }
}
