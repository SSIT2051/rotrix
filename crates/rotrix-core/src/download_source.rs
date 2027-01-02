//! Port of Motrix's download-source admission:
//! `src/shared/lib/download-source.ts` (syntax and representation only) and
//! `src/core/task/source-admission.ts` (`admitDownloadSources`,
//! `admitHttpSource`).
//!
//! The rules are deliberately pedantic: an ambiguous URL is reported with a
//! correction instead of being silently rewritten, because the discovery layer
//! and the engine must fetch the same bytes. Indices in diagnostics count
//! UTF-16 code units, the way the TypeScript reports them.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use url::Url;

pub const MAX_DOWNLOAD_URL_BYTES: usize = 16 * 1024;
pub const MAX_MIRROR_URIS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceProtocol {
    Http,
    Https,
    Ftp,
    Magnet,
}

impl SourceProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Ftp => "ftp",
            Self::Magnet => "magnet",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            "ftp" => Some(Self::Ftp),
            "magnet" => Some(Self::Magnet),
            _ => None,
        }
    }

    /// `https` and `http` share a family; mirrors and a magnet cannot mix.
    fn family(self) -> Self {
        match self {
            Self::Https => Self::Http,
            other => other,
        }
    }
}

pub const ALL_PROTOCOLS: [SourceProtocol; 4] = [
    SourceProtocol::Http,
    SourceProtocol::Https,
    SourceProtocol::Ftp,
    SourceProtocol::Magnet,
];

pub const WEB_PROTOCOLS: [SourceProtocol; 2] = [SourceProtocol::Http, SourceProtocol::Https];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceReason {
    MissingScheme,
    InvalidHost,
    InvalidPort,
    ControlCharacter,
    InvalidUnicode,
    AmbiguousBackslash,
    InvalidPercentEncoding,
    CredentialsInUrl,
    UnsupportedProtocol,
    UrlTooLong,
    TooManySources,
    AmbiguousStructure,
    UnescapedCharacter,
    InvalidMagnet,
    MixedProtocols,
    UnsupportedInput,
    UnsupportedRequestOptions,
}

impl SourceReason {
    /// The key Motrix builds its message from: `task.add.sourceErrors.<reason>`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingScheme => "missingScheme",
            Self::InvalidHost => "invalidHost",
            Self::InvalidPort => "invalidPort",
            Self::ControlCharacter => "controlCharacter",
            Self::InvalidUnicode => "invalidUnicode",
            Self::AmbiguousBackslash => "ambiguousBackslash",
            Self::InvalidPercentEncoding => "invalidPercentEncoding",
            Self::CredentialsInUrl => "credentialsInUrl",
            Self::UnsupportedProtocol => "unsupportedProtocol",
            Self::UrlTooLong => "urlTooLong",
            Self::TooManySources => "tooManySources",
            Self::AmbiguousStructure => "ambiguousStructure",
            Self::UnescapedCharacter => "unescapedCharacter",
            Self::InvalidMagnet => "invalidMagnet",
            Self::MixedProtocols => "mixedProtocols",
            Self::UnsupportedInput => "unsupportedInput",
            Self::UnsupportedRequestOptions => "unsupportedRequestOptions",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CorrectionAction {
    UseCanonicalUrl,
    UsePathSeparators,
    EncodeLiteralCharacters,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCorrection {
    pub action: CorrectionAction,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceDiagnostic {
    pub reason: SourceReason,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DownloadSourceAnalysis {
    Accepted {
        protocol: SourceProtocol,
        source_url: String,
        request_url: String,
        host: String,
    },
    NeedsCorrection {
        diagnostic: SourceDiagnostic,
        corrections: Vec<SourceCorrection>,
    },
    Rejected {
        diagnostic: SourceDiagnostic,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptedSource {
    pub protocol: SourceProtocol,
    pub source_url: String,
    pub request_url: String,
    pub host: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFailure {
    pub stage: String,
    pub index: usize,
    pub diagnostic: SourceDiagnostic,
}

impl DownloadSourceAnalysis {
    pub fn accepted(&self) -> Option<AcceptedSource> {
        match self {
            Self::Accepted {
                protocol,
                source_url,
                request_url,
                host,
            } => Some(AcceptedSource {
                protocol: *protocol,
                source_url: source_url.clone(),
                request_url: request_url.clone(),
                host: host.clone(),
            }),
            _ => None,
        }
    }

    pub fn diagnostic(&self) -> Option<SourceDiagnostic> {
        match self {
            Self::Accepted { .. } => None,
            Self::NeedsCorrection { diagnostic, .. } | Self::Rejected { diagnostic } => {
                Some(*diagnostic)
            }
        }
    }
}

fn rejected(reason: SourceReason, start: usize, end: usize) -> DownloadSourceAnalysis {
    DownloadSourceAnalysis::Rejected {
        diagnostic: SourceDiagnostic { reason, start, end },
    }
}

fn corrected(
    reason: SourceReason,
    start: usize,
    end: usize,
    corrections: Vec<SourceCorrection>,
) -> DownloadSourceAnalysis {
    let diagnostic = SourceDiagnostic { reason, start, end };
    if corrections.is_empty() {
        return DownloadSourceAnalysis::Rejected { diagnostic };
    }
    DownloadSourceAnalysis::NeedsCorrection {
        diagnostic,
        corrections,
    }
}

fn re(pattern: &'static str, slot: &'static OnceLock<Regex>) -> &'static Regex {
    slot.get_or_init(|| Regex::new(pattern).expect("static pattern"))
}

/// `/%(?![0-9a-f]{2})/i`: the first percent sign that does not start a valid
/// escape.
fn first_bad_percent(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find(|&index| {
        bytes[index] == b'%'
            && !(bytes.len() > index + 2
                && bytes[index + 1].is_ascii_hexdigit()
                && bytes[index + 2].is_ascii_hexdigit())
    })
}

/// `raw.replace(/%(?![0-9a-f]{2})/gi, '%25')`
fn escape_literal_percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && !(bytes.len() > index + 2
                && bytes[index + 1].is_ascii_hexdigit()
                && bytes[index + 2].is_ascii_hexdigit())
        {
            out.push_str("%25");
        } else {
            out.push(text[index..].chars().next().unwrap_or('%'));
        }
        index += text[index..].chars().next().map_or(1, |ch| ch.len_utf8());
    }
    out
}

fn unescaped() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(r#"[ <>"`{}|^]"#, &RE)
}

fn invalid_port_tail() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(r":\d*[^\d\]]*$", &RE)
}

fn digits_tail() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(r":\d+$", &RE)
}

fn scheme_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(r"(?i)^[a-z][a-z0-9+.-]*:", &RE)
}

fn magnet_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(r"(?i)^magnet:\?", &RE)
}

fn structure() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        r"(?i)^[a-z][a-z0-9+.-]*://([^/?#]+)([^?#]*)(\?[^#]*)?(#.*)?$",
        &RE,
    )
}

/// JS string semantics: `length` counts UTF-16 code units, and every index in a
/// diagnostic is a code-unit offset.
struct JsText<'a> {
    text: &'a str,
    units: Vec<u16>,
    /// Byte offset of the first byte of each code unit, plus the text length.
    byte_at: Vec<usize>,
}

impl<'a> JsText<'a> {
    fn new(text: &'a str) -> Self {
        let mut units = Vec::with_capacity(text.len());
        let mut byte_at = Vec::with_capacity(text.len() + 1);
        for (offset, ch) in text.char_indices() {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                units.push(*unit);
                byte_at.push(offset);
            }
        }
        byte_at.push(text.len());
        Self {
            text,
            units,
            byte_at,
        }
    }

    fn len(&self) -> usize {
        self.units.len()
    }

    fn slice(&self, from: usize, to: usize) -> &'a str {
        let start = self.byte_at[from.min(self.units.len())];
        let end = self.byte_at[to.min(self.units.len())];
        &self.text[start..end]
    }

    fn find_char(&self, needle: char, from: usize) -> Option<usize> {
        let needle = needle as u32;
        (from..self.units.len()).find(|&index| self.units[index] as u32 == needle)
    }

    fn find_any(&self, needles: &[char], from: usize) -> Option<usize> {
        (from..self.units.len()).find(|&index| {
            let unit = self.units[index] as u32;
            needles.iter().any(|needle| *needle as u32 == unit)
        })
    }

    /// Character index -> code-unit index, for regex matches found in `&str`.
    fn unit_index(&self, char_index: usize) -> usize {
        let mut units = 0;
        for (index, _) in self.text.char_indices() {
            if index >= char_index {
                break;
            }
            units += self.text[index..]
                .chars()
                .next()
                .map_or(1, |c| c.len_utf16());
        }
        units
    }
}

/// `encodeURIComponent` of one character.
fn encode_uri_component(ch: char) -> String {
    match ch {
        'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '!' | '~' | '*' | '\'' => {
            ch.to_string()
        }
        _ => {
            let mut out = String::new();
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
            out
        }
    }
}

/// Percent-encode everything outside printable ASCII, as `encodeUnicode` does.
fn encode_unicode(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for ch in part.chars() {
        if (' '..='~').contains(&ch) {
            out.push(ch);
        } else {
            out.push_str(&encode_uri_component(ch));
        }
    }
    out
}

/// Syntax and representation only: no network or access-policy checks.
pub fn analyze_download_source(raw: &str, protocols: &[SourceProtocol]) -> DownloadSourceAnalysis {
    analyze_with_protocols(raw, protocols)
}

pub fn analyze_with_protocols(raw: &str, protocols: &[SourceProtocol]) -> DownloadSourceAnalysis {
    let js = JsText::new(raw);
    if js.len() > MAX_DOWNLOAD_URL_BYTES || raw.len() > MAX_DOWNLOAD_URL_BYTES {
        return rejected(SourceReason::UrlTooLong, 0, js.len());
    }
    let mut index = 0;
    while index < js.len() {
        let unit = js.units[index];
        if unit <= 31 || unit == 127 {
            return rejected(SourceReason::ControlCharacter, index, index + 1);
        }
        if (0xd800..=0xdbff).contains(&unit) {
            let next = js.units.get(index + 1).copied().unwrap_or(0);
            if !(0xdc00..=0xdfff).contains(&next) {
                return rejected(SourceReason::InvalidUnicode, index, index + 1);
            }
            index += 1;
        } else if (0xdc00..=0xdfff).contains(&unit) {
            return rejected(SourceReason::InvalidUnicode, index, index + 1);
        }
        index += 1;
    }
    let Some(scheme_end) = scheme_prefix().find(raw).map(|found| found.end()) else {
        return rejected(SourceReason::MissingScheme, 0, js.len());
    };
    let scheme = raw[..scheme_end - 1].to_ascii_lowercase();
    let protocol = SourceProtocol::parse(&scheme);
    let Some(protocol) = protocol.filter(|protocol| protocols.contains(protocol)) else {
        return rejected(SourceReason::UnsupportedProtocol, 0, scheme_end - 1);
    };
    if let Some(start) = first_bad_percent(raw).map(|at| js.unit_index(at)) {
        return corrected(
            SourceReason::InvalidPercentEncoding,
            start,
            start + 1,
            vec![SourceCorrection {
                action: CorrectionAction::EncodeLiteralCharacters,
                url: escape_literal_percent(raw),
            }],
        );
    }
    if protocol == SourceProtocol::Magnet {
        if !magnet_prefix().is_match(raw) {
            return rejected(SourceReason::InvalidMagnet, 0, js.len());
        }
        match magnet::identity_kind(raw) {
            Ok(magnet::IdentityKind::V1 | magnet::IdentityKind::Hybrid) => {}
            Ok(magnet::IdentityKind::V2) | Err(_) => {
                return rejected(SourceReason::InvalidMagnet, 0, js.len())
            }
        }
        let uri = format!("magnet:{}", &raw[scheme_end..]);
        return DownloadSourceAnalysis::Accepted {
            protocol,
            source_url: uri.clone(),
            request_url: uri,
            host: String::new(),
        };
    }
    let query_start = js.find_any(&['?', '#'], 0);
    let structural_end = query_start.unwrap_or(js.len());
    if let Some(backslash) = js.find_char('\\', 0).filter(|at| *at < structural_end) {
        let prefix = js.slice(0, structural_end);
        let suffix = js.slice(structural_end, js.len());
        let path_start = js.find_char('/', scheme_end + 2);
        let mut corrections = vec![SourceCorrection {
            action: CorrectionAction::UsePathSeparators,
            url: format!("{}{}", prefix.replace('\\', "/"), suffix),
        }];
        if raw[scheme_end..].starts_with("//") && path_start.is_some_and(|start| backslash >= start)
        {
            corrections.push(SourceCorrection {
                action: CorrectionAction::EncodeLiteralCharacters,
                url: format!("{}{}", prefix.replace('\\', "%5C"), suffix),
            });
        }
        return corrected(
            SourceReason::AmbiguousBackslash,
            backslash,
            backslash + 1,
            corrections,
        );
    }
    let Ok(parsed) = Url::parse(raw) else {
        let authority = js
            .slice(scheme_end + 2, js.len())
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        let reason = if invalid_port_tail().is_match(authority) || digits_tail().is_match(authority)
        {
            SourceReason::InvalidPort
        } else {
            SourceReason::InvalidHost
        };
        return rejected(reason, scheme_end, structural_end);
    };
    let hostname = parsed.host_str().unwrap_or_default().to_string();
    let Some(parts) = structure().captures(raw) else {
        return corrected(
            SourceReason::AmbiguousStructure,
            scheme_end,
            structural_end,
            vec![SourceCorrection {
                action: CorrectionAction::UseCanonicalUrl,
                url: parsed.to_string(),
            }],
        );
    };
    if hostname.is_empty() {
        return corrected(
            SourceReason::AmbiguousStructure,
            scheme_end,
            structural_end,
            vec![SourceCorrection {
                action: CorrectionAction::UseCanonicalUrl,
                url: parsed.to_string(),
            }],
        );
    }
    let authority = parts.get(1).map_or("", |m| m.as_str());
    let path = parts.get(2).map_or("", |m| m.as_str());
    let query = parts.get(3).map_or("", |m| m.as_str());
    let fragment = parts.get(4).map_or("", |m| m.as_str());
    // Fetch drops an empty query marker while aria2 preserves it.
    if query == "?" {
        let at = js.find_char('?', 0).unwrap_or(0);
        let stripped = strip_empty_query(raw);
        return corrected(
            SourceReason::AmbiguousStructure,
            at,
            at + 1,
            vec![SourceCorrection {
                action: CorrectionAction::UseCanonicalUrl,
                url: stripped,
            }],
        );
    }
    if authority.contains('@') {
        let start = scheme_end + 2;
        let end = start + JsText::new(authority).len();
        return rejected(SourceReason::CredentialsInUrl, start, end);
    }
    if let Some(found) = unescaped().find(raw) {
        let start = js.unit_index(found.start());
        let escaped = unescaped()
            .replace_all(raw, |caps: &regex::Captures| {
                let matched = caps.get(0).expect("whole match").as_str();
                encode_uri_component(matched.chars().next().unwrap_or(' '))
            })
            .into_owned();
        return corrected(
            SourceReason::UnescapedCharacter,
            start,
            start + 1,
            vec![SourceCorrection {
                action: CorrectionAction::EncodeLiteralCharacters,
                url: escaped,
            }],
        );
    }
    let request_path = encode_unicode(if path.is_empty() { "/" } else { path });
    let request_query = encode_unicode(query);
    let raw_host = if authority.starts_with('[') {
        let end = authority.find(']').map_or(0, |at| at + 1);
        &authority[..end]
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let host_rewritten = !raw_host.starts_with('[')
        && !raw_host.is_empty()
        && raw_host.chars().all(|ch| (' '..='~').contains(&ch))
        && raw_host.to_ascii_lowercase() != hostname;
    let parsed_query = parsed
        .query()
        .map_or(String::new(), |value| format!("?{value}"));
    if host_rewritten
        || request_path != parsed.path()
        || (!request_query.is_empty() && request_query != parsed_query)
    {
        return corrected(
            SourceReason::AmbiguousStructure,
            scheme_end + 2,
            structural_end,
            vec![SourceCorrection {
                action: CorrectionAction::UseCanonicalUrl,
                url: parsed.to_string(),
            }],
        );
    }
    let host = match parsed.port() {
        Some(port) => format!("{hostname}:{port}"),
        None => hostname.clone(),
    };
    let request_url = format!("{scheme}://{host}{request_path}{request_query}");
    let source_url = format!("{request_url}{}", encode_unicode(fragment));
    if source_url.len() > MAX_DOWNLOAD_URL_BYTES {
        return rejected(SourceReason::UrlTooLong, 0, js.len());
    }
    DownloadSourceAnalysis::Accepted {
        protocol,
        source_url,
        request_url,
        host,
    }
}

/// `raw.replace(/\?(?=#|$)/, '')`: the first `?` that ends the URL or starts
/// the fragment.
fn strip_empty_query(raw: &str) -> String {
    let bytes: Vec<char> = raw.chars().collect();
    for (index, ch) in bytes.iter().enumerate() {
        if *ch == '?' {
            match bytes.get(index + 1) {
                None => {
                    return bytes[..index].iter().collect();
                }
                Some('#') => {
                    let mut out: String = bytes[..index].iter().collect();
                    out.extend(bytes[index + 1..].iter());
                    return out;
                }
                Some(_) => return raw.to_string(),
            }
        }
    }
    raw.to_string()
}

/// `admitDownloadSources`: the whole list must be acceptable and homogeneous.
pub fn admit_download_sources(
    uris: &[String],
    stage: &str,
    protocols: &[SourceProtocol],
) -> Result<Vec<AcceptedSource>, SourceFailure> {
    let too_many = SourceFailure {
        stage: stage.to_string(),
        index: 0,
        diagnostic: SourceDiagnostic {
            reason: SourceReason::TooManySources,
            start: 0,
            end: 0,
        },
    };
    if uris.is_empty() || uris.len() > MAX_MIRROR_URIS {
        return Err(too_many);
    }
    let mut accepted = Vec::with_capacity(uris.len());
    for (index, uri) in uris.iter().enumerate() {
        match analyze_download_source(uri, protocols).accepted() {
            Some(source) => accepted.push(source),
            None => {
                let diagnostic = analyze_download_source(uri, protocols)
                    .diagnostic()
                    .unwrap_or(SourceDiagnostic {
                        reason: SourceReason::UnsupportedInput,
                        start: 0,
                        end: 0,
                    });
                return Err(SourceFailure {
                    stage: stage.to_string(),
                    index,
                    diagnostic,
                });
            }
        }
    }
    let family = |source: &AcceptedSource| source.protocol.family();
    if accepted
        .iter()
        .any(|source| family(source) != family(&accepted[0]))
        || (accepted[0].protocol == SourceProtocol::Magnet && accepted.len() != 1)
    {
        return Err(SourceFailure {
            stage: stage.to_string(),
            index: 0,
            diagnostic: SourceDiagnostic {
                reason: SourceReason::MixedProtocols,
                start: 0,
                end: 0,
            },
        });
    }
    Ok(accepted)
}

pub fn admit_http_source(uri: &str, stage: &str) -> Result<String, SourceFailure> {
    let sources = admit_download_sources(&[uri.to_string()], stage, &WEB_PROTOCOLS)?;
    Ok(sources[0].request_url.clone())
}

/// Port of `parseMagnet` from `@motrix/torrent/magnet`, limited to the identity
/// rules the admission check needs (a v2-only magnet is refused).
pub mod magnet {
    use regex::Regex;
    use std::sync::OnceLock;

    pub const MAX_MAGNET_BYTES: usize = 65_536;
    pub const MAX_PARAMETERS: usize = 1024;

    /// `parseMagnet` throws a `TorrentError` for every refusal; the admission
    /// check only needs to know that it refused.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MagnetError;

    impl std::fmt::Display for MagnetError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("invalid magnet")
        }
    }

    impl std::error::Error for MagnetError {}

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum IdentityKind {
        V1,
        V2,
        Hybrid,
    }

    fn btih() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new(r"(?i)^[a-f0-9]{40}$").expect("static pattern"))
    }

    fn base32() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new(r"(?i)^[a-z2-7]{32}$").expect("static pattern"))
    }

    fn multihash() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new(r"^1220[a-f0-9]{64}$").expect("static pattern"))
    }

    fn selection() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| {
            Regex::new(r"^(0|[1-9][0-9]*)(-(0|[1-9][0-9]*))?$").expect("static pattern")
        })
    }

    /// `normalizeBtih`: 40 hex characters, or 32 Base32 characters.
    fn normalize_btih(value: &str) -> Option<String> {
        if btih().is_match(value) {
            return Some(value.to_ascii_lowercase());
        }
        if !base32().is_match(value) {
            return None;
        }
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut accumulator: u32 = 0;
        let mut bits: u32 = 0;
        let mut out = String::new();
        for byte in value.to_ascii_uppercase().bytes() {
            let index = alphabet.iter().position(|candidate| *candidate == byte)? as u32;
            accumulator = (accumulator << 5) | index;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                out.push_str(&format!("{:02x}", (accumulator >> bits) & 255));
                accumulator &= (1 << bits) - 1;
            }
        }
        Some(out)
    }

    /// `decodeURIComponent(uri.replace(/\+/g, ' '))` must not throw.
    fn valid_escapes(text: &str) -> bool {
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len()
                    || !bytes[index + 1].is_ascii_hexdigit()
                    || !bytes[index + 2].is_ascii_hexdigit()
                {
                    return false;
                }
                index += 3;
            } else {
                index += 1;
            }
        }
        true
    }

    fn percent_decode(value: &str) -> Option<String> {
        let bytes = value.as_bytes();
        let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'+' => {
                    out.push(b' ');
                    index += 1;
                }
                b'%' => {
                    let hex = value.get(index + 1..index + 3)?;
                    out.push(u8::from_str_radix(hex, 16).ok()?);
                    index += 3;
                }
                byte => {
                    out.push(byte);
                    index += 1;
                }
            }
        }
        String::from_utf8(out).ok()
    }

    /// `[...new URLSearchParams(...)]`, decoded.
    fn parameters(raw: &str) -> Option<Vec<(String, String)>> {
        let mut out = Vec::new();
        for pair in raw.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = match pair.split_once('=') {
                Some((key, value)) => (key, value),
                None => (pair, ""),
            };
            out.push((percent_decode(key)?, percent_decode(value)?));
        }
        Some(out)
    }

    pub fn identity_kind(uri: &str) -> Result<IdentityKind, MagnetError> {
        if uri.encode_utf16().count() > MAX_MAGNET_BYTES {
            return Err(MagnetError);
        }
        if uri.len() < 8 || !uri[..8].eq_ignore_ascii_case("magnet:?") || uri.contains('#') {
            return Err(MagnetError);
        }
        if !valid_escapes(&uri.replace('+', " ")) {
            return Err(MagnetError);
        }
        let parameters = parameters(&uri[8..]).ok_or(MagnetError)?;
        if parameters.len() > MAX_PARAMETERS {
            return Err(MagnetError);
        }
        let values = |name: &str| -> Vec<&str> {
            parameters
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .collect()
        };
        let mut v1: Option<String> = None;
        let mut v2: Option<String> = None;
        for topic in values("xt") {
            if topic.len() >= 9 && topic[..9].eq_ignore_ascii_case("urn:btih:") {
                let hash = normalize_btih(&topic[9..]).ok_or(MagnetError)?;
                if v1.as_ref().is_some_and(|existing| existing != &hash) {
                    return Err(MagnetError);
                }
                v1 = Some(hash);
            } else if topic.len() >= 9 && topic[..9].eq_ignore_ascii_case("urn:btmh:") {
                let hash = topic[9..].to_ascii_lowercase();
                if !multihash().is_match(&hash) {
                    return Err(MagnetError);
                }
                let digest = hash[4..].to_string();
                if v2.as_ref().is_some_and(|existing| existing != &digest) {
                    return Err(MagnetError);
                }
                v2 = Some(digest);
            }
        }
        if v1.is_none() && v2.is_none() {
            return Err(MagnetError);
        }
        let selections = values("so");
        if selections.len() > 1 {
            return Err(MagnetError);
        }
        if let Some(selection) = selections.first() {
            for range in selection.split(',') {
                let Some(captures) = selection_regex().captures(range) else {
                    return Err(MagnetError);
                };
                let start: f64 = captures
                    .get(1)
                    .and_then(|m| m.as_str().parse().ok())
                    .ok_or(MagnetError)?;
                let end: f64 = match captures.get(3) {
                    Some(matched) => matched.as_str().parse().map_err(|_| MagnetError)?,
                    None => start,
                };
                if !start.is_finite() || !end.is_finite() || end < start {
                    return Err(MagnetError);
                }
            }
        }
        Ok(match (v1.is_some(), v2.is_some()) {
            (true, true) => IdentityKind::Hybrid,
            (true, false) => IdentityKind::V1,
            (false, true) => IdentityKind::V2,
            (false, false) => return Err(MagnetError),
        })
    }

    fn selection_regex() -> &'static Regex {
        selection()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze(raw: &str) -> DownloadSourceAnalysis {
        analyze_download_source(raw, &ALL_PROTOCOLS)
    }

    fn reason(raw: &str) -> SourceReason {
        analyze(raw).diagnostic().expect("rejected").reason
    }

    const HASH: &str = "a03e3f9a05341aa336e9d9d3f06b33cddafe0bdc";

    #[test]
    fn accepted_urls_keep_the_executable_representation() {
        for (input, request_url) in [
            (
                "https://example.com/a//b?x=%2f&x=%2F&empty=&plus=+&space=%20&nested=%252F",
                "https://example.com/a//b?x=%2f&x=%2F&empty=&plus=+&space=%20&nested=%252F",
            ),
            (
                "HTTPS://EXAMPLE.COM:443/文件?键=值&sig=a%2Fb%5Cc",
                "https://example.com/%E6%96%87%E4%BB%B6?%E9%94%AE=%E5%80%BC&sig=a%2Fb%5Cc",
            ),
            ("https://例子.测试/a", "https://xn--fsqu00a.xn--0zwm56d/a"),
            (
                "https://example.com/a?x=one\\two",
                "https://example.com/a?x=one\\two",
            ),
            (
                "https://example.com/a?x=%00%0D%0A#view",
                "https://example.com/a?x=%00%0D%0A",
            ),
            ("http://[::1]:8080/file", "http://[::1]:8080/file"),
            ("ftp://example.com/file.zip", "ftp://example.com/file.zip"),
        ] {
            let result = analyze(input);
            assert_eq!(
                result.accepted().map(|source| source.request_url),
                Some(request_url.to_string()),
                "{input}"
            );
            let source_url = result.accepted().unwrap().source_url;
            assert_eq!(analyze(&source_url), result, "{input} stable");
        }
    }

    #[test]
    fn magnet_topics_are_not_trimmed() {
        for space in ["%20", "%09", "%0A", "%C2%A0"] {
            for topic in [format!("{space}{HASH}"), format!("{HASH}{space}")] {
                assert_eq!(
                    reason(&format!("magnet:?xt=urn:btih:{topic}")),
                    SourceReason::InvalidMagnet
                );
            }
        }
    }

    #[test]
    fn rejects_before_a_forgiving_parser_can_hide_the_error() {
        for (input, expected) in [
            ("example.com/a", SourceReason::MissingScheme),
            ("https://a/\tfile", SourceReason::ControlCharacter),
            ("https://a/\u{7f}file", SourceReason::ControlCharacter),
            ("https://a:70000/f", SourceReason::InvalidPort),
            ("https://[:::1]/a", SourceReason::InvalidHost),
            ("https://user:pass@a/f", SourceReason::CredentialsInUrl),
            ("https://@a/f", SourceReason::CredentialsInUrl),
            ("file:///tmp/a", SourceReason::UnsupportedProtocol),
            ("ftps://a/f", SourceReason::UnsupportedProtocol),
            ("sftp://a/f", SourceReason::UnsupportedProtocol),
            ("magnet:?xt=urn:btih:bad", SourceReason::InvalidMagnet),
        ] {
            assert_eq!(reason(input), expected, "{input}");
        }
    }

    #[test]
    fn offers_a_correction_without_executing_the_url() {
        for (input, expected) in [
            ("https://example.com?", SourceReason::AmbiguousStructure),
            ("https:example.com/a", SourceReason::AmbiguousStructure),
            ("https:////example.com/a", SourceReason::AmbiguousStructure),
            ("https://a/dir\\file", SourceReason::AmbiguousBackslash),
            (
                "https://good.test\\@other.test/a",
                SourceReason::AmbiguousBackslash,
            ),
            ("https://a/a b", SourceReason::UnescapedCharacter),
            ("https://a/file%ZZ", SourceReason::InvalidPercentEncoding),
            ("https://a/a/../b", SourceReason::AmbiguousStructure),
            ("https://a/%2e%2e/b", SourceReason::AmbiguousStructure),
            ("http://127.1/a", SourceReason::AmbiguousStructure),
            ("http://0x7f000001/a", SourceReason::AmbiguousStructure),
            ("https://a/?sig='value'", SourceReason::AmbiguousStructure),
        ] {
            let result = analyze(input);
            assert!(
                matches!(result, DownloadSourceAnalysis::NeedsCorrection { .. }),
                "{input}: {result:?}"
            );
            assert_eq!(result.diagnostic().unwrap().reason, expected, "{input}");
        }
    }

    #[test]
    fn offers_both_meanings_of_a_path_backslash() {
        let result = analyze("https://a/dir\\file?sig=%2f+%252F");
        let DownloadSourceAnalysis::NeedsCorrection { corrections, .. } = result else {
            panic!("expected a correction");
        };
        assert_eq!(
            corrections,
            vec![
                SourceCorrection {
                    action: CorrectionAction::UsePathSeparators,
                    url: "https://a/dir/file?sig=%2f+%252F".into(),
                },
                SourceCorrection {
                    action: CorrectionAction::EncodeLiteralCharacters,
                    url: "https://a/dir%5Cfile?sig=%2f+%252F".into(),
                },
            ]
        );
    }

    #[test]
    fn oversized_encoded_unicode_is_refused_after_encoding() {
        let unicode = "界".repeat(2000);
        for suffix in [
            unicode.clone(),
            format!("?q={unicode}"),
            format!("#{unicode}"),
        ] {
            assert_eq!(
                reason(&format!("https://example.com/{suffix}")),
                SourceReason::UrlTooLong
            );
        }
    }

    #[test]
    fn admission_requires_a_homogeneous_list() {
        let web = |uri: &str| uri.to_string();
        let accepted = admit_download_sources(
            &[
                web("https://a/f.bin"),
                web("http://b/f.bin"),
                web("https://c/f.bin"),
            ],
            "input",
            &ALL_PROTOCOLS,
        )
        .expect("http mirrors are one family");
        assert_eq!(accepted.len(), 3);
        let mixed = admit_download_sources(
            &[web("https://a/f.bin"), web("ftp://b/f.bin")],
            "input",
            &ALL_PROTOCOLS,
        )
        .expect_err("families cannot mix");
        assert_eq!(mixed.diagnostic.reason, SourceReason::MixedProtocols);
        assert_eq!(mixed.index, 0);
        let magnet = admit_download_sources(
            &[
                web(&format!("magnet:?xt=urn:btih:{HASH}")),
                web("https://a/f.bin"),
            ],
            "input",
            &ALL_PROTOCOLS,
        )
        .expect_err("a magnet cannot carry mirrors");
        assert_eq!(magnet.diagnostic.reason, SourceReason::MixedProtocols);
        let none = admit_download_sources(&[], "input", &ALL_PROTOCOLS).expect_err("empty");
        assert_eq!(none.diagnostic.reason, SourceReason::TooManySources);
        let many = admit_download_sources(
            &vec!["https://a/f.bin".to_string(); MAX_MIRROR_URIS + 1],
            "input",
            &ALL_PROTOCOLS,
        )
        .expect_err("too many");
        assert_eq!(many.diagnostic.reason, SourceReason::TooManySources);
    }

    #[test]
    fn admission_reports_the_offending_index() {
        let failure = admit_download_sources(
            &[
                "https://a/f.bin".to_string(),
                "javascript:alert(1)".to_string(),
            ],
            "resolution",
            &ALL_PROTOCOLS,
        )
        .expect_err("the second source is not a download");
        assert_eq!(failure.index, 1);
        assert_eq!(failure.stage, "resolution");
        assert_eq!(failure.diagnostic.reason, SourceReason::UnsupportedProtocol);
    }

    #[test]
    fn http_admission_returns_the_request_url() {
        assert_eq!(
            admit_http_source("HTTPS://EXAMPLE.COM:443/a", "resolution").unwrap(),
            "https://example.com/a"
        );
        assert_eq!(
            admit_http_source("ftp://a/f", "resolution")
                .expect_err("ftp is not http")
                .diagnostic
                .reason,
            SourceReason::UnsupportedProtocol
        );
    }

    #[test]
    fn magnet_identities_follow_the_torrent_rules() {
        assert_eq!(
            magnet::identity_kind(&format!("magnet:?xt=urn:btih:{HASH}")),
            Ok(magnet::IdentityKind::V1)
        );
        let base32 = "MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U";
        assert_eq!(
            magnet::identity_kind(&format!("magnet:?xt=urn:btih:{base32}")),
            Ok(magnet::IdentityKind::V1)
        );
        let v2 = format!("1220{}", "a".repeat(64));
        assert_eq!(
            magnet::identity_kind(&format!("magnet:?xt=urn:btmh:{v2}")),
            Ok(magnet::IdentityKind::V2)
        );
        assert_eq!(
            magnet::identity_kind(&format!("magnet:?xt=urn:btih:{HASH}&xt=urn:btmh:{v2}")),
            Ok(magnet::IdentityKind::Hybrid)
        );
        for bad in [
            "magnet:?xt=urn:btih:bad".to_string(),
            format!("magnet:?xt=urn:btih:{HASH}#frag"),
            "magnet:?dn=name".to_string(),
            "magnet:?xt=urn:btmh:1220ff".to_string(),
            format!("magnet:?xt=urn:btih:{HASH}&so=2-1"),
            format!("magnet:?xt=urn:btih:{HASH}&so=1&so=2"),
            format!("magnet:?xt=urn:btih:{HASH}&tr=%ZZ"),
            format!("magnet:?xt=urn:btih:{HASH}&xt=urn:btih:{}", "b".repeat(40)),
        ] {
            assert_eq!(
                magnet::identity_kind(&bad),
                Err(magnet::MagnetError),
                "{bad}"
            );
        }
        assert_eq!(
            magnet::identity_kind(&format!("magnet:?xt=urn:btih:{HASH}&so=1-2,4")),
            Ok(magnet::IdentityKind::V1)
        );
    }

    #[test]
    fn diagnostics_count_utf16_code_units() {
        let result = analyze("https://a/\u{1F600}\u{7}");
        assert_eq!(
            result.diagnostic(),
            Some(SourceDiagnostic {
                reason: SourceReason::ControlCharacter,
                start: 12,
                end: 13,
            })
        );
    }
}
