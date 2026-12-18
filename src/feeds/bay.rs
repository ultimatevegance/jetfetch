//! Public keyword results and separate HD and UHD film / TV charts. The live search
//! returns decimal strings; the precompiled charts return JSON numbers.
use super::{Entry, Kind, clean, indexed_magnet, request, t, web_url};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub const SEARCH: &str = "https://apibay.org/q.php";

fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn imdb_id(value: &str) -> bool {
    value.strip_prefix("tt").is_some_and(|digits| {
        (7..=10).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit())
    })
}

pub(crate) fn poster_path(path: &str) -> bool {
    path.strip_prefix("/poster/medium/")
        .and_then(|rest| rest.strip_suffix("/img"))
        .is_some_and(imdb_id)
}

// Keep the full release name in the magnet, search filter and tooltip. A card
// has room for a short title and (for a series) an episode number.
fn caption(title: &str) -> String {
    let value = title.replace(['.', '_'], " ");
    let mut words = Vec::new();
    for raw in value.split_whitespace() {
        let word = raw.trim_matches(['(', ')', '[', ']']);
        if !words.is_empty()
            && (word
                .parse::<u16>()
                .is_ok_and(|year| (1900..=2100).contains(&year))
                || matches!(
                    word.to_ascii_lowercase().as_str(),
                    "720p"
                        | "1080p"
                        | "2160p"
                        | "4k"
                        | "uhd"
                        | "x264"
                        | "x265"
                        | "webrip"
                        | "web-dl"
                        | "bluray"
                ))
        {
            break;
        }
        words.push(raw);
    }
    words.join(" ")
}

pub(super) fn popular(category: u64, proxy: &str) -> Result<Vec<Entry>> {
    ensure!(matches!(category, 207 | 208 | 211 | 212), t("bad_response"));
    let url = format!("https://apibay.org/precompiled/data_top100_{category}.json");
    let bytes = request(&web_url(&url)?, 2 * 1024 * 1024, proxy)?;
    let entries = parse(&bytes, Some(category)).map_err(|_| anyhow::anyhow!(t("bad_response")))?;
    ensure!(!entries.is_empty(), t("feed_empty"));
    Ok(entries)
}

pub(crate) fn parse(data: &[u8], chart: Option<u64>) -> Result<Vec<Entry>> {
    let json: Value = serde_json::from_slice(data)?;
    let records = json.as_array().context("expected index results")?;
    let mut entries = Vec::new();
    for item in records.iter().take(100) {
        let Some(category @ (100..=499 | 600..=699)) = number(&item["category"]) else {
            // Includes the id=0 "No results returned" placeholder and the
            // adult category, which isn't part of our search or charts.
            continue;
        };
        let Some(raw) = item["name"].as_str() else {
            continue;
        };
        let title = clean(raw, 220);
        if title.is_empty() || chart.is_some_and(|expected| category != expected) {
            continue;
        }
        let Some((hash, target)) = item["info_hash"]
            .as_str()
            .and_then(|hash| indexed_magnet(hash, &title))
        else {
            continue;
        };
        let mut entry = Entry {
            title,
            target,
            hash: Some(hash),
            seeders: number(&item["seeders"]),
            leechers: number(&item["leechers"]),
            size: number(&item["size"]).filter(|n| *n > 0),
            date: number(&item["added"])
                .and_then(|n| jiff::Timestamp::from_second(i64::try_from(n).ok()?).ok())
                .map(|ts| ts.strftime("%Y-%m-%d").to_string())
                .unwrap_or_default(),
            kind: Kind::Magnet,
            summary: String::new(),
            page: None,
            cover: None,
        };
        if chart.is_some() {
            let Some(id) = item["imdb"].as_str().filter(|s| imdb_id(s)) else {
                continue;
            };
            if entry.seeders.unwrap_or_default() == 0 {
                continue;
            }
            entry.summary = caption(&entry.title);
            entry.page = Some(format!("https://www.imdb.com/title/{id}/"));
            entry.cover = Some(format!(
                "https://images.metahub.space/poster/medium/{id}/img"
            ));
        }
        entries.push(entry);
    }
    // Defer title grouping until after text and resolution filters. Otherwise
    // a well-seeded encode can hide every other edition of the same film.
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn typed_keyword_results_and_empty_placeholders() {
        let data = json!([
            {"id":"0","name":"No results returned","info_hash":"0".repeat(40),"category":"0"},
            {"category":"303","name":"Linux & BSD","info_hash":"A".repeat(40),
             "seeders":"16","leechers":"1","size":"42000","added":"1700000000"},
            {"category":"501","name":"Excluded","info_hash":"C".repeat(40)},
            {"category":"200","name":"Malformed","info_hash":"not a hash"}
        ]);
        let rows = parse(data.to_string().as_bytes(), None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hash, Some("a".repeat(40)));
        assert_eq!((rows[0].seeders, rows[0].size), (Some(16), Some(42000)));
        assert_eq!(rows[0].date, "2023-11-14");
        assert!(rows[0].cover.is_none());
        assert!(rows[0].target.ends_with("&dn=Linux+%26+BSD"));
        assert!(parse(b"{}", None).is_err());
    }

    #[test]
    fn chart_preserves_different_editions_and_uses_fixed_artwork_hosts() {
        let data = json!([
            {"category":207,"name":"Film (2026) 720p","info_hash":"a".repeat(40),"seeders":8,"imdb":"tt1234567"},
            {"category":207,"name":"Film.2026.1080p","info_hash":"b".repeat(40),"seeders":180,"imdb":"tt1234567"},
            {"category":207,"name":"Next Title","info_hash":"c".repeat(40),"seeders":9,"imdb":"tt12345678"},
            {"category":207,"name":"Invalid","info_hash":"d".repeat(40),"seeders":900,"imdb":"tt1234567/../x"},
            {"category":208,"name":"Another show","info_hash":"e".repeat(40),"seeders":10,"imdb":"tt7654321"}
        ]);
        let rows = parse(data.to_string().as_bytes(), Some(207)).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].summary, "Film");
        assert_eq!(rows[1].seeders, Some(180));
        assert_eq!(rows[1].hash, Some("b".repeat(40)));
        assert_eq!(
            rows[0].cover.as_deref(),
            Some("https://images.metahub.space/poster/medium/tt1234567/img")
        );
        assert!(poster_path("/poster/medium/tt1234567/img"));
        assert!(!poster_path("/poster/medium/tt1234567/../img"));
    }
}
