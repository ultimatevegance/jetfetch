use super::*;
use std::{
    io::Cursor,
    net::IpAddr,
    sync::{Arc, OnceLock},
};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const EDGE: u32 = 560;

#[derive(Default)]
pub(super) struct Covers {
    generation: u64,
    pending: HashSet<(u64, String)>,
    // Reuse HTTPS connections to the small fixed set of artwork services.
    // Custom feed requests always get a separate client and DNS policy.
    builtin: Arc<OnceLock<Option<ureq::Agent>>>,
    // Least recently used first. None caches a failed request.
    cache: Vec<(String, Option<Arc<RenderImage>>)>,
}

impl Downloader {
    /// Call only for source-approved image URLs in visible rows.
    pub(super) fn cover(&mut self, url: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let covers = &mut self.covers;
        if let Some(index) = covers.cache.iter().position(|(key, _)| key == url) {
            let hit = covers.cache.remove(index);
            let image = hit.1.clone();
            covers.cache.push(hit);
            return image;
        }
        if url.is_empty() || covers.pending.len() >= 4 {
            return None;
        }
        let key = (covers.generation, url.to_owned());
        if !covers.pending.insert(key.clone()) {
            return None;
        }
        let proxy = self.library.settings.proxy.clone();
        let raw = key.1.clone();
        let builtin = covers.builtin.clone();
        let job = cx
            .background_executor()
            .spawn(async move { fetch(&raw, &proxy, &builtin) });
        cx.spawn(async move |view, cx| {
            let image = job.await;
            let _ = view.update(cx, move |app, cx| {
                let covers = &mut app.covers;
                covers.pending.remove(&key);
                if covers.generation == key.0 {
                    if covers.cache.len() >= 80
                        && let (_, Some(old)) = covers.cache.remove(0)
                    {
                        cx.drop_image(old, None);
                    }
                    covers.cache.push((key.1, image));
                }
                // A slot opened, even if this was a previous source's request.
                cx.notify();
            });
        })
        .detach();
        None
    }

    pub(super) fn reset_covers(&mut self, cx: &mut Context<Self>) {
        // Keep old jobs counted until they finish, but discard their results.
        self.covers.generation += 1;
        self.covers.builtin = Arc::default();
        for (_, image) in self.covers.cache.drain(..) {
            if let Some(image) = image {
                cx.drop_image(image, None);
            }
        }
        cx.notify();
    }

    pub(super) fn retry_covers(&mut self) {
        self.covers.cache.retain(|(_, image)| image.is_some());
    }
}

fn target(raw: &str) -> Option<url::Url> {
    let url = crate::video::web_url(raw).ok()?;
    let url::Host::Domain(name) = url.host()? else {
        return None; // No IP literals, including noncanonical and mapped addresses.
    };
    let host = name.trim_end_matches('.');
    (url.scheme() == "https"
        && host.contains('.')
        && !host.ends_with(".localhost")
        && !host.ends_with(".local")
        && !host.ends_with(".internal")
        && !host.ends_with(".home.arpa"))
    .then_some(url)
}

// Some system-wide tunnel clients use the benchmarking subnet for synthetic
// DNS. Accept it only for JetFetch's fixed HTTPS artwork endpoints; a
// custom feed must never get to select a private address or redirect there.
fn builtin_artwork(url: &url::Url) -> bool {
    url.port().is_none()
        && url.query().is_none()
        && match url.host_str() {
            Some("studio.blender.org") => url.path().starts_with("/files/public/thumbnail/"),
            Some("archive.org") => url.path().starts_with("/services/img/"),
            Some("images.metahub.space") => crate::feeds::bay::poster_path(url.path()),
            _ => false,
        }
}

// Metahub sometimes serves uncached posters from its live endpoint. Only
// accept that exact host change, with the original, validated IMDb path.
fn live_poster(url: &url::Url, location: &str) -> Option<String> {
    if url.host_str() != Some("images.metahub.space") || !builtin_artwork(url) {
        return None;
    }
    let expected = format!("https://live.metahub.space{}", url.path());
    (location == expected).then_some(expected)
}

// Check the actual connection addresses, avoiding a second DNS lookup.
#[derive(Debug)]
struct PublicResolver {
    builtin: bool,
}

impl PublicResolver {
    fn permits(&self, ip: IpAddr) -> bool {
        public(ip)
            || (self.builtin
                && matches!(ip, IpAddr::V4(v4) if matches!(v4.octets(), [198, 18..=19, ..])))
    }
}

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        // ureq 3.6 passes the configured URI itself for CONNECT. Check
        // identity because NO_PROXY can include the proxy's own hostname:
        // a request URI with the same value still needs address checks.
        if let Some(proxy) = config.proxy()
            && std::ptr::eq(uri, proxy.uri())
        {
            // CONNECT delegates destination DNS. Only trust an implicit proxy
            // with fixed artwork hosts; never retry a custom URL directly.
            if proxy.is_from_env() && !self.builtin {
                return Err(ureq::Error::HostNotFound);
            }
            return DefaultResolver::default().resolve(uri, config, timeout);
        }
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if addresses.iter().all(|addr| self.permits(addr.ip())) {
            Ok(addresses)
        } else {
            Err(ureq::Error::HostNotFound)
        }
    }
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    ip.octets(),
                    [0 | 224.., ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [198, 18..=19, ..]
                )
        }
        IpAddr::V6(ip) => {
            matches!(ip.segments(), [0x2000..=0x3fff, ..])
                && !matches!(
                    ip.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..]
                )
        }
    }
}

fn client(proxy: &str, builtin: bool) -> Option<ureq::Agent> {
    let mut config = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(10)));
    if let Some(proxy) = crate::proxy::http(proxy).ok()? {
        config = config.proxy(Some(proxy));
    }
    let config = crate::proxy::checked(config.build()).ok()?;
    Some(ureq::Agent::with_parts(
        config,
        DefaultConnector::default(),
        PublicResolver { builtin },
    ))
}

fn fetch(
    raw: &str,
    proxy: &str,
    builtin: &OnceLock<Option<ureq::Agent>>,
) -> Option<Arc<RenderImage>> {
    let url = target(raw)?;
    let agent = if builtin_artwork(&url) {
        builtin.get_or_init(|| client(proxy, true)).clone()?
    } else {
        client(proxy, false)?
    };
    let load = |raw: &str| {
        agent
            .get(raw)
            .header(
                "User-Agent",
                concat!("JetFetch/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .ok()
    };
    let mut response = load(url.as_str())?;
    if response.status() == 307 {
        let mut locations = response.headers().get_all("location").iter();
        let live = live_poster(&url, locations.next()?.to_str().ok()?)?;
        if locations.next().is_some() {
            return None;
        }
        response = load(&live)?;
    }
    if !response.status().is_success() {
        return None;
    }
    let data = response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES as u64)
        .read_to_vec()
        .ok()?;
    decode(&data)
}

fn decode(data: &[u8]) -> Option<Arc<RenderImage>> {
    use image::{ImageFormat, ImageReader, Limits};
    if data.len() > MAX_BYTES {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    if image.width().max(image.height()) > EDGE {
        image = image.thumbnail(EDGE, EDGE);
    }
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use super::{
        Cursor, EDGE, MAX_BYTES, PublicResolver, builtin_artwork, decode, live_poster, public,
        target,
    };

    #[test]
    fn environment_proxy_routing() {
        use std::{env, io::Read, net::TcpListener, process::Command, time::Duration};

        const CHILD: &str = "JETFETCH_COVER_PROXY_TEST";
        if env::var_os(CHILD).is_some() {
            let builtin = super::client("", true).unwrap();
            assert!(builtin.config().proxy().unwrap().is_from_env());
            // The listener records CONNECT without replying.
            let _ = builtin
                .get("https://archive.org/services/img/test")
                .config()
                .timeout_global(Some(Duration::from_secs(1)))
                .build()
                .call();
            let custom = super::client("", false).unwrap();
            for (agent, url) in [
                (&builtin, "https://127.0.0.1/"),
                (&custom, "https://custom.invalid/"),
            ] {
                assert!(matches!(
                    agent.get(url).call(),
                    Err(ureq::Error::HostNotFound)
                ));
            }
            let explicit = super::client("127.0.0.1:8080", false).unwrap();
            assert!(!explicit.config().proxy().unwrap().is_from_env());
            return;
        }

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", "ui::covers::tests::environment_proxy_routing"])
            .env(CHILD, "1")
            .env_remove("ALL_PROXY")
            .env_remove("all_proxy")
            .env(
                "HTTPS_PROXY",
                format!("http://{}", listener.local_addr().unwrap()),
            )
            .env("NO_PROXY", "127.0.0.1")
            .status()
            .unwrap();
        assert!(status.success());
        listener.set_nonblocking(true).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        let mut connect = String::new();
        stream.read_to_string(&mut connect).unwrap();
        assert!(connect.starts_with("CONNECT archive.org:443 HTTP/1.1\r\n"));
        assert!(listener.accept().is_err());
    }

    #[test]
    fn allow_only_the_same_poster_at_the_fixed_live_host() {
        let source = target("https://images.metahub.space/poster/medium/tt38807532/img").unwrap();
        let live = "https://live.metahub.space/poster/medium/tt38807532/img";
        assert_eq!(live_poster(&source, live).as_deref(), Some(live));
        for other in [
            live.replace("38807532", "12345678"),
            live.replace("https:", "http:"),
            live.replace(".space", ".space.example.org"),
            format!("{live}?redirect=1"),
        ] {
            assert!(live_poster(&source, &other).is_none());
        }
        assert!(live_poster(&target("https://example.org/cover").unwrap(), live).is_none());
    }

    #[test]
    fn tunnel_dns_is_limited_to_built_in_artwork() {
        for (url, builtin) in [
            (
                "https://studio.blender.org/files/public/thumbnail/a.webp",
                true,
            ),
            ("https://archive.org/services/img/test", true),
            (
                "https://images.metahub.space/poster/medium/tt1234567/img",
                true,
            ),
            ("https://images.metahub.space/poster/medium/user/img", false),
            (
                "https://images.metahub.space/poster/medium/tt1234567/img?next=x",
                false,
            ),
            ("https://archive.org:8443/services/img/test", false),
            ("https://archive.org/services/img/../../private", false),
            ("https://archive.org.example/services/img/test", false),
            ("https://example.org/thumbnail/a.webp", false),
        ] {
            let resolver = PublicResolver {
                builtin: builtin_artwork(&target(url).unwrap()),
            };
            assert_eq!(resolver.permits("198.18.1.120".parse().unwrap()), builtin);
            assert!(!resolver.permits("127.0.0.1".parse().unwrap()));
            assert!(!resolver.permits("10.0.0.1".parse().unwrap()));
        }
    }

    #[test]
    fn require_remote_https() {
        assert!(target("https://archive.org/image.jpg").is_some());
        for raw in [
            "http://archive.org/a",
            "https://user:pass@archive.org/a",
            "https://localhost/a",
            "https://foo.LOCALHOST./a",
            "https://printer.local/a",
            "https://127.1/a",
            "https://[::ffff:10.0.0.1]/a",
        ] {
            assert!(target(raw).is_none());
        }
        for ip in ["127.0.0.1", "10.0.0.1", "169.254.169.254", "::1", "fd00::1"] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn bounded_bgra_thumbnail() {
        let png = |width, height| {
            let mut data = Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]))
                .write_to(&mut data, image::ImageFormat::Png)
                .unwrap();
            data.into_inner()
        };
        let image = decode(&png(800, 200)).unwrap();
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), EDGE as usize * EDGE as usize);
        assert_eq!(&bytes[..4], &[30, 20, 10, 255]);
        assert!(decode(&png(4097, 1)).is_none());
        assert!(decode(b"<svg/>").is_none());
        let mut oversized = png(1, 1);
        oversized.resize(MAX_BYTES + 1, 0);
        assert!(decode(&oversized).is_none());
    }
}
