use super::*;
use crate::{
    engine::Progress,
    torrent::{SeedLimits, Torrent, trackers},
};
use serde_json::json;

#[test]
fn tracker_settings_are_bounded_idempotent_and_safe_to_display() {
    let values = [
        " HTTPS://Example.ORG:443/announce ",
        "",
        "https://example.org/announce",
        "udp://TRACKER.test:80/a",
        "udp://tracker.test:80/a",
    ];
    let parsed = trackers(&values.map(String::from)).unwrap();
    assert_eq!(
        parsed,
        ["https://example.org/announce", "udp://tracker.test:80/a"]
    );
    assert_eq!(trackers(&parsed).unwrap(), parsed);
    for invalid in [
        "http://user:secret@host/a",
        "https://host/a,https://other/a",
        "udp://host/announce",
        "udp://host:0/a",
        "file:///a",
        "http:///host/a",
        "http://a/b#secret",
        "http://a/b\ninjected",
    ] {
        let err = trackers(&[invalid.into()]).unwrap_err().to_string();
        assert!(!err.contains("secret") && !err.contains(invalid));
    }
    let too_long = format!("https://host/{}", "é".repeat(650));
    assert!(trackers(&[too_long]).is_err());
    let list: Vec<_> = (0..33).map(|i| format!("https://t{i}.test/x")).collect();
    assert!(trackers(&list[..32]).is_ok());
    assert!(trackers(&list).is_err());

    let mut raw = metainfo("test.iso", b"data", "http://127.0.0.1/test.iso");
    let first = "https://first.test/passkey?secret=123";
    let second = "https://second.test/private";
    let header = format!(
        "8:announce{}:{first}13:announce-listll{}:{first}el{}:{second}ee",
        first.len(),
        first.len(),
        second.len()
    );
    raw.splice(1..1, header.bytes());
    let torrent = Torrent::parse(raw).unwrap();
    let manifest = torrent.manifest();
    assert!(manifest.private);
    assert_eq!(manifest.tracker_hosts, ["first.test", "second.test"]);
    assert!(
        !serde_json::to_string(&manifest)
            .unwrap()
            .contains("passkey")
    );
}

#[test]
fn validate_seed_and_network_limits_before_saving() {
    for (minutes, ratio) in [(0., 0.), (0.05, 0.01), (10080., 100.)] {
        SeedLimits { minutes, ratio }.validate().unwrap();
    }
    for (minutes, ratio) in [
        (-1., 0.),
        (0.04, 0.),
        (10081., 0.),
        (0., 0.001),
        (1., 101.),
        (f64::INFINITY, 0.),
        (0., f64::NAN),
    ] {
        assert!(SeedLimits { minutes, ratio }.validate().is_err());
    }
    let mut settings = Settings {
        proxy: "127.0.0.1:8080".into(),
        retry_limit: 11,
        ..Settings::default()
    };
    assert!(settings.validate().is_err());
    settings.retry_limit = 0;
    settings.validate().unwrap();
    assert_eq!(settings.proxy, "http://127.0.0.1:8080");
}

#[test]
fn retry_classification_preserves_privacy_and_skips_permanent_failures() {
    for (code, message, retry) in [
        (
            "1",
            "Failed to establish connection: Connection refused",
            true,
        ),
        ("1", "Unknown failure", false),
        ("2", "timeout", true),
        ("3", "status=404", false),
        ("9", "disk full", false),
        ("19", "DNS failed", true),
        ("22", "Unexpected status. status=403", false),
        ("22", "Unexpected status. status=429", true),
        ("22", "Unexpected status. status=500", true),
        ("24", "auth", false),
        ("29", "unavailable", true),
        ("32", "checksum", false),
    ] {
        let mut raw = json!({
            "status":"error","totalLength":"0","completedLength":"0","downloadSpeed":"0",
            "errorCode": code, "errorMessage":format!("{message} https://host/?secret=1 {message}")
        });
        let failed: Progress = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(failed.retryable(), retry, "{message}");
        assert!(!failed.reason().contains("secret"));
        raw["status"] = json!("removed");
        assert!(!serde_json::from_value::<Progress>(raw).unwrap().retryable());
    }
}

#[test]
fn verification_does_not_trigger_seed_publication() {
    let mut raw = json!({
        "status":"active","seeder":"true","totalLength":"123",
        "completedLength":"123","downloadSpeed":"0"
    });
    let is_seed = |v| serde_json::from_value::<Progress>(v).unwrap().is_seed();
    assert!(is_seed(raw.clone()));
    raw["verifiedLength"] = json!("11");
    assert!(!is_seed(raw.clone()));
    raw["verifiedLength"] = json!(null);
    raw["verifyIntegrityPending"] = json!("true");
    assert!(!is_seed(raw));
}
