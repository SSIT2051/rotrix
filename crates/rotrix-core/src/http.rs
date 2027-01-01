//! The plugin-facing HTTP primitive (`capabilities/http.ts` and
//! `capabilities/http-cookies.ts`).
//!
//! A plugin with `permissions: ["http"]` may only reach hosts its manifest lists
//! in `hostPermissions`, and every rule here is the one Motrix enforces: an
//! http/https allowlist, a body cap, a timeout, manual redirect chasing so each
//! hop is re-validated, a `Range` helper and an opt-in cookie jar. A
//! plugin-supplied proxy is refused; only the host-managed route is used.

use crate::plugin_capabilities::CapabilityError;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const HTTP_INVALID_URL: &str = "plugin.http.invalid_url";
pub const HTTP_SCHEME_NOT_ALLOWED: &str = "plugin.http.scheme_not_allowed";
pub const HTTP_INVALID_PROXY: &str = "plugin.http.invalid_proxy";
pub const HTTP_PROXY_SCHEME_UNSUPPORTED: &str = "plugin.http.proxy_scheme_not_supported";
pub const HTTP_GUEST_PROXY_NOT_ALLOWED: &str = "plugin.http.guest_proxy_not_allowed";
pub const HTTP_HOST_NOT_PERMITTED: &str = "plugin.http.host_not_permitted";
pub const HTTP_RESPONSE_TYPE_REQUIRED: &str = "plugin.http.response_type_required";
pub const HTTP_REDIRECT_NOT_ALLOWED: &str = "plugin.http.redirect_not_allowed";
pub const HTTP_TOO_MANY_REDIRECTS: &str = "plugin.http.too_many_redirects";
pub const HTTP_RESPONSE_TOO_LARGE: &str = "plugin.http.response_too_large";
pub const HTTP_TIMEOUT: &str = "plugin.http.timeout";
pub const HTTP_NETWORK: &str = "plugin.http.network";

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MIN_TIMEOUT_MS: u64 = 1_000;
const MAX_TIMEOUT_MS: u64 = 300_000;
const DEFAULT_MAX_BODY: u64 = 50 << 20;
const HARD_MAX_BODY: u64 = 200 << 20;
const MAX_REDIRECTS: usize = 10;

// ---------------------------------------------------------------------------
// Host permission patterns
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum PatternHost {
    Any,
    Exact(String),
    Subdomain(String),
}

#[derive(Debug, Clone)]
struct HostPattern {
    scheme: Option<&'static str>,
    host: PatternHost,
    /// The path glob, split on `*` and compared segment-wise so no regular
    /// expression runs over an untrusted URL.
    path: Vec<String>,
}

/// True when any pattern matches, the way `matchesAnyHostPermission` answers.
/// An empty list matches nothing, which is eligibility rule I29.
pub fn matches_any_host_permission(patterns: &[String], url: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| matches_host_permission(pattern, url))
}

pub fn matches_host_permission(pattern: &str, raw_url: &str) -> bool {
    let Some(parsed) = parse_host_pattern(pattern) else {
        return false;
    };
    // WHATWG `URL` erases a present-but-empty userinfo; inspect the raw
    // authority so every credential form fails closed.
    if has_authority_userinfo(raw_url) {
        return false;
    }
    let Some(url) = ParsedUrl::parse(raw_url) else {
        return false;
    };
    if !matches!(url.scheme.as_str(), "http" | "https") {
        return false;
    }
    if parsed.scheme.is_some_and(|scheme| scheme != url.scheme) {
        return false;
    }
    let Some(host) = canonical_url_host(&url.host) else {
        return false;
    };
    if !matches_pattern_host(&parsed.host, &host) {
        return false;
    }
    let path = uppercase_percent_escapes(&format!("{}{}", url.path, url.query));
    glob_matches(&parsed.path, &path)
}

fn parse_host_pattern(pattern: &str) -> Option<HostPattern> {
    if pattern == "<all_urls>" {
        return Some(HostPattern {
            scheme: None,
            host: PatternHost::Any,
            path: vec!["/".into(), String::new()],
        });
    }
    let separator = pattern.find("://")?;
    if separator == 0 {
        return None;
    }
    let scheme = match &pattern[..separator] {
        "*" => None,
        "http" => Some("http"),
        "https" => Some("https"),
        _ => return None,
    };
    let rest = &pattern[separator + 3..];
    let path_start = rest.find('/')?;
    let raw_host = &rest[..path_start];
    let raw_path = &rest[path_start..];
    if raw_host.is_empty()
        || raw_path.is_empty()
        || raw_path.contains('#')
        || raw_host
            .chars()
            .any(|c| c.is_whitespace() || "\\@?#%".contains(c))
    {
        return None;
    }
    let host = parse_pattern_host(raw_host)?;
    Some(HostPattern {
        scheme,
        host,
        path: uppercase_percent_escapes(raw_path)
            .split('*')
            .map(str::to_string)
            .collect(),
    })
}

fn parse_pattern_host(raw_host: &str) -> Option<PatternHost> {
    if raw_host == "*" {
        return Some(PatternHost::Any);
    }
    if let Some(suffix) = raw_host.strip_prefix("*.") {
        if suffix.contains('*') {
            return None;
        }
        let value = canonical_manifest_host(suffix)?;
        if value.starts_with('[') {
            return None;
        }
        return Some(PatternHost::Subdomain(value));
    }
    if raw_host.contains('*') {
        return None;
    }
    canonical_manifest_host(raw_host).map(PatternHost::Exact)
}

/// Manifest v1 has no port grammar: a colon is only valid inside an IPv6
/// literal.
fn canonical_manifest_host(raw_host: &str) -> Option<String> {
    if raw_host.contains(':') && !(raw_host.starts_with('[') && raw_host.ends_with(']')) {
        return None;
    }
    let probe = format!("http://{}/", raw_host.trim_end_matches('/'));
    let parsed = ParsedUrl::parse(&probe)?;
    if !parsed.userinfo.is_empty() || parsed.port.is_some() {
        return None;
    }
    canonical_url_host(&parsed.host)
}

fn canonical_url_host(hostname: &str) -> Option<String> {
    if hostname.is_empty() {
        return None;
    }
    let lower = hostname.to_lowercase();
    if lower.starts_with('[') {
        return lower.ends_with(']').then_some(lower);
    }
    let trimmed = lower.strip_suffix('.').unwrap_or(&lower);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn matches_pattern_host(pattern: &PatternHost, host: &str) -> bool {
    match pattern {
        PatternHost::Any => true,
        PatternHost::Exact(value) => value == host,
        PatternHost::Subdomain(value) => host == value || host.ends_with(&format!(".{value}")),
    }
}

fn uppercase_percent_escapes(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            out.push('%');
            out.push(bytes[index + 1].to_ascii_uppercase() as char);
            out.push(bytes[index + 2].to_ascii_uppercase() as char);
            index += 3;
        } else {
            out.push(bytes[index] as char);
            index += 1;
        }
    }
    out
}

/// The pattern's `*`-separated pieces in order: first piece is a prefix, last is
/// a suffix, middles are searched in between.
fn glob_matches(parts: &[String], value: &str) -> bool {
    match parts.len() {
        0 => true,
        1 => parts[0] == value,
        _ => {
            let (first, rest) = parts.split_first().expect("non-empty");
            let Some(mut cursor) = value.strip_prefix(first.as_str()) else {
                return false;
            };
            let (last, middles) = rest.split_last().expect("two or more");
            for middle in middles {
                let Some(found) = cursor.find(middle.as_str()) else {
                    return false;
                };
                cursor = &cursor[found + middle.len()..];
            }
            cursor.len() >= last.len() && cursor.ends_with(last.as_str())
        }
    }
}

/// Detect userinfo before normalisation erases an empty username/password.
pub fn has_authority_userinfo(raw_url: &str) -> bool {
    let trimmed = raw_url.trim_start();
    let authority_start = match trimmed.find("://") {
        Some(index) if index > 0 => index + 3,
        _ if trimmed.starts_with("//") => 2,
        _ => return false,
    };
    let authority = &trimmed[authority_start..];
    let end = authority
        .find(['/', '?', '#', '\\'])
        .unwrap_or(authority.len());
    authority[..end].contains('@')
}

// ---------------------------------------------------------------------------
// URL parsing
// ---------------------------------------------------------------------------

/// The subset of WHATWG URL parsing the HTTP rules need. `url` crate parsing
/// would answer `None` for the same inputs, but keeping the fields explicit
/// makes the userinfo rule easy to check.
#[derive(Debug, Clone)]
pub struct ParsedUrl {
    pub scheme: String,
    pub userinfo: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub query: String,
}

impl ParsedUrl {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let separator = trimmed.find("://")?;
        if separator == 0 {
            return None;
        }
        let scheme = trimmed[..separator].to_ascii_lowercase();
        let rest = &trimmed[separator + 3..];
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let (userinfo, host_port) = match authority.rfind('@') {
            Some(index) => (&authority[..index], &authority[index + 1..]),
            None => ("", authority),
        };
        let (host, port) = if host_port.starts_with('[') {
            let close = host_port.find(']')?;
            let host = &host_port[..=close];
            let port = host_port[close + 1..].strip_prefix(':');
            (host.to_string(), port)
        } else {
            match host_port.rsplit_once(':') {
                Some((host, port)) if !host.contains(':') => (host.to_string(), Some(port)),
                _ => (host_port.to_string(), None),
            }
        };
        if host.is_empty() {
            return None;
        }
        let port = match port {
            Some(port) if !port.is_empty() => Some(port.parse::<u16>().ok()?),
            _ => None,
        };
        let tail = &rest[authority_end..];
        let (path, query) = match tail.find('#') {
            Some(index) => (&tail[..index], ""),
            None => match tail.split_once('?') {
                Some((path, query)) => (path, query),
                None => (tail, ""),
            },
        };
        let path = if path.is_empty() { "/" } else { path };
        Some(Self {
            scheme,
            userinfo: userinfo.to_string(),
            host,
            port,
            path: path.to_string(),
            query: if query.is_empty() {
                String::new()
            } else {
                format!("?{query}")
            },
        })
    }

    fn origin(&self) -> String {
        match self.port {
            Some(port) => format!("{}://{}:{}", self.scheme, self.host, port),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }

    fn absolute(&self) -> String {
        format!("{}{}{}", self.origin(), self.path, self.query)
    }

    /// Resolve a `Location` header against this URL: absolute targets pass
    /// through, `//host/path` keeps the scheme and `/path` keeps the origin.
    fn resolve(&self, location: &str) -> Option<Self> {
        let location = location.trim();
        if location.contains("://") {
            return Self::parse(location);
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse(&format!("{}://{rest}", self.scheme));
        }
        if location.starts_with('/') {
            return Self::parse(&format!("{}{}", self.origin(), location));
        }
        let base = self.path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
        Self::parse(&format!("{}{base}/{location}", self.origin()))
    }
}

// ---------------------------------------------------------------------------
// Cookie jar
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// A leading `.` marks a `Domain=` attribute; a bare host is host-only.
    pub domain: String,
    pub path: String,
    /// Milliseconds since the epoch; `None` is a session cookie.
    pub expires_at: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// `parseSetCookie`: `None` when the header is malformed or names a domain the
/// request host does not belong to.
pub fn parse_set_cookie(header: &str, request_url: &str) -> Option<Cookie> {
    let parts: Vec<&str> = header.split(';').map(str::trim).collect();
    let first = *parts.first()?;
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let value = value.trim();
    let url = ParsedUrl::parse(request_url)?;
    let request_host = url.host.to_lowercase();

    let mut domain = request_host.clone();
    let mut path = "/".to_string();
    let mut expires_at: Option<i64> = None;
    let mut secure = false;
    let mut http_only = false;
    let mut max_age_set = false;

    for part in parts.iter().skip(1) {
        if part.is_empty() {
            continue;
        }
        let (attr_name, attr_value) = match part.split_once('=') {
            Some((name, value)) => (name.trim().to_lowercase(), value.trim().to_string()),
            None => (part.to_lowercase(), String::new()),
        };
        match attr_name.as_str() {
            "domain" => {
                if attr_value.is_empty() {
                    continue;
                }
                let raw = attr_value.to_lowercase();
                let normalized = if raw.starts_with('.') {
                    raw
                } else {
                    format!(".{raw}")
                };
                let effective = &normalized[1..];
                if request_host != effective && !request_host.ends_with(&format!(".{effective}")) {
                    return None;
                }
                domain = normalized;
            }
            "path" => {
                path = if attr_value.is_empty() {
                    "/".into()
                } else {
                    attr_value
                }
            }
            "max-age" => {
                if let Ok(seconds) = attr_value.parse::<i64>() {
                    max_age_set = true;
                    expires_at = Some(if seconds <= 0 {
                        0
                    } else {
                        now_ms() + seconds * 1000
                    });
                }
            }
            "expires" if !max_age_set => {
                if let Some(parsed) = parse_http_date(&attr_value) {
                    expires_at = Some(parsed);
                }
            }
            "secure" => secure = true,
            "httponly" => http_only = true,
            _ => {}
        }
    }

    Some(Cookie {
        name: name.to_string(),
        value: value.to_string(),
        domain,
        path,
        expires_at,
        secure,
        http_only,
    })
}

/// The three date shapes servers actually send, plus RFC 850 and asctime.
fn parse_http_date(value: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let cleaned: String = value
        .chars()
        .map(|c| if c == '-' || c == ',' { ' ' } else { c })
        .collect();
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let mut day = None;
    let mut month = None;
    let mut year = None;
    let mut time = None;
    for token in tokens {
        if let Some((hour, rest)) = token.split_once(':') {
            if let Some((minute, second)) = rest.split_once(':') {
                time = Some((
                    hour.parse::<i64>().ok()?,
                    minute.parse::<i64>().ok()?,
                    second.parse::<i64>().ok()?,
                ));
                continue;
            }
        }
        if let Ok(number) = token.parse::<i64>() {
            if number > 31 && year.is_none() {
                year = Some(number);
            } else if day.is_none() {
                day = Some(number);
            }
            continue;
        }
        let lower = token.to_lowercase();
        if let Some(index) = MONTHS.iter().position(|month| *month == lower) {
            month = Some(index as i64);
        }
    }
    let (day, month, mut year, (hour, minute, second)) = (day?, month?, year?, time?);
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    Some(days_from_civil(year, month + 1, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Howard Hinnant's civil-date algorithm, so no date crate is needed.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month_index = (month + 9) % 12;
    let doy = (153 * month_index + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The plugin's cookie jar. Motrix keeps it in SQLite; Rotrix keeps the same
/// rows in a JSON file under the plugin directory.
pub struct CookieJar {
    path: Option<PathBuf>,
    plugin_id: String,
    cookies: Vec<Cookie>,
}

impl CookieJar {
    pub fn in_memory(plugin_id: &str) -> Self {
        Self {
            path: None,
            plugin_id: plugin_id.to_string(),
            cookies: Vec::new(),
        }
    }

    /// Load `<plugins_dir>/<id>/cookies.json`, tolerating a missing or corrupt
    /// file: a plugin losing its jar must not stop the task.
    pub fn load(plugin_dir: &Path, plugin_id: &str) -> Self {
        let path = plugin_dir.join("cookies.json");
        let cookies = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
            .map(|rows| rows.iter().filter_map(cookie_from_json).collect())
            .unwrap_or_default();
        Self {
            path: Some(path),
            plugin_id: plugin_id.to_string(),
            cookies,
        }
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn capture_from_response_headers(&mut self, url: &str, set_cookie: &[String]) {
        let mut changed = false;
        for header in set_cookie {
            let Some(cookie) = parse_set_cookie(header, url) else {
                continue;
            };
            changed = true;
            if cookie.expires_at == Some(0) {
                self.cookies.retain(|existing| {
                    !(existing.domain == cookie.domain
                        && existing.path == cookie.path
                        && existing.name == cookie.name)
                });
                continue;
            }
            match self.cookies.iter_mut().find(|existing| {
                existing.domain == cookie.domain
                    && existing.path == cookie.path
                    && existing.name == cookie.name
            }) {
                Some(existing) => *existing = cookie,
                None => self.cookies.push(cookie),
            }
        }
        if changed {
            self.persist();
        }
    }

    /// `cookieHeader(url)`: the matching cookies as `a=1; b=2`, longest path
    /// first then name, or an empty string.
    pub fn cookie_header(&self, url: &str) -> String {
        let Some(parsed) = ParsedUrl::parse(url) else {
            return String::new();
        };
        let target_host = parsed.host.to_lowercase();
        let target_path = if parsed.path.is_empty() {
            "/".to_string()
        } else {
            parsed.path.clone()
        };
        let is_https = parsed.scheme == "https";
        let now = now_ms();
        let mut matched: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| {
                if cookie.expires_at.is_some_and(|expires| expires <= now) {
                    return false;
                }
                if cookie.secure && !is_https {
                    return false;
                }
                let domain = cookie.domain.to_lowercase();
                let domain_ok = match domain.strip_prefix('.') {
                    Some(bare) => target_host == bare || target_host.ends_with(&format!(".{bare}")),
                    None => target_host == domain,
                };
                if !domain_ok {
                    return false;
                }
                if target_path == cookie.path {
                    return true;
                }
                if cookie.path.ends_with('/') {
                    target_path.starts_with(&cookie.path)
                } else {
                    target_path.starts_with(&format!("{}/", cookie.path))
                }
            })
            .collect();
        matched.sort_by(|left, right| {
            right
                .path
                .len()
                .cmp(&left.path.len())
                .then_with(|| left.name.cmp(&right.name))
        });
        matched
            .iter()
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn list(&self) -> Vec<Cookie> {
        let now = now_ms();
        let mut rows: Vec<Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.expires_at.is_none_or(|expires| expires > now))
            .cloned()
            .collect();
        rows.sort_by(|left, right| {
            right
                .path
                .len()
                .cmp(&left.path.len())
                .then_with(|| left.name.cmp(&right.name))
        });
        rows
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
        self.persist();
    }

    fn persist(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let rows: Vec<Value> = self.cookies.iter().map(cookie_to_json).collect();
        if let Ok(raw) = serde_json::to_string_pretty(&rows) {
            let _ = std::fs::write(path, raw);
        }
    }
}

fn cookie_to_json(cookie: &Cookie) -> Value {
    json!({
        "name": cookie.name,
        "value": cookie.value,
        "domain": cookie.domain,
        "path": cookie.path,
        "expiresAt": cookie.expires_at,
        "secure": cookie.secure,
        "httpOnly": cookie.http_only,
    })
}

fn cookie_from_json(row: &Value) -> Option<Cookie> {
    Some(Cookie {
        name: row.get("name")?.as_str()?.to_string(),
        value: row.get("value")?.as_str()?.to_string(),
        domain: row.get("domain")?.as_str()?.to_string(),
        path: row.get("path")?.as_str()?.to_string(),
        expires_at: row.get("expiresAt").and_then(Value::as_i64),
        secure: row.get("secure").and_then(Value::as_bool).unwrap_or(false),
        http_only: row
            .get("httpOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

/// One response, shaped like Motrix's `HttpResponse`.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    /// Duplicates are preserved, which matters for `set-cookie`.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub final_url: String,
    pub redirected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseType {
    Text,
    Json,
    Bytes,
}

impl ResponseType {
    fn parse(value: Option<&str>) -> Option<Self> {
        match value {
            Some("text") => Some(Self::Text),
            Some("json") => Some(Self::Json),
            Some("bytes") => Some(Self::Bytes),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectMode {
    Follow,
    Manual,
    Error,
}

impl RedirectMode {
    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("manual") => Self::Manual,
            Some("error") => Self::Error,
            _ => Self::Follow,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct HttpRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub content_type: Option<String>,
    pub response_type: Option<ResponseType>,
    pub timeout_ms: Option<u64>,
    pub max_body_bytes: Option<u64>,
    pub redirect: Option<RedirectMode>,
    pub cookies: bool,
    pub range: Option<(u64, i64)>,
    pub proxy: Option<String>,
}

pub struct HttpHost {
    jar: Option<CookieJar>,
    host_permissions: Vec<String>,
    managed_proxy: Option<String>,
    default_timeout: Duration,
    default_max_body: u64,
}

impl HttpHost {
    pub fn new(
        jar: Option<CookieJar>,
        host_permissions: Vec<String>,
        managed_proxy: Option<String>,
    ) -> Self {
        Self {
            jar,
            host_permissions,
            managed_proxy,
            default_timeout: DEFAULT_TIMEOUT,
            default_max_body: DEFAULT_MAX_BODY,
        }
    }

    pub fn jar(&self) -> Option<&CookieJar> {
        self.jar.as_ref()
    }

    pub fn jar_mut(&mut self) -> Option<&mut CookieJar> {
        self.jar.as_mut()
    }

    fn check_host_permitted(&self, url: &ParsedUrl) -> Result<(), CapabilityError> {
        if has_authority_userinfo(&url.absolute()) || !url.userinfo.is_empty() {
            return Err(CapabilityError::coded(
                HTTP_HOST_NOT_PERMITTED,
                "Credential-bearing URLs are outside hostPermissions",
            ));
        }
        if matches_any_host_permission(&self.host_permissions, &url.absolute()) {
            return Ok(());
        }
        Err(CapabilityError::coded(
            HTTP_HOST_NOT_PERMITTED,
            format!(
                "URL is outside the plugin's hostPermissions: {url_absolute}",
                url_absolute = url.absolute()
            ),
        ))
    }

    fn client(&self) -> Result<reqwest::blocking::Client, CapabilityError> {
        let mut builder = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.default_timeout);
        if let Some(proxy) = &self.managed_proxy {
            let parsed = ParsedUrl::parse(proxy)
                .ok_or_else(|| CapabilityError::coded(HTTP_INVALID_PROXY, "Invalid proxy URL"))?;
            if !matches!(parsed.scheme.as_str(), "http" | "https") {
                return Err(CapabilityError::coded(
                    HTTP_PROXY_SCHEME_UNSUPPORTED,
                    format!("Proxy scheme '{}' is not supported", parsed.scheme),
                ));
            }
            let proxy = reqwest::Proxy::all(parsed.absolute()).map_err(|error| {
                CapabilityError::coded(HTTP_INVALID_PROXY, format!("Invalid proxy URL: {error}"))
            })?;
            builder = builder.proxy(proxy);
        }
        builder.build().map_err(|error| {
            CapabilityError::coded(HTTP_NETWORK, format!("Network error: {error}"))
        })
    }

    pub fn request(&mut self, request: &HttpRequest) -> Result<HttpResponse, CapabilityError> {
        if request.response_type.is_none() {
            return Err(CapabilityError::coded(
                HTTP_RESPONSE_TYPE_REQUIRED,
                "responseType is required (text | json | bytes)",
            ));
        }
        if request.proxy.is_some() {
            return Err(CapabilityError::coded(
                HTTP_GUEST_PROXY_NOT_ALLOWED,
                "Plugin-selected proxy endpoints are not allowed",
            ));
        }

        let mut current = parse_and_check(&request.url)?;
        self.check_host_permitted(&current)?;

        let timeout = clamp_timeout(request.timeout_ms, self.default_timeout);
        let max_body = clamp_max_body(request.max_body_bytes, self.default_max_body);
        let redirect = request.redirect.unwrap_or(RedirectMode::Follow);
        let method = if request.method.is_empty() {
            "GET".to_string()
        } else {
            request.method.to_ascii_uppercase()
        };
        let mut headers: Vec<(String, String)> = request.headers.clone();
        if let Some((start, end)) = request.range {
            headers.push(("range".into(), format!("bytes={start}-{end}")));
        }
        if let Some(content_type) = &request.content_type {
            let has_content_type = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
            if !has_content_type {
                headers.push(("content-type".into(), content_type.clone()));
            }
        }

        let client = self.client()?;
        let mut redirected = false;
        let mut hops = 0usize;

        loop {
            if request.cookies {
                if let Some(jar) = &self.jar {
                    let header = jar.cookie_header(&current.absolute());
                    headers.retain(|(name, _)| !name.eq_ignore_ascii_case("cookie"));
                    if !header.is_empty() {
                        headers.push(("cookie".into(), header));
                    }
                }
            }

            let mut outgoing = client.request(
                reqwest::Method::from_bytes(method.as_bytes()).map_err(|error| {
                    CapabilityError::coded(HTTP_NETWORK, format!("Network error: {error}"))
                })?,
                current.absolute(),
            );
            outgoing = outgoing.timeout(timeout);
            for (name, value) in &headers {
                outgoing = outgoing.header(name.as_str(), value.as_str());
            }
            if let Some(body) = &request.body {
                outgoing = outgoing.body(body.clone());
            }

            let response = outgoing.send().map_err(|error| transport_error(&error))?;
            let status = response.status().as_u16();
            let location = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let mut response_headers: Vec<(String, String)> = Vec::new();
            for (name, value) in response.headers() {
                if let Ok(text) = value.to_str() {
                    response_headers.push((name.as_str().to_string(), text.to_string()));
                }
            }

            if request.cookies {
                let set_cookie: Vec<String> = response_headers
                    .iter()
                    .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
                    .map(|(_, value)| value.clone())
                    .collect();
                if !set_cookie.is_empty() {
                    if let Some(jar) = self.jar.as_mut() {
                        jar.capture_from_response_headers(&current.absolute(), &set_cookie);
                    }
                }
            }

            if (300..400).contains(&status) {
                if let Some(location) = location {
                    match redirect {
                        RedirectMode::Manual => {
                            let body = read_body(response, max_body)?;
                            return Ok(HttpResponse {
                                status,
                                headers: response_headers,
                                body,
                                final_url: current.absolute(),
                                redirected,
                            });
                        }
                        RedirectMode::Error => {
                            return Err(CapabilityError::coded(
                                HTTP_REDIRECT_NOT_ALLOWED,
                                format!(
                                    "redirect: 'error' set; refusing to follow {status} to {location}"
                                ),
                            ));
                        }
                        RedirectMode::Follow => {
                            if hops >= MAX_REDIRECTS {
                                return Err(CapabilityError::coded(
                                    HTTP_TOO_MANY_REDIRECTS,
                                    format!("Too many redirects (>{MAX_REDIRECTS})"),
                                ));
                            }
                            let next = current.resolve(&location).ok_or_else(|| {
                                CapabilityError::coded(
                                    HTTP_INVALID_URL,
                                    format!("Invalid URL: {location}"),
                                )
                            })?;
                            if has_authority_userinfo(&location) {
                                return Err(CapabilityError::coded(
                                    HTTP_HOST_NOT_PERMITTED,
                                    "Credential-bearing redirect URLs are outside hostPermissions",
                                ));
                            }
                            self.check_host_permitted(&next)?;
                            current = next;
                            redirected = true;
                            hops += 1;
                            continue;
                        }
                    }
                }
            }

            let body = read_body(response, max_body)?;
            return Ok(HttpResponse {
                status,
                headers: response_headers,
                body,
                final_url: current.absolute(),
                redirected,
            });
        }
    }
}

/// `parseUrl` then `checkScheme`: a URL with no scheme at all is invalid, and a
/// foreign scheme is reported before anything else is inspected.
fn parse_and_check(raw: &str) -> Result<ParsedUrl, CapabilityError> {
    let scheme = raw
        .trim()
        .find("://")
        .filter(|index| *index > 0)
        .map(|index| raw.trim()[..index].to_ascii_lowercase());
    match scheme.as_deref() {
        None => Err(CapabilityError::coded(
            HTTP_INVALID_URL,
            format!("Invalid URL: {raw}"),
        )),
        Some(scheme) if !matches!(scheme, "http" | "https") => Err(CapabilityError::coded(
            HTTP_SCHEME_NOT_ALLOWED,
            format!("URL scheme '{scheme}:' is not allowed; use http: or https:"),
        )),
        Some(_) => ParsedUrl::parse(raw)
            .ok_or_else(|| CapabilityError::coded(HTTP_INVALID_URL, format!("Invalid URL: {raw}"))),
    }
}

fn clamp_timeout(requested: Option<u64>, default: Duration) -> Duration {
    match requested {
        Some(ms) => Duration::from_millis(ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)),
        None => default,
    }
}

fn clamp_max_body(requested: Option<u64>, default: u64) -> u64 {
    match requested {
        Some(bytes) if bytes > 0 => bytes.min(HARD_MAX_BODY),
        _ => default.min(HARD_MAX_BODY),
    }
}

fn transport_error(error: &reqwest::Error) -> CapabilityError {
    if error.is_timeout() {
        return CapabilityError::coded(HTTP_TIMEOUT, "Request timed out");
    }
    CapabilityError::coded(HTTP_NETWORK, format!("Network error: {error}"))
}

/// Read the body up to `max_body` bytes; one byte past the cap fails the
/// request rather than truncating it.
fn read_body(
    response: reqwest::blocking::Response,
    max_body: u64,
) -> Result<Vec<u8>, CapabilityError> {
    let mut buffer = Vec::new();
    let mut handle = response.take(max_body + 1);
    handle.read_to_end(&mut buffer).map_err(|error| {
        CapabilityError::coded(
            HTTP_NETWORK,
            format!("Network error while reading response body: {error}"),
        )
    })?;
    if buffer.len() as u64 > max_body {
        return Err(CapabilityError::coded(
            HTTP_RESPONSE_TOO_LARGE,
            format!("Response body exceeded {max_body} bytes"),
        ));
    }
    Ok(buffer)
}

/// Turn a request map into the typed request, decoding `body.data` and reading
/// the response type.
pub fn request_from_json(args: &Value) -> Result<HttpRequest, CapabilityError> {
    let object = args
        .as_object()
        .ok_or_else(|| CapabilityError::coded(HTTP_INVALID_URL, "Invalid URL: (missing)"))?;
    let url = object
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    match object.get("headers") {
        Some(Value::Array(items)) => {
            for item in items {
                if let (Some(name), Some(value)) = (
                    item.get("name").and_then(Value::as_str),
                    item.get("value").and_then(Value::as_str),
                ) {
                    headers.push((name.to_string(), value.to_string()));
                }
            }
        }
        Some(Value::Object(map)) => {
            for (name, value) in map {
                if let Some(value) = value.as_str() {
                    headers.push((name.clone(), value.to_string()));
                }
            }
        }
        _ => {}
    }

    let mut body = None;
    let mut content_type = None;
    if let Some(spec) = object.get("body") {
        let kind = spec.get("type").and_then(Value::as_str).unwrap_or("string");
        let data = spec.get("data").cloned().unwrap_or(Value::Null);
        match kind {
            "json" => {
                body = Some(serde_json::to_vec(&data).unwrap_or_else(|_| b"null".to_vec()));
                content_type = Some("application/json".to_string());
            }
            "bytes" => {
                body = Some(decode_bytes(&data)?);
            }
            _ => {
                body = Some(match data {
                    Value::String(text) => text.into_bytes(),
                    other => other.to_string().into_bytes(),
                });
            }
        }
    }

    let range = object.get("range").and_then(|range| {
        let start = range.get("start").and_then(Value::as_u64)?;
        let end = range.get("end").and_then(Value::as_i64)?;
        Some((start, end))
    });

    Ok(HttpRequest {
        url,
        method: object
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_string(),
        headers,
        body,
        content_type,
        response_type: ResponseType::parse(object.get("responseType").and_then(Value::as_str)),
        timeout_ms: object.get("timeoutMs").and_then(Value::as_u64),
        max_body_bytes: object.get("maxBodyBytes").and_then(Value::as_u64),
        redirect: Some(RedirectMode::parse(
            object.get("redirect").and_then(Value::as_str),
        )),
        cookies: object.get("cookies").and_then(Value::as_str) == Some("jar"),
        range,
        proxy: object
            .get("proxy")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn decode_bytes(value: &Value) -> Result<Vec<u8>, CapabilityError> {
    let encoded = value.get("base64").and_then(Value::as_str).unwrap_or("");
    base64_decode(encoded)
        .ok_or_else(|| CapabilityError::coded(HTTP_INVALID_URL, "Invalid URL: (bad body)"))
}

pub fn base64_decode(encoded: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(encoded.len() * 3 / 4);
    let mut chunk = [0u8; 4];
    let mut index = 0;
    for byte in encoded.bytes() {
        if byte == b'=' || byte.is_ascii_whitespace() {
            continue;
        }
        chunk[index] = TABLE.iter().position(|entry| *entry == byte)? as u8;
        index += 1;
        if index == 4 {
            out.push((chunk[0] << 2) | (chunk[1] >> 4));
            out.push(((chunk[1] & 15) << 4) | (chunk[2] >> 2));
            out.push(((chunk[2] & 3) << 6) | chunk[3]);
            index = 0;
        }
    }
    match index {
        2 => out.push((chunk[0] << 2) | (chunk[1] >> 4)),
        3 => {
            out.push((chunk[0] << 2) | (chunk[1] >> 4));
            out.push(((chunk[1] & 15) << 4) | (chunk[2] >> 2));
        }
        _ => {}
    }
    Some(out)
}

/// The JSON the guest receives. `bytes` bodies come back as `{ base64 }` and the
/// prelude turns them into a `Uint8Array`.
pub fn response_to_json(response: &HttpResponse, response_type: ResponseType) -> Value {
    let body = match response_type {
        ResponseType::Bytes => json!({ "base64": base64_encode(&response.body) }),
        ResponseType::Text => Value::String(String::from_utf8_lossy(&response.body).into_owned()),
        ResponseType::Json => serde_json::from_slice(&response.body).unwrap_or(Value::Null),
    };
    json!({
        "status": response.status,
        "headers": response
            .headers
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>(),
        "body": body,
        "finalUrl": response.final_url,
        "redirected": response.redirected,
    })
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(first >> 2) as usize] as char);
        out.push(TABLE[(((first & 3) << 4) | (second >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((second & 15) << 2) | (third >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(third & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Unavailable host
// ---------------------------------------------------------------------------

/// What a plugin sees when the runtime cannot host HTTP at all.
pub fn unavailable_host() -> HttpHost {
    HttpHost::new(None, Vec::new(), None)
}

impl Default for HttpHost {
    fn default() -> Self {
        unavailable_host()
    }
}

// ---------------------------------------------------------------------------
// Reachability helpers shared with the lane
// ---------------------------------------------------------------------------

/// Build a request map for `get(url, opts)` and `post(url, body, opts)`.
pub fn shorthand(
    method: &str,
    url: &str,
    body: Option<Value>,
    opts: Option<&Map<String, Value>>,
) -> Value {
    let mut request = Map::new();
    request.insert("url".into(), json!(url));
    request.insert("method".into(), json!(method));
    if let Some(opts) = opts {
        for (key, value) in opts {
            request.insert(key.clone(), value.clone());
        }
    }
    if !request.contains_key("responseType") {
        request.insert("responseType".into(), json!("text"));
    }
    if let Some(body) = body {
        request.insert("body".into(), body);
    }
    Value::Object(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A one-shot HTTP/1.1 server that answers each path from `routes` and
    /// records the request lines it saw.
    fn serve(
        routes: Vec<(&'static str, String)>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = seen.clone();
        let handle = std::thread::spawn(move || {
            let mut handled = 0;
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    return;
                }
                recorded
                    .lock()
                    .unwrap()
                    .push(request_line.trim().to_string());
                let mut headers = Vec::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line == "\r\n" || line == "\n" {
                        break;
                    }
                    headers.push(line.trim().to_string());
                }
                let path = request_line.split_whitespace().nth(1).unwrap_or("/");
                let response = routes
                    .iter()
                    .find(|(route, _)| *route == path)
                    .map(|(_, response)| response.clone())
                    .unwrap_or_else(|| {
                        let echo = headers.join("|");
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                            echo.len(),
                            echo
                        )
                    });
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                handled += 1;
                if handled >= routes.len().max(1) * 2 {
                    return;
                }
            }
        });
        (format!("http://127.0.0.1:{port}"), seen, handle)
    }

    fn get(url: &str, response_type: ResponseType) -> HttpRequest {
        HttpRequest {
            url: url.to_string(),
            method: "GET".into(),
            response_type: Some(response_type),
            ..HttpRequest::default()
        }
    }

    #[test]
    fn host_patterns_follow_the_manifest_match_grammar() {
        let wildcard = vec!["https://*.example.com/*".to_string()];
        assert!(matches_any_host_permission(
            &wildcard,
            "https://a.example.com/x"
        ));
        assert!(matches_any_host_permission(
            &wildcard,
            "https://example.com/x"
        ));
        assert!(!matches_any_host_permission(
            &wildcard,
            "https://badexample.com/x"
        ));
        assert!(!matches_any_host_permission(
            &wildcard,
            "http://a.example.com/x"
        ));

        let exact = vec!["https://example.com/api/*".to_string()];
        assert!(matches_any_host_permission(
            &exact,
            "https://example.com/api/v1?x=1"
        ));
        assert!(!matches_any_host_permission(
            &exact,
            "https://example.com/other"
        ));

        let all = vec!["<all_urls>".to_string()];
        assert!(matches_any_host_permission(
            &all,
            "http://anything.test/path"
        ));
        assert!(!matches_any_host_permission(
            &all,
            "ftp://anything.test/path"
        ));
        assert!(!matches_any_host_permission(
            &all,
            "http://user:pw@anything.test/path"
        ));
        assert!(!matches_any_host_permission(
            &all,
            "http://@anything.test/path"
        ));

        assert!(!matches_any_host_permission(&[], "https://example.com/"));
        assert!(!matches_any_host_permission(
            &["nonsense".into()],
            "https://example.com/"
        ));
    }

    #[test]
    fn a_cookie_header_orders_by_path_length_then_name() {
        let mut jar = CookieJar::in_memory("test");
        jar.capture_from_response_headers(
            "https://example.com/app/page",
            &["a=1; Path=/".into(), "b=2; Path=/app".into()],
        );
        jar.capture_from_response_headers(
            "https://example.com/app/page",
            &["c=3; Path=/app".into()],
        );
        assert_eq!(
            jar.cookie_header("https://example.com/app/page"),
            "b=2; c=3; a=1"
        );
        assert_eq!(jar.cookie_header("https://example.com/other"), "a=1");
        assert_eq!(
            jar.cookie_header("http://example.com/app/page"),
            "b=2; c=3; a=1"
        );
    }

    #[test]
    fn a_cookie_from_another_domain_or_for_https_only_is_skipped() {
        let mut jar = CookieJar::in_memory("test");
        assert!(parse_set_cookie("sid=1; Domain=other.test", "https://example.com/").is_none());
        jar.capture_from_response_headers(
            "https://example.com/",
            &["sid=1; Secure".into(), "gone=1; Max-Age=0".into()],
        );
        assert_eq!(jar.cookie_header("http://example.com/"), "");
        assert_eq!(jar.cookie_header("https://example.com/"), "sid=1");
        assert!(parse_set_cookie("noequals", "https://example.com/").is_none());
        assert!(parse_set_cookie("=value", "https://example.com/").is_none());
    }

    #[test]
    fn a_cookie_jar_round_trips_through_its_file() {
        let home = tempfile::tempdir().unwrap();
        {
            let mut jar = CookieJar::load(home.path(), "test.demo");
            jar.capture_from_response_headers("https://example.com/", &["a=1".into()]);
        }
        let jar = CookieJar::load(home.path(), "test.demo");
        assert_eq!(jar.plugin_id(), "test.demo");
        assert_eq!(jar.cookie_header("https://example.com/"), "a=1");
    }

    #[test]
    fn a_request_follows_redirects_and_reports_the_final_url() {
        let (base, seen, _handle) = serve(vec![
            (
                "/start",
                "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n".into(),
            ),
            (
                "/next",
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".into(),
            ),
        ]);
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        let response = host
            .request(&get(&format!("{base}/start"), ResponseType::Text))
            .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"hello");
        assert!(response.redirected);
        assert_eq!(response.final_url, format!("{base}/next"));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn redirect_error_mode_and_manual_mode_differ() {
        let (base, _seen, _handle) = serve(vec![(
            "/moved",
            "HTTP/1.1 301 Moved\r\nLocation: /elsewhere\r\nContent-Length: 0\r\n\r\n".into(),
        )]);
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        let mut request = get(&format!("{base}/moved"), ResponseType::Text);
        request.redirect = Some(RedirectMode::Error);
        let error = host.request(&request).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(HTTP_REDIRECT_NOT_ALLOWED));

        let mut request = get(&format!("{base}/moved"), ResponseType::Text);
        request.redirect = Some(RedirectMode::Manual);
        let response = host.request(&request).unwrap();
        assert_eq!(response.status, 301);
        assert!(!response.redirected);
        assert_eq!(response.final_url, format!("{base}/moved"));
    }

    #[test]
    fn a_host_outside_the_manifest_is_refused_before_any_connection() {
        let mut host = HttpHost::new(None, vec!["https://allowed.example/*".into()], None);
        let error = host
            .request(&get("https://denied.example/x", ResponseType::Text))
            .unwrap_err();
        assert_eq!(error.code.as_deref(), Some(HTTP_HOST_NOT_PERMITTED));
    }

    #[test]
    fn a_bad_url_a_bad_scheme_and_a_guest_proxy_are_refused() {
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        assert_eq!(
            host.request(&get("not a url", ResponseType::Text))
                .unwrap_err()
                .code
                .as_deref(),
            Some(HTTP_INVALID_URL)
        );
        assert_eq!(
            host.request(&get("file:///etc/passwd", ResponseType::Text))
                .unwrap_err()
                .code
                .as_deref(),
            Some(HTTP_SCHEME_NOT_ALLOWED)
        );
        let mut request = get("https://example.com/", ResponseType::Text);
        request.proxy = Some("http://127.0.0.1:9".into());
        assert_eq!(
            host.request(&request).unwrap_err().code.as_deref(),
            Some(HTTP_GUEST_PROXY_NOT_ALLOWED)
        );
        let mut request = get("https://example.com/", ResponseType::Text);
        request.response_type = None;
        assert_eq!(
            host.request(&request).unwrap_err().code.as_deref(),
            Some(HTTP_RESPONSE_TYPE_REQUIRED)
        );
    }

    #[test]
    fn a_body_past_the_cap_fails_the_request() {
        let (base, _seen, _handle) = serve(vec![(
            "/big",
            "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n0123456789X".into(),
        )]);
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        let mut request = get(&format!("{base}/big"), ResponseType::Text);
        request.max_body_bytes = Some(10);
        let error = host.request(&request).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(HTTP_RESPONSE_TOO_LARGE));
    }

    #[test]
    fn a_range_and_custom_headers_reach_the_server() {
        let (base, seen, _handle) = serve(vec![]);
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        let mut request = get(&format!("{base}/file"), ResponseType::Text);
        request.range = Some((5, 9));
        request.headers.push(("x-plugin".into(), "yes".into()));
        let response = host.request(&request).unwrap();
        assert_eq!(response.status, 200);
        let echo = String::from_utf8_lossy(&response.body).to_string();
        assert!(echo.contains("range: bytes=5-9"), "{echo}");
        assert!(echo.contains("x-plugin: yes"), "{echo}");
        assert_eq!(seen.lock().unwrap()[0], "GET /file HTTP/1.1");
    }

    #[test]
    fn cookies_travel_with_the_jar_and_capture_set_cookie() {
        let (base, seen, _handle) = serve(vec![(
            "/login",
            "HTTP/1.1 200 OK\r\nSet-Cookie: sid=abc; Path=/\r\nContent-Length: 2\r\n\r\nok".into(),
        )]);
        let mut host = HttpHost::new(
            Some(CookieJar::in_memory("test")),
            vec!["<all_urls>".into()],
            None,
        );
        let mut request = get(&format!("{base}/login"), ResponseType::Text);
        request.cookies = true;
        host.request(&request).unwrap();
        assert_eq!(
            host.jar().unwrap().cookie_header(&format!("{base}/next")),
            "sid=abc"
        );
        let mut request = get(&format!("{base}/next"), ResponseType::Text);
        request.cookies = true;
        host.request(&request).unwrap();
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn a_json_response_type_parses_and_bytes_stay_raw() {
        let (base, _seen, _handle) = serve(vec![
            (
                "/json",
                "HTTP/1.1 200 OK\r\nContent-Length: 13\r\n\r\n{\"ok\":true}  ".into(),
            ),
            (
                "/raw",
                "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc".into(),
            ),
        ]);
        let mut host = HttpHost::new(None, vec!["<all_urls>".into()], None);
        let response = host
            .request(&get(&format!("{base}/json"), ResponseType::Json))
            .unwrap();
        let value = response_to_json(&response, ResponseType::Json);
        assert_eq!(value["body"]["ok"], json!(true));
        let response = host
            .request(&get(&format!("{base}/raw"), ResponseType::Bytes))
            .unwrap();
        let value = response_to_json(&response, ResponseType::Bytes);
        assert_eq!(value["body"]["base64"], json!(base64_encode(b"abc")));
    }

    #[test]
    fn a_request_map_becomes_a_typed_request() {
        let args = json!({
            "url": "https://example.com/x",
            "method": "POST",
            "headers": [{ "name": "x-a", "value": "1" }],
            "body": { "type": "json", "data": { "a": 1 } },
            "responseType": "json",
            "redirect": "error",
            "cookies": "jar",
            "range": { "start": 0, "end": 9 },
            "timeoutMs": 5000,
            "maxBodyBytes": 1024
        });
        let request = request_from_json(&args).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.content_type.as_deref(), Some("application/json"));
        assert_eq!(request.body.as_deref(), Some(&b"{\"a\":1}"[..]));
        assert_eq!(request.response_type, Some(ResponseType::Json));
        assert_eq!(request.redirect, Some(RedirectMode::Error));
        assert!(request.cookies);
        assert_eq!(request.range, Some((0, 9)));
        assert_eq!(request.timeout_ms, Some(5000));
        assert_eq!(request.max_body_bytes, Some(1024));
    }
}
