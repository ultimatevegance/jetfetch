use super::*;
use crate::{model::Settings, torrent::magnet};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

#[test]
fn settings_migrate_and_endpoints_keep_keys_out_of_labels() {
    let legacy: Settings = serde_json::from_str(r#"{"dark":false}"#).unwrap();
    assert_eq!(legacy.search_sources, Source::defaults());
    let raw = Source::Torznab(
        " https://INDEX.example/api?apikey=a%26b&cat=3000&T=tvsearch&q=old&limit=5&offset=20 "
            .into(),
    );
    let clean = normalize(&[raw.clone(), Source::InternetArchive, raw]).unwrap();
    assert_eq!(clean.len(), 2);
    assert_eq!(clean, normalize(&clean).unwrap());
    assert_eq!(clean[0].label(), "index.example");
    let Source::Torznab(url) = &clean[0] else {
        panic!()
    };
    assert_eq!(url, "https://index.example/api?apikey=a%26b&cat=3000");
    let mut prefs = Settings {
        search_sources: clean,
        ..Settings::default()
    };
    prefs.validate().unwrap();
    let round_trip: Settings =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(round_trip, prefs);
    for invalid in [
        "https://me:secret@host/api",
        "file:///secret",
        "http:///secret",
        "http://host:0/api?secret",
        "https://host/#secret",
        "https://host/ secret",
    ] {
        let err = normalize(&[Source::Torznab(invalid.into())]).unwrap_err();
        assert!(!format!("{err:#}").contains("secret"));
    }
    let custom = (1..=5)
        .map(|n| Source::Torznab(format!("http://localhost:{n}/api")))
        .collect::<Vec<_>>();
    assert_eq!(normalize(&custom[..4]).unwrap().len(), 4);
    assert!(normalize(&custom).is_err());
    assert!(normalize(&[]).unwrap().is_empty());
}

#[test]
fn keywords_are_encoded_and_never_sent_to_local_catalogs() {
    assert!(query(" \t").is_err());
    assert!(query("a\nb").is_err());
    assert!(query(&"x".repeat(161)).is_err());
    let terms = query("   linux    C++  &q=new#x   ").unwrap();
    assert_eq!(terms, "linux C++ &q=new#x");
    let csv = Source::TorrentsCsv.url(&terms, 91).unwrap();
    let pairs: Vec<_> = csv.query_pairs().collect();
    assert_eq!(pairs.len(), 3);
    assert_eq!(pairs[0].1, terms);
    assert_eq!(pairs[2].1, "91");
    assert_eq!(csv.fragment(), None);
    for source in [Source::FossTorrents, Source::AcademicTorrents] {
        let url = source.url(&terms, 0).unwrap();
        assert_eq!(url.query(), None);
        assert_eq!(url, source.url("ignored", 23).unwrap());
    }
    let archive = Source::InternetArchive.url("Linux\" OR\\", 3).unwrap();
    let pairs = archive
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert!(
        pairs["q"].starts_with(r#"title:("Linux\"" AND "OR\\") AND format:"Archive BitTorrent""#)
    );
    assert_eq!(pairs["page"], "4");
}

fn record(title: &str, hash: char, seeds: u64) -> Value {
    json!({"name":title, "infohash":hash.to_string().repeat(40), "seeders":seeds,
        "leechers":seeds + 1, "size_bytes":1000 - seeds, "created_unix":1700000000})
}

#[test]
fn public_indexes_encode_keywords_and_subscriptions_are_opt_in() {
    for (source, base) in [
        (Source::ApiBay, "https://apibay.org/q.php?q="),
        (Source::Nyaa, "https://nyaa.si/?page=rss&q="),
        (Source::Mikan, "https://mikanani.me/RSS/Search?searchstr="),
    ] {
        assert!(Source::defaults().contains(&source));
        assert_eq!(
            source.url("a &b=#", 0).unwrap().as_str(),
            format!("{base}a+%26b%3D%23")
        );
    }
    assert!(!Source::defaults().contains(&Source::Subscriptions));
    assert!(Source::Subscriptions.url("private", 0).is_err());
    for source in [Source::Nyaa, Source::Mikan] {
        let page = rss::parse(b"<rss><channel/></rss>", &source).unwrap();
        assert!(page.entries.is_empty() && page.next.is_none());
        assert!(rss::parse(b"<html/>", &source).is_err());
    }
}

#[test]
fn nyaa_uses_only_valid_hashes_and_local_magnets() {
    let xml = format!(
        r#"<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa"><channel>
        <item><title>Bad</title><link>/download/1.torrent</link><nyaa:infoHash>{}</nyaa:infoHash></item>
        <item><title><![CDATA[<b>OS</b> &tr=bad]]></title><link>/download/2.torrent</link>
        <nyaa:infoHash>{}</nyaa:infoHash><nyaa:size>14.2 MiB</nyaa:size>
        <nyaa:seeders>17</nyaa:seeders><nyaa:leechers>2</nyaa:leechers></item>
        </channel></rss>"#,
        "0".repeat(40),
        "A".repeat(40)
    );
    let page = rss::parse(xml.as_bytes(), &Source::Nyaa).unwrap();
    assert_eq!(page.entries.len(), 1);
    let entry = &page.entries[0];
    assert_eq!(entry.kind, Kind::Magnet);
    let url = Url::parse(&entry.target).unwrap();
    assert_eq!(magnet(&url).unwrap(), ("OS &tr=bad".into(), "a".repeat(40)));
    assert_eq!(url.query_pairs().count(), 2);
    assert_eq!(
        (entry.size, entry.seeders, entry.leechers),
        (Some(14_889_779), Some(17), Some(2))
    );
}

#[test]
fn mikan_keeps_only_fixed_origin_torrent_enclosures() {
    let hash = "1777d3cd650d10e2ec57ca40c4ff3f4bca1bc188";
    let url = format!("https://mikanani.me/Download/20261218/{hash}.torrent");
    let mut xml = String::from("<rss><channel>");
    for target in [
        url.replace("mikanani.me", "mikanani.me.invalid"),
        url.replace(hash, "invalid"),
        url.replace("20261218", "other"),
        url.clone(),
    ] {
        xml.push_str(&format!(r#"<item><title>Movie</title><torrent xmlns="https://example.org"><contentLength>12345</contentLength></torrent><enclosure url="{target}" length="42"/></item>"#));
    }
    xml.push_str("</channel></rss>");
    let page = rss::parse(xml.as_bytes(), &Source::Mikan).unwrap();
    assert_eq!(page.entries.len(), 1);
    let item = &page.entries[0];
    assert_eq!(item.kind, Kind::Torrent);
    assert_eq!(item.target, url);
    assert_eq!(item.hash.as_deref(), Some(hash));
    assert_eq!(item.size, Some(12345));
}

#[test]
fn subscriptions_only_search_recent_manual_snapshots_locally() {
    let url = "https://example.invalid/rss?token=private";
    let catalogs = Catalogs::new(vec![url.into()]);
    let search = |query, cursor| {
        Source::Subscriptions
            .search(query, cursor, "invalid proxy", &catalogs)
            .unwrap()
    };
    let mut rows = page(vec![record("Linux", 'a', 5)]).entries;
    rows[0].kind = Kind::Page;
    for i in 0..51 {
        let mut row = rows[0].clone();
        row.kind = Kind::Torrent;
        row.target = format!("https://example.invalid/{i}.torrent");
        row.hash = None;
        row.summary = format!("Release {i}");
        rows.push(row);
    }
    catalogs.remember_feed("https://other.invalid/", &rows);
    assert!(search("Linux", 0).entries.is_empty());
    catalogs.remember_feed(url, &rows);
    assert_eq!(search("linux", 0).next, Some(50));
    assert_eq!(search("linux", 50).entries.len(), 1);
    assert_eq!(search("50 LINUX", 0).entries.len(), 1);
    catalogs.remember_feed(url, &rows[..2]);
    assert_eq!(search("Linux", 0).entries.len(), 1);
    let edited = catalogs.with_feeds(vec!["https://other.invalid/".into(), url.into()]);
    assert_eq!(edited.subscriptions("linux", 0).entries.len(), 1);
    assert!(Arc::ptr_eq(&catalogs.foss, &edited.foss));
    let removed = edited.with_feeds(vec!["https://other.invalid/".into()]);
    assert!(removed.subscriptions("linux", 0).entries.is_empty());
    let restored = removed.with_feeds(vec![url.into()]);
    assert!(restored.subscriptions("linux", 0).entries.is_empty());
    catalogs.subscriptions[0]
        .1
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .loaded -= Duration::from_secs(1801);
    assert!(search("linux", 0).entries.is_empty());
}

fn page(records: Vec<Value>) -> Page {
    csv(
        json!({"torrents":records,"next":12}).to_string().as_bytes(),
        0,
    )
    .unwrap()
}

#[test]
fn indexed_magnets_are_valid_and_pagination_is_bounded() {
    let title = "Linux & BSD + #1";
    let item = record(title, 'A', 12);
    let results = page(vec![json!(false), record("bad", 'z', 2), item.clone()]);
    assert_eq!(results.entries.len(), 1);
    assert!(results.next.is_none());
    let entry = &results.entries[0];
    assert_eq!(entry.date, "2023-11-14");
    assert_eq!(entry.seeders, Some(12));
    assert_eq!(entry.leechers, Some(13));
    let url = crate::model::parse_url(&entry.target).unwrap();
    assert_eq!(magnet(&url).unwrap(), (title.into(), "a".repeat(40)));
    let full = page(vec![item; 30]);
    assert_eq!(full.entries.len(), CSV_PAGE);
    assert_eq!(full.next, Some(12));
    assert!(csv(b"{}", 0).is_err());
    assert!(csv(b"<html>Denied</html>", 0).is_err());
}

#[test]
fn resolution_filters_intersect_sources_and_survive_more_results() {
    use crate::feeds::Resolution;
    let mut results = Results::new("Film".into(), &[Source::TorrentsCsv, Source::ApiBay]);
    results.finish(
        0,
        Ok(page(vec![
            record("Film 1080p UHD BluRay", 'a', 30),
            record("Film 2160p", 'b', 13),
        ])),
    );
    assert!(results.has_video);
    results.set_resolution(Some(Resolution::FourK));
    assert_eq!(results.rows, [(0, 1)]);
    results.finish(
        1,
        Ok(page(vec![
            record("Film 4K", 'b', 14),
            record("Film UHD", 'c', 80),
            record("Film", 'd', 25),
        ])),
    );
    results.sort(Order::Seeds);
    assert_eq!(results.total, 2);
    assert_eq!(results.rows, [(1, 1), (0, 1)]);
    assert_eq!(results.groups[0].matching, 1);
    assert_eq!(results.groups[1].matching, 2);
    results.filter(Some(1));
    assert_eq!(results.rows, [(1, 1), (1, 0)]);
    results.set_resolution(None);
    assert_eq!(results.rows.len(), 3);
    assert_eq!(results.total, 4);
}

#[test]
fn merged_results_are_independent_of_completion_order_and_retryable() {
    let sources = [
        Source::TorrentsCsv,
        Source::Torznab("https://secondary.test/".into()),
        Source::FossTorrents,
    ];
    let mut results = Results::new("Linux".into(), &sources);
    let mut archive = page(vec![
        record("Different title", 'A', 50),
        record("BSD", 'c', 7),
    ]);
    archive.entries[1].seeders = None;
    archive.next = Some(50);
    results.finish(1, Ok(archive));
    results.finish(2, Err(anyhow::anyhow!("offline")));
    assert!(results.groups[2].failed);
    assert_eq!(results.groups[2].next, Some(0));
    results.finish(
        0,
        Ok(page(vec![record("Linux", 'a', 3), record("Other", 'b', 9)])),
    );
    assert_eq!(results.total, 3);
    assert_eq!(results.rows[0], (0, 0));
    results.sort(Order::Seeds);
    assert_eq!(results.rows, [(0, 1), (0, 0), (1, 1)]);
    results.sort(Order::Seeds);
    assert_eq!(results.rows, [(0, 0), (0, 1), (1, 1)]);
    results.sort(Order::Size);
    assert_eq!(results.rows, [(0, 0), (1, 1), (0, 1)]);
    results.filter(Some(1));
    assert_eq!(results.rows, [(1, 1), (1, 0)]);
    results.finish(1, Err(anyhow::anyhow!("timeout")));
    assert_eq!(results.groups[1].next, Some(50));
    assert_eq!(results.rows.len(), 2);
    let mut repeated = page(vec![record("Another duplicate", 'a', 0)]);
    repeated.next = Some(100);
    results.finish(1, Ok(repeated));
    assert!(!results.groups[1].failed);
    assert!(results.groups[1].next.is_none());
    results.filter(None);
    assert_eq!(results.total, 3);
}

#[test]
fn catalogs_match_items_beyond_the_subscription_limit_and_page_locally() {
    let base = Source::FossTorrents.url("unused", 0).unwrap();
    let mut xml = String::from("<rss><channel>");
    for index in 0..553 {
        xml.push_str(&format!("<item><title>Linux {index}</title><description>Open OS</description><link>/{index}.torrent</link></item>"));
    }
    xml.push_str("</channel></rss>");
    let records = feeds::entries(&xml, &base, 10_000).unwrap();
    assert_eq!(filter_catalog(&records, "os LINUX 552", 0).entries.len(), 1);
    let catalogs = Catalogs::default();
    *catalogs.foss.lock().unwrap() = Some(Catalog {
        loaded: Instant::now(),
        entries: records.into(),
    });
    let cached = Source::FossTorrents
        .search("Linux", 500, "invalid proxy", &catalogs)
        .unwrap();
    assert_eq!(cached.entries.len(), PAGE);
    assert_eq!(cached.next, Some(550));
    let last = Source::FossTorrents
        .search("linux", 550, "", &catalogs)
        .unwrap();
    assert_eq!(last.entries.len(), 3);
    assert_eq!(last.next, None);
}

#[test]
fn torznab_counts_raw_records_and_stops_on_repeated_pages() {
    let source = Source::Torznab("https://example.invalid/api".into());
    let url = source.url("Linux", 0).unwrap();
    let item = "<item><title>Linux</title><link>/linux.torrent</link></item>";
    let xml = format!(
        "<rss><channel>{}<item/></channel></rss>",
        item.repeat(PAGE - 1)
    );
    let mut results = Results::new("Linux".into(), &[source]);
    results.finish(0, torznab(&xml, &url, 0));
    assert_eq!(results.total, 1);
    assert_eq!(results.groups[0].next, Some(PAGE as u64));

    let repeated = torznab(&xml, &url, PAGE as u64).unwrap();
    assert_eq!(repeated.next, Some(2 * PAGE as u64));
    results.finish(0, Ok(repeated));
    assert_eq!(results.groups[0].next, None);
    assert_eq!(torznab(&xml, &url, u64::MAX).unwrap().next, None);
    let short = xml.replace("<item/>", "");
    assert_eq!(torznab(&short, &url, 0).unwrap().next, None);
}

#[test]
fn torznab_uses_proxy_and_keeps_only_downloadable_torrents() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = proxy.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (stream, _) = proxy.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut client = BufReader::new(stream);
        let mut header = |response: &str| {
            let request = client
                .by_ref()
                .lines()
                .map(Result::unwrap)
                .take_while(|s| !s.is_empty())
                .collect::<Vec<_>>();
            client.get_mut().write_all(response.as_bytes()).unwrap();
            request[0].clone()
        };
        assert_eq!(
            header("HTTP/1.1 200 OK\r\n\r\n"),
            "CONNECT example.invalid:9876 HTTP/1.1"
        );
        let body = r#"<rss xmlns:t="http://torznab.com/schemas/2015/feed"><channel>
            <item><title>Podcast</title><enclosure type="audio/mpeg" url="/music.mp3" /></item>
            <item><title>Page</title><link>/details</link></item>
            <item><title>Example</title><enclosure type="application/x-bittorrent" url="/download?id=1" />
            <t:attr name="infohash" value="AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"/>
            <t:attr name="seeders" value="21"/><t:attr name="peers" value="24"/>
            <t:attr name="size" value="20480"/></item></channel></rss>"#;
        let path = header(&format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        assert_eq!(
            path,
            "GET /api?apikey=example&t=search&q=A%26B+OS&extended=1&limit=50&offset=50 HTTP/1.1"
        );
    });
    let source = Source::Torznab("http://example.invalid:9876/api?apikey=example".into());
    let page = source
        .search("A&B OS", 50, &addr.to_string(), &Catalogs::default())
        .unwrap();
    server.join().unwrap();
    assert_eq!(page.entries.len(), 1);
    let entry = &page.entries[0];
    assert_eq!(entry.target, "http://example.invalid:9876/download?id=1");
    assert_eq!(entry.size, Some(20480));
    assert_eq!(entry.hash, Some("a".repeat(40)));
    assert_eq!(entry.seeders, Some(21));
    assert_eq!(entry.leechers, Some(3));
}
