//! Shared HTTP proxy syntax for aria2, yt-dlp and ureq.
use crate::i18n::t;
use anyhow::{Context, Result, ensure};
use url::Host;

/// ureq may inherit a SOCKS proxy from the environment and fall back to a
/// direct connection when compiled without SOCKS. Reject it before DNS or I/O.
pub fn checked(config: ureq::config::Config) -> Result<ureq::config::Config> {
    if let Some(proxy) = config.proxy() {
        ensure!(
            matches!(
                proxy.protocol(),
                ureq::ProxyProtocol::Http | ureq::ProxyProtocol::Https
            ),
            t("proxy_error")
        );
    }
    Ok(config)
}

pub fn http(raw: &str) -> Result<Option<ureq::Proxy>> {
    let proxy = normalize(raw)?;
    if proxy.is_empty() {
        return Ok(None);
    }
    ureq::Proxy::new(&proxy)
        .map(Some)
        .map_err(|_| anyhow::anyhow!(t("proxy_error")))
}

pub fn normalize(raw: &str) -> Result<String> {
    let raw = raw.trim_matches(' ');
    if raw.is_empty() {
        return Ok(String::new());
    }
    let error = t("proxy_error");
    let authority = match raw.split_once("://") {
        Some((scheme, rest)) => {
            ensure!(scheme.eq_ignore_ascii_case("http"), error);
            rest
        }
        None => raw,
    };
    // Parse the explicit port separately: URL serialization drops HTTP :80.
    let (host, port) = authority.rsplit_once(':').context(error)?;
    ensure!(port.bytes().all(|b| b.is_ascii_digit()), error);
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|p| *p != 0)
        .context(error)?;
    ensure!(
        host.len() <= 253
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)),
        error
    );
    let host = Host::parse(host).ok().context(error)?;
    if let Host::Domain(name) = &host {
        ensure!(
            name.strip_suffix('.')
                .unwrap_or(name)
                .split('.')
                .all(|label| {
                    (1..=63).contains(&label.len())
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                }),
            error
        );
    }
    Ok(format!("http://{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_environment_proxy_cannot_silently_go_direct() {
        use std::{env, process::Command};
        const CHILD: &str = "JETFETCH_TEST_SOCKS";
        if env::var_os(CHILD).is_some() {
            use std::{
                io::{BufRead, BufReader, Write},
                net::TcpListener,
                thread,
            };
            let config = ureq::Agent::config_builder().build();
            assert!(config.proxy().unwrap().is_from_env());
            assert_eq!(checked(config).unwrap_err().to_string(), t("proxy_error"));
            let url = url::Url::parse("https://example.invalid/search").unwrap();
            assert_eq!(
                crate::feeds::request(&url, 2048, "")
                    .unwrap_err()
                    .to_string(),
                t("proxy_error")
            );
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let local =
                url::Url::parse(&format!("http://{}/api", listener.local_addr().unwrap())).unwrap();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                for line in BufReader::new(&stream).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: {url}\r\nContent-Length: 0\r\n\r\n"
                )
                .unwrap();
            });
            assert_eq!(
                crate::feeds::request(&local, 2048, "")
                    .unwrap_err()
                    .to_string(),
                t("proxy_error")
            );
            server.join().unwrap();
            assert!(
                checked(
                    ureq::Agent::config_builder()
                        .proxy(http("localhost:8080").unwrap())
                        .build()
                )
                .is_ok()
            );
            return;
        }
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "proxy::tests::unsupported_environment_proxy_cannot_silently_go_direct",
            ])
            .env(CHILD, "1")
            .env("ALL_PROXY", "socks5://127.0.0.1:1080")
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn canonical_http_authority() {
        for (raw, expected) in [
            ("", ""),
            ("   ", ""),
            (" HTTP://Proxy.Example:80 ", "http://proxy.example:80"),
            ("127.0.0.1:08080", "http://127.0.0.1:8080"),
            ("[0:0::1]:65535", "http://[::1]:65535"),
        ] {
            assert_eq!(normalize(raw).unwrap(), expected);
            assert_eq!(normalize(expected).unwrap(), expected);
        }
    }

    #[test]
    fn reject_invalid_or_sensitive_proxy_without_echoing_it() {
        for raw in [
            "https://host:80",
            "socks5://host:80",
            "http://secret@host:80",
            "user:secret@host:80",
            "@host:80",
            "host:80/",
            "host/path:80",
            "host:80?token=secret",
            "host#secret:80",
            "host:80\n",
            "host\t:80",
            "ho st:80",
            "host\\evil:80",
            "%40host:80",
            ":80",
            "host",
            "host:",
            "host:0",
            "host:+80",
            "host:65536",
            "::1:80",
            "[::1]",
            "a..b:80",
            "-bad:80",
            "host:80:90",
            "host;cmd:80",
        ] {
            assert_eq!(
                format!("{:#}", normalize(raw).unwrap_err()),
                t("proxy_error")
            );
        }
    }
}
