//! Manual stable-release checks. Remote metadata never controls which URL opens.
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use std::{cmp::Ordering, time::Duration};
use ureq::{Body, http::Response};

pub const RELEASES: &str = "https://github.com/ultimatevegance/jetfetch/releases/latest";
const API: &str = "https://api.github.com/repos/ultimatevegance/jetfetch/releases/latest";
const TAG_PREFIX: &str = "https://github.com/ultimatevegance/jetfetch/releases/tag/";
const USER_AGENT: &str = concat!("JetFetch/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, PartialEq, Eq)]
pub enum Release {
    Current,
    Ahead(Version),
    Available(Version),
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn compare(data: &[u8], current: &str) -> Result<Release> {
    let meta: Metadata = serde_json::from_slice(data)?;
    ensure!(!meta.draft && !meta.prerelease, "invalid release");
    compare_tag(&meta.tag_name, current)
}

fn compare_tag(tag: &str, current: &str) -> Result<Release> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    ensure!(tag.len() <= 64, "invalid release");
    let latest = Version::parse(tag)?;
    ensure!(latest.pre.is_empty(), "expected a stable release");
    Ok(match latest.cmp_precedence(&Version::parse(current)?) {
        Ordering::Greater => Release::Available(latest),
        Ordering::Equal => Release::Current,
        Ordering::Less => Release::Ahead(latest),
    })
}

pub fn check(proxy: &str) -> Result<Release> {
    let mut config = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)));
    if let Some(proxy) = crate::proxy::http(proxy)? {
        config = config.proxy(Some(proxy));
    }
    let agent: ureq::Agent = crate::proxy::checked(config.build())?.into();
    let response = agent
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", USER_AGENT)
        .call();
    resolve(response, env!("CARGO_PKG_VERSION"), || {
        agent.head(RELEASES).header("User-Agent", USER_AGENT).call()
    })
}

fn resolve(
    api: Result<Response<Body>, ureq::Error>,
    current: &str,
    head: impl FnOnce() -> Result<Response<Body>, ureq::Error>,
) -> Result<Release> {
    let mut response = match api {
        Err(ureq::Error::StatusCode(403 | 429)) => {
            let redirect = head()?;
            ensure!(redirect.status() == 302, "unexpected redirect status");
            // Read the raw tag without normalizing or following the redirect.
            let mut locations = redirect.headers().get_all("location").iter();
            let location = locations.next().context("missing location")?.to_str()?;
            ensure!(locations.next().is_none(), "ambiguous location");
            let tag = location
                .strip_prefix(TAG_PREFIX)
                .context("invalid location")?;
            return compare_tag(tag, current);
        }
        other => other?,
    };
    ensure!(response.status() == 200, "unexpected status");
    let data = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()?;
    compare(&data, current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn metadata(tag: &str) -> Vec<u8> {
        json!({
            "tag_name": tag, "prerelease": false, "draft": false,
            "html_url": "https://untrusted.invalid/"
        })
        .to_string()
        .into_bytes()
    }

    fn response(status: u16, locations: &[&str], body: Vec<u8>) -> Response<Body> {
        let mut builder = Response::builder().status(status);
        for &location in locations {
            builder = builder.header("Location", location);
        }
        builder.body(Body::builder().data(body)).unwrap()
    }

    #[test]
    fn only_rate_limits_trigger_fallback() {
        for (status, tag, expected) in [
            (403, "v1.0.0", Release::Ahead(Version::new(1, 0, 0))),
            (429, "1.1.0+build", Release::Current),
            (429, "v1.10.0", Release::Available(Version::new(1, 10, 0))),
        ] {
            let result = resolve(Err(ureq::Error::StatusCode(status)), "1.1.0", || {
                Ok(response(302, &[&format!("{TAG_PREFIX}{tag}")], vec![]))
            });
            assert_eq!(result.unwrap(), expected);
        }
        let unexpected = || panic!("unexpected HEAD");
        for status in [401, 404, 500, 503] {
            assert!(resolve(Err(ureq::Error::StatusCode(status)), "1.1.0", unexpected).is_err());
        }
        for status in [200, 302] {
            assert!(resolve(Ok(response(status, &[], vec![])), "1.1.0", unexpected).is_err());
        }
        let api = response(200, &[], metadata("v1.1.0"));
        assert_eq!(
            resolve(Ok(api), "1.1.0", unexpected).unwrap(),
            Release::Current
        );
    }

    #[test]
    fn fallback_requires_one_exact_official_stable_tag_redirect() {
        let check = |status, locations: &[&str]| {
            resolve(Err(ureq::Error::StatusCode(429)), "1.1.0", || {
                Ok(response(status, locations, vec![]))
            })
        };
        let valid = format!("{TAG_PREFIX}v2.0.0");
        for status in [200, 301, 307, 308] {
            assert!(check(status, &[&valid]).is_err());
        }
        assert!(check(302, &[]).is_err());
        assert!(check(302, &[&valid, &valid]).is_err());
        for location in [
            "http://github.com/ultimatevegance/jetfetch/releases/tag/v2.0.0",
            "https://github.com.evil.invalid/ultimatevegance/jetfetch/releases/tag/v2.0.0",
            "https://github.com/other/jetfetch/releases/tag/v2.0.0",
            "/ultimatevegance/jetfetch/releases/tag/v2.0.0",
        ] {
            assert!(check(302, &[location]).is_err());
        }
        for tag in [
            "",
            "vv2.0.0",
            "2.0",
            "2.0.0-rc.1",
            "../2.0.0",
            "2.0.0/",
            "2.0.0?x",
            "2.0.0#x",
            "%762.0.0",
        ] {
            assert!(check(302, &[&format!("{TAG_PREFIX}{tag}")]).is_err());
        }
    }

    #[test]
    fn checks_numeric_precedence_without_suggesting_downgrades() {
        assert_eq!(
            compare(&metadata("v1.0.0"), "1.1.0").unwrap(),
            Release::Ahead(Version::new(1, 0, 0))
        );
        assert_eq!(
            compare(&metadata("1.1.0+build"), "1.1.0").unwrap(),
            Release::Current
        );
        for current in ["1.9.2", "1.10.0-rc.2"] {
            assert_eq!(
                compare(&metadata("v1.10.0"), current).unwrap(),
                Release::Available(Version::new(1, 10, 0))
            );
        }
    }

    #[test]
    fn rejects_drafts_prereleases_and_malformed_metadata() {
        for tag in ["v1.2.0-beta", "v2.0", "vv1.2.3", "1.2.3/other"] {
            assert!(compare(&metadata(tag), "1.1.0").is_err());
        }
        for data in [
            r#"{"tag_name":"v2.0.0","draft":true,"prerelease":false}"#,
            r#"{"tag_name":"v2.0.0","draft":false,"prerelease":true}"#,
            r#"{"tag_name":"v2.0.0"}"#,
            r#"{"message":"rate limit exceeded"}"#,
            "<html>Login</html>",
        ] {
            assert!(compare(data.as_bytes(), "1.1.0").is_err());
        }
    }
}
