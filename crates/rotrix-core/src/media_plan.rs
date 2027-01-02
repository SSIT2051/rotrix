//! Port of Motrix's segment plan (`src/core/media/segment-plan.ts`): the shape
//! every manifest parser produces, plus the URI resolver the parsers share.

use crate::download_source::{admit_http_source, SourceFailure};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    Mpegts,
    Fmp4,
    Single,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ByteRange {
    pub offset: u64,
    pub length: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyRef {
    pub method: KeyMethod,
    pub uri: String,
    pub iv: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum KeyMethod {
    #[serde(rename = "AES-128")]
    Aes128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitSegment {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_range: Option<ByteRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaPart {
    pub url: String,
    pub index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_range: Option<ByteRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentPlan {
    pub container: Container,
    /// Size hint for split selection only; never used to validate bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_bytes: Option<u64>,
    /// Explicit task override for a standalone stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connections: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub init: Option<InitSegment>,
    pub segments: Vec<MediaPart>,
    #[serde(rename = "isComplete")]
    pub is_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum MediaErrorCode {
    #[serde(rename = "unsupported-live")]
    UnsupportedLive,
    #[serde(rename = "unsupported-master")]
    UnsupportedMaster,
    #[serde(rename = "unsupported-encryption")]
    UnsupportedEncryption,
    /// A segment or key URI the admission layer refuses: Motrix propagates its
    /// `DownloadSourceError` through the parser, so the code is the task-level
    /// one rather than a manifest error.
    #[serde(rename = "TASK_SOURCE_INVALID")]
    SourceInvalid,
}

impl MediaErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedLive => "unsupported-live",
            Self::UnsupportedMaster => "unsupported-master",
            Self::UnsupportedEncryption => "unsupported-encryption",
            Self::SourceInvalid => "TASK_SOURCE_INVALID",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaParseError {
    pub code: MediaErrorCode,
    pub message: String,
}

impl MediaParseError {
    pub fn new(code: MediaErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for MediaParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for MediaParseError {}

/// Big-endian sequence number in the low 8 bytes, all zero above.
pub fn seq_number_iv(seq: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..].copy_from_slice(&seq.to_be_bytes());
    iv
}

/// `new URL(ref, base)` after both sides pass admission.
pub fn resolve_uri(base: &str, reference: &str) -> Result<String, SourceFailure> {
    let base = admit_http_source(base, "resolution")?;
    if is_absolute(reference) {
        return admit_http_source(reference, "resolution");
    }
    // Validate the reference before a WHATWG parse can quietly drop characters.
    let suffix_at = reference
        .char_indices()
        .find(|(_, ch)| *ch == '?' || *ch == '#')
        .map(|(index, _)| index)
        .unwrap_or(reference.len());
    let reference_path = &reference[..suffix_at];
    let suffix = &reference[suffix_at..];
    // Literal dot segments only mean something with a known base; anything the
    // parser would still rewrite fails admission.
    let checked_path = reference_path
        .split('/')
        .map(|part| {
            if part == "." || part == ".." {
                "segment"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    let probe = if reference.starts_with("//") {
        format!("https:{checked_path}{suffix}")
    } else {
        format!(
            "https://reference.invalid/{}{suffix}",
            checked_path.trim_start_matches('/')
        )
    };
    admit_http_source(&probe, "resolution")?;
    let joined = url::Url::parse(&base)
        .and_then(|parsed| parsed.join(reference))
        .map_err(|_| SourceFailure {
            stage: "resolution".into(),
            index: 0,
            diagnostic: crate::download_source::SourceDiagnostic {
                reason: crate::download_source::SourceReason::UnsupportedInput,
                start: 0,
                end: 0,
            },
        })?;
    admit_http_source(joined.as_str(), "resolution")
}

fn is_absolute(reference: &str) -> bool {
    let mut chars = reference.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for ch in chars {
        if ch == ':' {
            return true;
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_number_iv_is_big_endian_in_the_low_bytes() {
        assert_eq!(seq_number_iv(0), [0u8; 16]);
        assert_eq!(seq_number_iv(1)[15], 1);
        assert_eq!(seq_number_iv(0x0102)[14..], [1, 2]);
        assert_eq!(
            seq_number_iv(u64::MAX),
            [0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255]
        );
    }

    #[test]
    fn relative_references_resolve_against_the_playlist() {
        assert_eq!(
            resolve_uri("https://h.example/hi/index.m3u8", "seg10.ts").unwrap(),
            "https://h.example/hi/seg10.ts"
        );
        assert_eq!(
            resolve_uri("https://h.example/hi/index.m3u8", "/abs/x.ts").unwrap(),
            "https://h.example/abs/x.ts"
        );
        assert_eq!(
            resolve_uri("https://h.example/hi/index.m3u8", "//cdn.example/x.ts").unwrap(),
            "https://cdn.example/x.ts"
        );
        assert_eq!(
            resolve_uri(
                "https://h.example/hi/index.m3u8",
                "HTTPS://other.example/x.ts"
            )
            .unwrap(),
            "https://other.example/x.ts"
        );
        assert_eq!(
            resolve_uri("https://h.example/hi/index.m3u8", "q?a=1").unwrap(),
            "https://h.example/hi/q?a=1"
        );
    }

    #[test]
    fn literal_dot_segments_still_resolve() {
        assert_eq!(
            resolve_uri("https://h.example/hi/index.m3u8", "../lo/seg.ts").unwrap(),
            "https://h.example/lo/seg.ts"
        );
    }

    #[test]
    fn unescaped_references_are_refused() {
        assert!(resolve_uri("https://h.example/i.m3u8", "seg one.ts").is_err());
        assert!(resolve_uri("https://h.example/i.m3u8", "seg%ZZ.ts").is_err());
    }
}
