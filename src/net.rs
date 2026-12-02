//! HTTP with a small on-disk cache. API answers are cached for a while,
//! downloaded files are cached by sha1 for good.

use crate::brand;
use crate::report::Monitor;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const HOUR: u64 = 3600;
pub const DAY: u64 = 24 * HOUR;

/// Largest file we'll download (shader packs and resource packs can be big).
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;

pub struct Net {
    agent: ureq::Agent,
    cache_dir: Option<PathBuf>,
    pub offline: bool,
    pub refresh: bool,
    cf_key: Option<String>,
    warned_cache: AtomicBool,
    pub monitor: Arc<Monitor>,
}

#[derive(Debug)]
pub enum NetError {
    Offline,
    NotFound,
    Cancelled,
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Offline => f.write_str("offline mode, network skipped"),
            NetError::NotFound => f.write_str("not found"),
            NetError::Cancelled => f.write_str("stopped"),
        }
    }
}
impl std::error::Error for NetError {}

pub fn is_not_found(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<NetError>(), Some(NetError::NotFound))
}

pub fn is_cancelled(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<NetError>(), Some(NetError::Cancelled))
}

/// With a `portable.txt` next to the program, cache and settings stay in a
/// folder beside it.
pub fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    here.join("portable.txt")
        .is_file()
        .then(|| here.join(format!("{}-data", brand::BIN)))
}

pub fn cache_root() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(brand::CACHE_ENV) {
        return Some(PathBuf::from(p));
    }
    let dir =
        |name| directories::ProjectDirs::from("", "", name).map(|d| d.cache_dir().to_path_buf());
    if let Some(d) = portable_dir() {
        return Some(d.join("cache"));
    }
    let now = dir(brand::DIR_NAME)?;
    if !now.exists()
        && let Some(old) = dir(brand::OLD_DIR_NAME).filter(|o| o.is_dir())
    {
        // Keep what was downloaded under the old name. If this fails, the
        // files are simply fetched again.
        if let Some(d) = now.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::rename(old, &now);
    }
    Some(now)
}

impl Net {
    pub fn new(offline: bool, refresh: bool, use_cache: bool) -> Net {
        Net::with_monitor(offline, refresh, use_cache, Arc::new(Monitor::terminal()))
    }

    /// For callers that want to follow progress themselves, or stop midway.
    pub fn with_monitor(
        offline: bool,
        refresh: bool,
        use_cache: bool,
        monitor: Arc<Monitor>,
    ) -> Net {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent(brand::USER_AGENT)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into();
        let cf_key = std::env::var("CURSEFORGE_API_KEY")
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        Net {
            agent,
            cache_dir: if use_cache { cache_root() } else { None },
            offline,
            refresh,
            cf_key,
            warned_cache: AtomicBool::new(false),
            monitor,
        }
    }

    /// An error once somebody asked to stop.
    pub fn check_cancel(&self) -> Result<()> {
        if self.monitor.is_cancelled() {
            return Err(NetError::Cancelled.into());
        }
        Ok(())
    }

    /// Sleeps, waking up early when asked to stop.
    fn pause(&self, d: Duration) {
        let until = std::time::Instant::now() + d;
        while !self.monitor.is_cancelled() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    /// A Net that never touches the network or disk cache. Used by tests.
    #[cfg(test)]
    pub fn disabled() -> Net {
        let mut n = Net::new(true, false, false);
        n.cf_key = None;
        n
    }

    pub fn cf_key(&self) -> Option<&str> {
        self.cf_key.as_deref()
    }

    pub fn cache_dir(&self) -> Option<&Path> {
        self.cache_dir.as_deref()
    }

    fn cache_path(&self, sub: &str, key: &str) -> Option<PathBuf> {
        self.cache_dir.as_ref().map(|d| d.join(sub).join(key))
    }

    fn cache_read(&self, key: &str, ttl: u64) -> Option<Value> {
        if self.refresh && !self.offline {
            return None;
        }
        let p = self.cache_path("api", &format!("{key}.json"))?;
        let text = std::fs::read_to_string(p).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let t = v["t"].as_u64()?;
        // Offline: stale data beats no data.
        if !self.offline && now().saturating_sub(t) > ttl {
            return None;
        }
        Some(v["body"].clone())
    }

    fn cache_write(&self, key: &str, body: &Value) {
        let Some(p) = self.cache_path("api", &format!("{key}.json")) else {
            return;
        };
        let doc = serde_json::json!({ "t": now(), "body": body });
        if let Err(e) = write_atomic(&p, doc.to_string().as_bytes()) {
            self.cache_warning(&e);
        }
    }

    fn cache_warning(&self, e: &anyhow::Error) {
        if !self.warned_cache.swap(true, Ordering::Relaxed) {
            eprintln!("note: can't write to the cache ({e:#}), continuing without it");
        }
    }

    /// Cached value stored under an arbitrary key (used for per-hash lookups).
    pub fn cached(&self, key: &str, ttl: u64) -> Option<Value> {
        self.cache_read(&crate::hash::sha1(key.as_bytes()), ttl)
    }

    pub fn store(&self, key: &str, v: &Value) {
        self.cache_write(&crate::hash::sha1(key.as_bytes()), v)
    }

    /// GET a JSON document. 404 gives `NetError::NotFound`.
    pub fn get_json(
        &self,
        url: &str,
        query: &[(&str, String)],
        headers: &[(&str, &str)],
        ttl: u64,
    ) -> Result<Value> {
        let mut key_src = format!("GET {url}");
        for (k, v) in query {
            key_src.push_str(&format!("&{k}={v}"));
        }
        let key = crate::hash::sha1(key_src.as_bytes());
        if let Some(v) = self.cache_read(&key, ttl) {
            return Ok(v);
        }
        if self.offline {
            return Err(NetError::Offline.into());
        }
        let v = self.retry(
            || {
                let mut req = self.agent.get(url);
                for (k, v) in query {
                    req = req.query(*k, v);
                }
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                req.call()
            },
            url,
        )?;
        self.cache_write(&key, &v);
        Ok(v)
    }

    pub fn post_json(
        &self,
        url: &str,
        body: &Value,
        headers: &[(&str, &str)],
        ttl: u64,
    ) -> Result<Value> {
        let key = crate::hash::sha1(format!("POST {url} {body}").as_bytes());
        if let Some(v) = self.cache_read(&key, ttl) {
            return Ok(v);
        }
        if self.offline {
            return Err(NetError::Offline.into());
        }
        let v = self.retry(
            || {
                let mut req = self.agent.post(url);
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                req.send_json(body)
            },
            url,
        )?;
        self.cache_write(&key, &v);
        Ok(v)
    }

    fn retry<F>(&self, f: F, url: &str) -> Result<Value>
    where
        F: Fn() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    {
        let mut tries = 0;
        loop {
            self.check_cancel()?;
            tries += 1;
            let mut resp = match f() {
                Ok(r) => r,
                Err(e) if tries < 3 => {
                    self.pause(Duration::from_millis(500 * tries));
                    let _ = e;
                    continue;
                }
                Err(e) => return Err(anyhow!("request to {} failed: {e}", host(url))),
            };
            let status = resp.status().as_u16();
            if status == 429 && tries < 4 {
                let wait = resp
                    .headers()
                    .get("x-ratelimit-reset")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(5)
                    .clamp(1, 60);
                self.monitor.status(&format!(
                    "note: {} rate limit hit, waiting {wait}s",
                    host(url)
                ));
                self.pause(Duration::from_secs(wait));
                continue;
            }
            if status >= 500 && tries < 3 {
                self.pause(Duration::from_millis(800 * tries));
                continue;
            }
            if status == 404 {
                return Err(NetError::NotFound.into());
            }
            if status == 403 && url.contains("curseforge.com") {
                bail!(
                    "CurseForge refused the request (403). Check that CURSEFORGE_API_KEY is valid."
                );
            }
            if !(200..300).contains(&status) {
                let text = resp.body_mut().read_to_string().unwrap_or_default();
                let short: String = text.chars().take(200).collect();
                bail!("{} answered HTTP {status}: {short}", host(url));
            }
            return resp
                .body_mut()
                .with_config()
                .limit(64 * 1024 * 1024)
                .read_json::<Value>()
                .with_context(|| format!("bad JSON from {}", host(url)));
        }
    }

    /// Downloads a file, checking sha1 when given. Files with a known sha1 are
    /// cached forever and come back from disk next time.
    pub fn download(&self, url: &str, sha1: Option<&str>) -> Result<Vec<u8>> {
        if let Some(h) = sha1
            && let Some(p) = self.cache_path("files", &h.to_ascii_lowercase())
            && let Ok(b) = std::fs::read(&p)
        {
            if crate::hash::sha1(&b).eq_ignore_ascii_case(h) {
                return Ok(b);
            }
            let _ = std::fs::remove_file(&p);
        }
        if self.offline {
            return Err(NetError::Offline.into());
        }
        let mut last = None;
        for attempt in 1..=3u64 {
            self.check_cancel()?;
            match self.agent.get(url).call() {
                Ok(mut resp) => {
                    let status = resp.status().as_u16();
                    if status == 404 {
                        return Err(NetError::NotFound.into());
                    }
                    if !(200..300).contains(&status) {
                        last = Some(anyhow!("HTTP {status}"));
                    } else {
                        let body = resp.body_mut().with_config().limit(MAX_DOWNLOAD).reader();
                        match self.read_all(body) {
                            Ok(b) => {
                                let got = crate::hash::sha1(&b);
                                if let Some(h) = sha1
                                    && !got.eq_ignore_ascii_case(h)
                                {
                                    bail!(
                                        "download from {} doesn't match the pack's sha1 (expected {h}, got {got})",
                                        host(url)
                                    );
                                }
                                if let Some(p) = self.cache_path("files", &got)
                                    && let Err(e) = write_atomic(&p, &b)
                                {
                                    self.cache_warning(&e);
                                }
                                return Ok(b);
                            }
                            Err(e) if is_cancelled(&e) => return Err(e),
                            Err(e) => last = Some(e),
                        }
                    }
                }
                Err(e) => last = Some(anyhow!("{e}")),
            }
            self.pause(Duration::from_millis(500 * attempt));
        }
        Err(anyhow!(
            "download from {} failed: {}",
            host(url),
            last.map(|e| e.to_string()).unwrap_or_default()
        ))
    }

    /// Reads a response in pieces so a big download can be stopped.
    fn read_all(&self, mut r: impl std::io::Read) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            self.check_cancel()?;
            match r.read(&mut buf)? {
                0 => return Ok(out),
                n => out.extend_from_slice(&buf[..n]),
            }
        }
    }

    /// A text document, not cached.
    pub fn get_text(&self, url: &str) -> Result<String> {
        if self.offline {
            return Err(NetError::Offline.into());
        }
        self.check_cancel()?;
        let mut resp = self.agent.get(url).call()?;
        match resp.status().as_u16() {
            404 => Err(NetError::NotFound.into()),
            s if !(200..300).contains(&s) => bail!("{} answered HTTP {s}", host(url)),
            _ => Ok(resp
                .body_mut()
                .with_config()
                .limit(32 * 1024 * 1024)
                .read_to_string()?),
        }
    }

    /// A small file without a known hash (project icons), cached by its URL.
    pub fn download_small(&self, url: &str) -> Result<Vec<u8>> {
        let p = self.cache_path("icons", &crate::hash::sha1(url.as_bytes()));
        if let Some(p) = &p
            && let Ok(b) = std::fs::read(p)
        {
            return Ok(b);
        }
        if self.offline {
            return Err(NetError::Offline.into());
        }
        if !url.starts_with("https://") {
            bail!("not an https link");
        }
        self.check_cancel()?;
        let mut resp = self.agent.get(url).call()?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            bail!("HTTP {status}");
        }
        let b = resp
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_vec()?;
        if let Some(p) = p {
            let _ = write_atomic(&p, &b);
        }
        Ok(b)
    }

    /// Cached file by sha1, without going online.
    pub fn cached_file(&self, sha1: &str) -> Option<Vec<u8>> {
        let p = self.cache_path("files", &sha1.to_ascii_lowercase())?;
        let b = std::fs::read(p).ok()?;
        crate::hash::sha1(&b)
            .eq_ignore_ascii_case(sha1)
            .then_some(b)
    }
}

pub fn host(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/').next().unwrap_or(rest)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes to a temp file next to `path`, then renames it into place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    }
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow!("can't write {}: {e}", tmp.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow!("can't write {}: {e}", path.display()));
    }
    Ok(())
}

/// Deletes what's in the cache, and only that: the folder itself may be one
/// the user picked and uses for other things.
pub fn clear_cache(dir: &Path) -> Result<()> {
    for sub in ["api", "files", "icons"] {
        let p = dir.join(sub);
        if p.is_dir() {
            std::fs::remove_dir_all(&p).map_err(|e| anyhow!("can't clear {}: {e}", p.display()))?;
        }
    }
    Ok(())
}

/// Size of the cache and where it is.
pub fn cache_usage(dir: &Path) -> (u64, u64) {
    fn walk(p: &Path, files: &mut u64, bytes: &mut u64) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, files, bytes);
                } else if let Ok(m) = e.metadata() {
                    *files += 1;
                    *bytes += m.len();
                }
            }
        }
    }
    let (mut f, mut b) = (0, 0);
    walk(dir, &mut f, &mut b);
    (f, b)
}
