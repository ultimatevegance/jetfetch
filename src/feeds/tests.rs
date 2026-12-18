use super::*;

#[test]
fn nyaa_delay_rejects_early_retries_without_extending_cooldown() {
    let start = Instant::now();
    let mut last = None;
    assert!(allow_nyaa(&mut last, start));
    assert!(!allow_nyaa(&mut last, start + Duration::from_millis(4999)));
    assert!(allow_nyaa(&mut last, start + Duration::from_secs(5)));
}

fn feed(xml: &str) -> Vec<Entry> {
    parse(xml, &Url::parse("https://example.org/feed/list").unwrap()).unwrap()
}

#[test]
fn titles_decode_html_without_rewriting_links_or_retaining_controls() {
    let rows = feed(
        r#"<rss><channel><item>
        <title>Linux Mint &amp;ldquo;Zena&amp;rdquo; &amp; BSD</title>
        <description><![CDATA[A & B &lt;b&gt;原版&lt;/b&gt;&#x202e;&lrm;&nbsp;&#8212; &unknown;]]></description>
        <link>https://example.org/file?name=&amp;ldquo;test</link>
        </item></channel></rss>"#,
    );
    assert_eq!(rows[0].title, "Linux Mint “Zena” & BSD");
    assert_eq!(rows[0].summary, "A & B 原版 — &unknown;");
    assert_eq!(rows[0].target, "https://example.org/file?name=&ldquo;test");
    assert_eq!(clean("&#x1F30D;你好", 2), "🌍你");
    assert_eq!(clean("&#x110000; &amp; A & B", 50), "&#x110000; & A & B");
}

#[test]
fn rss_prefers_torrent_then_direct_media_then_page() {
    let rows = feed(
        r#"<rss xmlns:media="http://search.yahoo.com/mrss/"><channel>
        <item><link>/episode</link></item>
        <item><title>Episode</title><link>/episode</link>
          <enclosure type="audio/mpeg" url="play?id=2" length="512"/></item>
        <item><title>Stream</title><link>/watch</link>
          <media:content type="video/mp4" url="/stream.m3u8"/></item>
        <item><title>Movie</title><media:content url="/film.mp4" fileSize="99"/>
          <enclosure url="/film.TORRENT" length="12"/></item>
        <item><title>Episode page</title><link>/episode</link></item>
        </channel></rss>"#,
    );
    assert_eq!(rows.len(), 4);
    assert_eq!((rows[0].kind, rows[0].size), (Kind::Direct, Some(512)));
    assert_eq!(rows[0].target, "https://example.org/feed/play?id=2");
    assert_eq!(rows[0].page.as_deref(), Some("https://example.org/episode"));
    assert_eq!(rows[1].kind, Kind::Page);
    assert_eq!(rows[1].target, "https://example.org/watch");
    assert_eq!((rows[2].kind, rows[2].size), (Kind::Torrent, None));
    assert_eq!(rows[3].title, "Episode page");
}

#[test]
fn atom_media_and_covers_require_the_right_link_and_origin() {
    let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
        <title>Talk</title><link href="/talk" rel="alternate"/>
        <link rel="enclosure" href="/talk.webm" length="123"/>
        <thumbnail url="//tracker.invalid/x"/><image href="https://example.org:8443/x"/>
        <image href="http://example.org/x"/><image href="file:///x"/>
        <link rel="enclosure" type="image/png" href="poster.png"/>
        </entry><entry><title>Article</title><link href="/article.mp4"/>
        <image href="/feed/list?other"/></entry></feed>"#;
    let rows = feed(xml);
    assert_eq!((rows[0].kind, rows[0].size), (Kind::Direct, Some(123)));
    assert_eq!(
        rows[0].cover.as_deref(),
        Some("https://example.org/feed/poster.png")
    );
    assert_eq!(rows[1].kind, Kind::Page);
    assert!(rows[1].cover.is_none());
    let http = Url::parse("http://example.org/feed/list").unwrap();
    assert!(parse(xml, &http).unwrap()[0].cover.is_none());
}

#[test]
fn magnet_identity_comes_from_the_target_even_if_metadata_disagrees() {
    let rows = feed(
        r#"<rss><channel>
        <item><title>Valid</title><link>/details</link>
        <magnetURI>magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA</magnetURI>
        <infohash>bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</infohash></item>
        <item><title>Invalid</title><link>magnet:?xt=urn:btih:bad</link>
        <infohash>aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</infohash></item>
        </channel></rss>"#,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, Kind::Magnet);
    assert_eq!(rows[0].hash, Some("a".repeat(40)));
}

#[test]
fn academic_rss_keeps_dataset_hash_and_size_on_details_link() {
    let hash = "ffee6215c081ebf08ab25545188b8f50c320880e";
    let details = format!("https://academictorrents.com/details/{hash}");
    let rows = feed(&format!(
        r#"<rss xmlns:academictorrents="https://academictorrents.com"><channel>
        <item><title>U.S. EPA Web Archive Mirror</title><category>Dataset</category>
        <infohash>{hash}</infohash><guid>{details}</guid><link>{details}</link>
        <size>230971969118</size></item></channel></rss>"#
    ));
    assert_eq!(rows[0].kind, Kind::Page);
    assert_eq!(rows[0].target, details);
    assert_eq!(rows[0].hash.as_deref(), Some(hash));
    assert_eq!(rows[0].size, Some(230_971_969_118));
}

#[test]
fn archive_snapshot_and_search_have_separate_limits() {
    for (url, rows) in [
        (archive::snapshot_url("film").unwrap(), "500"),
        (archive::url("film", 0).unwrap(), "50"),
    ] {
        assert!(url.query_pairs().any(|(k, v)| k == "rows" && v == rows));
        assert!(url.query_pairs().any(|(k, v)| k == "page" && v == "1"));
    }
    let docs: Vec<_> = (0..501)
        .map(|i| serde_json::json!({"identifier":format!("film{i}"),"title":format!("Film {i}")}))
        .collect();
    let data =
        serde_json::to_vec(&serde_json::json!({"response":{"numFound":501,"docs":docs}})).unwrap();
    let snapshot = archive::parse_snapshot(&data).unwrap();
    assert_eq!(snapshot.len(), 500);
    assert_eq!(snapshot[499].title, "Film 499");
    let search = archive::parse(&data, 0).unwrap();
    assert_eq!(search.entries.len(), 50);
    assert_eq!(search.next, Some(1));
}

#[test]
fn archive_filters_bad_records_and_paginates_by_source_count() {
    let data = br#"{"response":{"numFound":51,"docs":[
        null,{"identifier":"../x","title":"Bad"},{"identifier":"x","title":"<br>"},
        {"identifier":"Film_1.0-a","title":"<b>Film</b>","item_size":450,"year":1950}
    ]}}"#;
    let page = archive::parse(data, 0).unwrap();
    assert_eq!(page.next, Some(1));
    assert_eq!(page.entries.len(), 1);
    let row = &page.entries[0];
    assert_eq!(row.kind, Kind::Torrent);
    assert_eq!(row.title, "Film");
    assert_eq!(row.date, "1950");
    assert_eq!(row.size, Some(450));
    assert_eq!(
        row.target,
        "https://archive.org/download/Film_1.0-a/Film_1.0-a_archive.torrent"
    );
    assert_eq!(archive::parse(data, 1).unwrap().next, None);
    assert!(
        archive::url("film", 1)
            .unwrap()
            .query_pairs()
            .any(|(k, v)| k == "page" && v == "2")
    );
    assert!(archive::url("film", u64::MAX).is_err());
    assert_eq!(archive::parse(data, u64::MAX).unwrap().next, None);
    assert!(archive::parse(br#"{"response":{"docs":{}}}"#, 0).is_err());
    assert!(archive::parse(b"{", 0).is_err());
}
