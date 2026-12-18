//! RSS, Atom and Torznab previews. Never render remote markup or automatically
//! submit feed entries to the queue.
pub mod archive;
pub(crate) mod bay;
mod open_films;
mod resolution;
pub use resolution::Resolution;

use crate::{i18n::t, model::parse_url, torrent::Torrent, video::web_url};
use anyhow::{Context, Result, ensure};
use roxmltree::Node;
use std::{
    collections::HashSet,
    sync::Mutex,
    time::{Duration, Instant},
};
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
    pub seeders: Option<u64>,
    pub leechers: Option<u64>,
    pub hash: Option<String>,
    pub target: String,
    pub kind: Kind,
    pub cover: Option<String>,
    pub page: Option<String>,
}

pub struct Page {
    pub entries: Vec<Entry>,
    pub next: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collection {
    OpenFilms,
    PopularMovies,
    PopularShows,
    Movies,
    Television,
    Cartoons,
    Books,
    Chinese,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FeedSource {
    OpenFilms,
    Chart(u64),
    Archive(&'static str),
    Rss(String),
}

impl Collection {
    pub const ALL: [Self; 8] = [
        Self::OpenFilms,
        Self::PopularMovies,
        Self::PopularShows,
        Self::Movies,
        Self::Television,
        Self::Cartoons,
        Self::Books,
        Self::Chinese,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenFilms => t("open_films"),
            Self::PopularMovies => t("popular_films"),
            Self::PopularShows => t("popular_tv"),
            Self::Movies => t("classic_films"),
            Self::Television => t("classic_tv"),
            Self::Cartoons => t("cartoons"),
            Self::Books => t("audiobooks"),
            Self::Chinese => t("chinese_audio"),
        }
    }

    pub fn has_editions(self) -> bool {
        matches!(
            self,
            Self::OpenFilms | Self::PopularMovies | Self::PopularShows
        )
    }

    pub fn sources(self) -> Vec<FeedSource> {
        use FeedSource::{Archive, Chart, OpenFilms};
        // APIBay publishes separate HD and UHD catalogs. Keep both live so
        // that switching quality never needs another network request.
        let filter = match self {
            Self::OpenFilms => return vec![OpenFilms],
            Self::PopularMovies => return vec![Chart(207), Chart(211)],
            Self::PopularShows => return vec![Chart(208), Chart(212)],
            Self::Movies => {
                "collection:feature_films AND mediatype:movies AND licenseurl:* AND year:[1890 TO 1969] AND item_size:[50000000 TO 30000000000] AND NOT title:sex"
            }
            Self::Television => {
                "collection:classic_tv AND mediatype:movies AND licenseurl:* AND item_size:[20000000 TO 30000000000]"
            }
            Self::Cartoons => "collection:classic_cartoons AND mediatype:movies AND licenseurl:*",
            Self::Books => "collection:librivoxaudio AND mediatype:audio",
            Self::Chinese => {
                "collection:librivoxaudio AND mediatype:audio AND (language:chi OR language:zho OR language:cmn OR language:yue)"
            }
        };
        vec![Archive(filter)]
    }
}

impl FeedSource {
    pub fn load(self, proxy: &str) -> Result<Vec<Entry>> {
        let filter = match self {
            Self::OpenFilms => return Ok(open_films::open_films()),
            Self::Chart(category) => return bay::popular(category, proxy),
            Self::Rss(url) => return fetch(&url, proxy),
            Self::Archive(filter) => filter,
        };
        let data = request(&archive::snapshot_url(filter)?, 4 * 1024 * 1024, proxy)?;
        let entries =
            archive::parse_snapshot(&data).map_err(|_| anyhow::anyhow!(t("bad_response")))?;
        ensure!(!entries.is_empty(), t("feed_empty"));
        Ok(entries)
    }
}

/// Build the magnet locally. Index results never choose the scheme, trackers
/// or extra parameters of a generated link.
pub(crate) fn indexed_magnet(hash: &str, title: &str) -> Option<(String, String)> {
    let hash = indexed_hash(hash)?;
    let mut url = Url::parse(&format!("magnet:?xt=urn:btih:{hash}")).ok()?;
    url.query_pairs_mut().append_pair("dn", title);
    Some((hash, url.into()))
}

pub(crate) fn indexed_hash(hash: &str) -> Option<String> {
    if hash.len() != 40
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        || hash.bytes().all(|c| c == b'0')
    {
        return None;
    }
    Some(hash.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Magnet,
    Torrent,
    Direct,
    Page,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Magnet => t("magnet_link"),
            Self::Torrent => t("bt_title"),
            Self::Direct => t("direct_file"),
            Self::Page => t("webpage"),
        }
    }

    pub fn bittorrent(self) -> bool {
        matches!(self, Self::Magnet | Self::Torrent)
    }
}

fn allow_nyaa(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|at| now.duration_since(at) < Duration::from_secs(5)) {
        return false;
    }
    *last = Some(now);
    true
}

fn get(url: &Url, proxy: &str, timeout: Duration) -> Result<ureq::http::Response<ureq::Body>> {
    let mut config = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(timeout));
    if let Some(proxy) = crate::proxy::http(proxy)? {
        config = config.proxy(Some(proxy));
    } else if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        config = config.proxy(None);
    }
    let agent: ureq::Agent = crate::proxy::checked(config.build())?.into();
    // Share the crawl delay across manual feeds, searches and settings resets.
    // Let the UI offer a retry instead of queuing obsolete queries.
    if url.host_str() == Some("nyaa.si") {
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(allow_nyaa(&mut last, Instant::now()), t("retry_wait"));
    }
    agent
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
        .map_err(|_| anyhow::anyhow!(t("feed_network")))
}

fn read_body(mut result: ureq::http::Response<ureq::Body>, max: u64) -> Result<Vec<u8>> {
    ensure!(result.status().is_success(), t("feed_network"));
    result
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(|_| anyhow::anyhow!(t("feed_large")))
}

enum Fetched {
    Bytes(Vec<u8>),
    Magnet(Url),
}

/// Apply the proxy and crawl delay to each destination. A local index may
/// redirect to the public web, where its loopback proxy exemption must end.
fn fetch_redirects(mut url: Url, max: u64, proxy: &str) -> Result<Fetched> {
    let deadline = Instant::now() + Duration::from_secs(20);
    for hop in 0..=4 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .context(t("timeout"))?;
        let response = get(&url, proxy, remaining)?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return read_body(response, max).map(Fetched::Bytes);
        }
        let mut locations = response.headers().get_all("location").iter();
        let raw = locations
            .next()
            .and_then(|v| v.to_str().ok())
            .context(t("feed_network"))?;
        ensure!(
            hop < 4 && locations.next().is_none() && !raw.is_empty() && raw.len() < 16384,
            t("feed_network")
        );
        let next = parse_url(url.join(raw).context(t("feed_network"))?.as_str())?;
        if next.scheme() == "magnet" {
            return Ok(Fetched::Magnet(next));
        }
        ensure!(
            next.scheme() == "https" || url.scheme() == "http" && next.scheme() == "http",
            t("feed_network")
        );
        url = next;
    }
    anyhow::bail!(t("feed_network"))
}

pub(crate) fn request(url: &Url, max: u64, proxy: &str) -> Result<Vec<u8>> {
    match fetch_redirects(url.clone(), max, proxy)? {
        Fetched::Bytes(data) => Ok(data),
        Fetched::Magnet(_) => anyhow::bail!(t("feed_network")),
    }
}

pub fn fetch(link: &str, proxy: &str) -> Result<Vec<Entry>> {
    let base = web_url(link)?;
    let data = request(&base, 4 * 1024 * 1024, proxy)?;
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

pub enum Review {
    File(Torrent),
    Magnet(String),
}

/// Some Torznab servers wrap a magnet in a download URL. Stop at the magnet,
/// validate its identity, then let the same confirmation dialog review it.
pub fn torrent(link: &str, proxy: &str, expected: Option<&str>) -> Result<Review> {
    match fetch_redirects(web_url(link)?, 4 * 1024 * 1024, proxy)? {
        Fetched::Bytes(data) => {
            let meta = Torrent::parse(data).context(t("bad_torrent"))?;
            ensure!(
                expected.is_none_or(|hash| hash == meta.hash),
                t("torrent_changed")
            );
            Ok(Review::File(meta))
        }
        Fetched::Magnet(next) => {
            let (_, hash) = crate::torrent::magnet(&next)?;
            ensure!(
                expected.is_none_or(|known| known == hash),
                t("torrent_changed")
            );
            Ok(Review::Magnet(next.into()))
        }
    }
}

pub(crate) fn clean(raw: &str, limit: usize) -> String {
    // XML text and JSON titles can contain another layer of HTML entities.
    // Decode individual references so an ordinary '&' or one bad entity
    // doesn't prevent decoding the rest. Never apply this to link targets.
    let end = raw
        .char_indices()
        .nth(limit * 10)
        .map_or(raw.len(), |(i, _)| i);
    let mut decoded = String::new();
    let raw = &raw[..end];
    let plain = if raw.contains('&') {
        for part in raw.split_inclusive(';') {
            if part.ends_with(';')
                && let Some(at) = part.rfind('&')
                && part.len() - at <= 34
                && let Ok(entity) = quick_xml::escape::unescape(&part[at..])
            {
                decoded.push_str(&part[..at]);
                decoded.push_str(&entity);
            } else {
                decoded.push_str(part);
            }
        }
        decoded.as_str()
    } else {
        raw
    };
    let mut text = String::new();
    let mut tag = false;
    for c in plain.chars() {
        match c {
            '<' => {
                tag = true;
                text.push(' ');
            }
            '>' => tag = false,
            _ if !tag
                && (!c.is_control() || c.is_whitespace())
                && !matches!(c,'\u{061c}'|'\u{200e}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') =>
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

pub(crate) fn child_text(node: Node<'_, '_>, names: &[&str], limit: usize) -> String {
    node.children()
        .filter(Node::is_element)
        .find(|n| names.contains(&n.tag_name().name()))
        .and_then(|n| n.text())
        .map(|raw| clean(raw, limit))
        .unwrap_or_default()
}

/// Only load images from the HTTPS origin the user subscribed to. In
/// particular, do not follow embedded HTML, third-party pixels or file URLs.
fn cover(node: Node<'_, '_>, base: &Url) -> Option<String> {
    if base.scheme() != "https" {
        return None;
    }
    node.descendants().filter(Node::is_element).find_map(|tag| {
        let raw = match tag.tag_name().name() {
            "thumbnail" | "image" => tag
                .attribute("url")
                .or_else(|| tag.attribute("href"))
                .or_else(|| {
                    tag.children()
                        .find(|child| child.has_tag_name("url"))?
                        .text()
                }),
            "content" | "enclosure"
                if tag.attribute("medium") == Some("image")
                    || tag
                        .attribute("type")
                        .is_some_and(|s| s.starts_with("image/")) =>
            {
                tag.attribute("url")
            }
            "link"
                if tag.attribute("rel") == Some("enclosure")
                    && tag
                        .attribute("type")
                        .is_some_and(|s| s.starts_with("image/")) =>
            {
                tag.attribute("href")
            }
            "attr" if matches!(tag.attribute("name"), Some("coverurl" | "poster")) => {
                tag.attribute("value")
            }
            _ => None,
        }?
        .trim();
        if raw.is_empty() || raw.len() > 2048 {
            return None;
        }
        let url = web_url(base.join(raw).ok()?.as_str()).ok()?;
        (url.origin() == base.origin() && url.path() != base.path()).then(|| url.into())
    })
}

fn media_enclosure(tag: Node<'_, '_>, url: &Url) -> bool {
    let enclosure = matches!(tag.tag_name().name(), "enclosure" | "content")
        || tag.attribute("rel") == Some("enclosure");
    let mime = tag.attribute("type").unwrap_or_default();
    let path = url.path().to_ascii_lowercase();
    enclosure
        && !mime.starts_with("image/")
        && !path.ends_with(".m3u8")
        && !path.ends_with(".mpd")
        && (mime.starts_with("audio/")
            || mime.starts_with("video/")
            || matches!(
                path.rsplit('.').next(),
                Some("mp3" | "m4a" | "ogg" | "flac" | "mp4" | "webm" | "mkv" | "mov")
            ))
}

fn parse(xml: &str, base: &Url) -> Result<Vec<Entry>> {
    let result = entries(xml, base, 500)?;
    ensure!(!result.is_empty(), t("feed_empty"));
    Ok(result)
}

pub(crate) fn document(xml: &str) -> Result<roxmltree::Document<'_>> {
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
    Ok(doc)
}

/// A well-formed, empty Torznab response is a successful search.
pub(crate) fn entries(xml: &str, base: &Url, limit: usize) -> Result<Vec<Entry>> {
    Ok(entries_with_count(xml, base, limit, limit.max(2500))?.0)
}

/// Count consumed records before validation and deduplication for offset pagination.
pub(crate) fn entries_with_count(
    xml: &str,
    base: &Url,
    limit: usize,
    scan_limit: usize,
) -> Result<(Vec<Entry>, usize)> {
    let doc = document(xml)?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut consumed = 0;
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "item" | "entry"))
        .take(scan_limit)
    {
        consumed += 1;
        let mut best = None;
        let mut page = None;
        let mut score = 0;
        let mut size = None;
        let mut length = None;
        let mut seeders = None;
        let mut leechers = None;
        let mut peers = None;
        let mut hash = None;
        let mut magnet_hash = None;
        for tag in node.children().filter(Node::is_element) {
            let name = tag.tag_name().name();
            let attr = tag.attribute("name");
            let (key, value) = if name == "attr" {
                (attr.unwrap_or_default(), tag.attribute("value"))
            } else {
                (name, tag.text())
            };
            if let Some(value) = value.map(str::trim) {
                match key {
                    "size" => size = value.parse().ok(),
                    "seeders" | "seeds" => seeders = value.parse().ok(),
                    "leechers" => leechers = value.parse().ok(),
                    "peers" => peers = value.parse::<u64>().ok(),
                    "infohash"
                        if value.len() == 40 && value.bytes().all(|c| c.is_ascii_hexdigit()) =>
                    {
                        hash = Some(value.to_ascii_lowercase());
                    }
                    _ => (),
                }
            }
            let raw = match name {
                "enclosure" | "content" => tag.attribute("url"),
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
                magnet_hash = crate::torrent::magnet(&url).ok().map(|(_, hash)| hash);
                (3, Kind::Magnet)
            } else if !matches!(url.scheme(), "http" | "https") {
                continue;
            } else if tag
                .attribute("type")
                .is_some_and(|s| s.contains("bittorrent"))
                || url.path().to_ascii_lowercase().ends_with(".torrent")
            {
                (4, Kind::Torrent)
            } else if media_enclosure(tag, &url) {
                (2, Kind::Direct)
            } else if name == "link" && !matches!(tag.attribute("rel"), Some("self" | "enclosure"))
            {
                page = Some(url.to_string());
                (1, Kind::Page)
            } else {
                continue;
            };
            if weight > score {
                score = weight;
                best = Some((url.to_string(), kind));
                // A torrent enclosure's length often describes the metadata
                // itself (BEP 36), not the size of the download.
                if kind == Kind::Direct {
                    length = tag
                        .attribute("length")
                        .or_else(|| tag.attribute("fileSize"))
                        .and_then(|s| s.parse().ok());
                }
            }
        }
        let Some((target, kind)) = best else { continue };
        if kind == Kind::Magnet {
            hash = Url::parse(&target)
                .ok()
                .and_then(|url| crate::torrent::magnet(&url).ok())
                .map(|(_, hash)| hash);
        } else if kind == Kind::Torrent && hash.is_none() {
            hash = magnet_hash;
        }
        let title = child_text(node, &["title"], 220);
        if title.is_empty() || !seen.insert(target.clone()) {
            continue;
        }
        result.push(Entry {
            title,
            summary: child_text(node, &["description", "summary", "content"], 450),
            date: child_text(node, &["pubDate", "published", "updated", "date"], 48),
            size: size.or(length.filter(|&n| n != 0 && kind == Kind::Direct)),
            seeders,
            leechers: leechers.or_else(|| peers?.checked_sub(seeders?)),
            hash,
            target,
            kind,
            cover: cover(node, base),
            page: page.filter(|_| kind != Kind::Page),
        });
        if result.len() == limit {
            break;
        }
    }
    Ok((result, consumed))
}

#[cfg(test)]
#[path = "feeds/tests.rs"]
mod parser_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        thread,
    };

    fn headers(stream: &mut BufReader<TcpStream>) -> String {
        let mut first = String::new();
        stream.read_line(&mut first).unwrap();
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(stream.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                return first;
            }
        }
    }

    #[test]
    fn torznab_redirects_check_the_hash_before_showing_a_magnet() {
        let hash = "a".repeat(40);
        let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Test");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = listener.local_addr().unwrap();
        let responses = [
            "/redirect".to_owned(),
            magnet.clone(),
            magnet.clone(),
            format!("{magnet}&xt=urn:btih:{}", "b".repeat(40)),
            "file:///not-a-torrent".to_owned(),
            format!("{magnet}\r\nLocation: /ambiguous"),
        ];
        let server = thread::spawn(move || {
            for location in responses {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = BufReader::new(socket);
                let path = headers(&mut stream);
                assert!(path.starts_with("GET /download ") || path.starts_with("GET /redirect "));
                write!(stream.get_mut(),
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                ).unwrap();
            }
        });
        let url = format!("http://{target}/download");
        let xml = format!(
            r#"<rss xmlns:t="http://torznab.com/schemas/2015/feed"><channel>
            <item><title>Test</title><enclosure type="application/x-bittorrent" url="{url}"/>
            <t:attr name="magneturl" value="magnet:?xt=urn:btih:{hash}"/></item></channel></rss>"#
        );
        let rows = parse(&xml, &Url::parse(&url).unwrap()).unwrap();
        let item = &rows[0];
        assert_eq!(item.kind, Kind::Torrent);
        assert_eq!(item.hash.as_deref(), Some(hash.as_str()));
        assert!(
            matches!(torrent(&item.target, "", item.hash.as_deref()).unwrap(), Review::Magnet(link) if link == magnet)
        );
        assert!(
            matches!(torrent(&url, "", Some(&"c".repeat(40))), Err(err) if err.to_string() == t("torrent_changed"))
        );
        for _ in 0..3 {
            assert!(torrent(&url, "", Some(&hash)).is_err());
        }
        server.join().unwrap();
    }

    #[test]
    fn torrent_preview_accepts_four_redirects_and_checks_the_final_metadata() {
        let data = b"d4:infod6:lengthi1e4:name4:test12:piece lengthi65536e6:pieces20:01234567890123456789ee";
        let hash = Torrent::parse(data.to_vec()).unwrap().hash;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for step in (0..=4).chain([4]).chain(5..=9) {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = BufReader::new(socket);
                assert_eq!(headers(&mut stream), format!("GET /{step} HTTP/1.1\r\n"));
                if step == 4 {
                    write!(
                        stream.get_mut(),
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        data.len()
                    )
                    .unwrap();
                    stream.get_mut().write_all(data).unwrap();
                } else {
                    write!(stream.get_mut(), "HTTP/1.1 307 Temporary Redirect\r\nLocation: /{}\r\nContent-Length: 0\r\n\r\n", step + 1).unwrap();
                }
            }
        });
        assert!(
            matches!(torrent(&format!("{url}/0"), "", Some(&hash)).unwrap(),
            Review::File(meta) if meta.files.len() == 1 && meta.name == "test")
        );
        assert!(
            matches!(torrent(&format!("{url}/4"), "", Some(&"b".repeat(40))),
            Err(err) if err.to_string() == t("torrent_changed"))
        );
        assert!(matches!(torrent(&format!("{url}/5"), "", None),
            Err(err) if err.to_string() == t("feed_network")));
        server.join().unwrap();
    }

    #[test]
    fn proxy_tunnels_feed_and_torrent_and_rejects_failed_connect() {
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = origin.local_addr().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            for (path, body) in [
                (
                    "/feed",
                    "<feed><entry><title>Test</title><link href='/test.torrent'/></entry></feed>",
                ),
                (
                    "/test.torrent",
                    "d4:infod6:lengthi1e4:name4:test12:piece lengthi65536e6:pieces20:01234567890123456789ee",
                ),
                ("", ""),
            ] {
                let (socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut stream = BufReader::new(socket);
                assert_eq!(
                    headers(&mut stream),
                    format!("CONNECT {target} HTTP/1.1\r\n")
                );
                if body.is_empty() {
                    stream
                        .get_mut()
                        .write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n")
                        .unwrap();
                    return;
                }
                stream
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\n\r\n")
                    .unwrap();
                assert_eq!(headers(&mut stream), format!("GET {path} HTTP/1.1\r\n"));
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let link = format!("http://{target}/feed");
        let entries = fetch(&link, &proxy).unwrap();
        assert!(
            matches!(torrent(&entries[0].target, &proxy, None).unwrap(), Review::File(meta) if meta.name == "test")
        );
        assert!(fetch(&link, &proxy).is_err());
        server.join().unwrap();
        origin.set_nonblocking(true).unwrap();
        assert_eq!(
            origin.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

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
