//! Pure helpers ported 1:1 from Motrix `src/shared/utils/format-bytes.ts`,
//! `src/shared/utils/share-ratio.ts`, `src/shared/lib/path-ext.ts` and
//! `src/shared/lib/http-header-validation.ts`.

pub const UNITS_DECIMAL: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
pub const UNITS_BINARY: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

pub const DEFAULT_BYTE_UNIT_SYSTEM: UnitSystem = UnitSystem::Decimal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitSystem {
    Decimal,
    Binary,
}

impl UnitSystem {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "decimal" => Some(UnitSystem::Decimal),
            "binary" => Some(UnitSystem::Binary),
            _ => None,
        }
    }

    /// `resolveByteUnitSystem` from `byte-unit-system.ts`: `system` follows the
    /// platform, and the platform string is the *client's*, never the server's.
    pub fn resolve(preference: &str, platform: &str) -> Self {
        match preference {
            "decimal" => return UnitSystem::Decimal,
            "binary" => return UnitSystem::Binary,
            _ => {}
        }
        let lower = platform.to_ascii_lowercase();
        if lower.contains("darwin")
            || lower.contains("mac")
            || lower.contains("iphone")
            || lower.contains("ipad")
        {
            UnitSystem::Decimal
        } else if lower.contains("win") || lower.contains("linux") || lower.contains("android") {
            UnitSystem::Binary
        } else {
            UnitSystem::Decimal
        }
    }

    fn units(self) -> [&'static str; 7] {
        match self {
            UnitSystem::Decimal => UNITS_DECIMAL,
            UnitSystem::Binary => UNITS_BINARY,
        }
    }

    fn base(self) -> u128 {
        match self {
            UnitSystem::Decimal => 1000,
            UnitSystem::Binary => 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByteParts {
    pub number: String,
    pub unit: &'static str,
}

impl ByteParts {
    pub fn display(&self) -> String {
        format!("{} {}", self.number, self.unit)
    }
}

/// `toByteCount` accepts a non-negative integer (as u64), a float (floored,
/// non-finite and non-positive become 0) or a decimal string (`^\d+$` only).
pub enum ByteValue<'a> {
    Count(u64),
    Float(f64),
    Text(&'a str),
}

impl From<u64> for ByteValue<'_> {
    fn from(value: u64) -> Self {
        ByteValue::Count(value)
    }
}

impl From<f64> for ByteValue<'_> {
    fn from(value: f64) -> Self {
        ByteValue::Float(value)
    }
}

impl<'a> From<&'a str> for ByteValue<'a> {
    fn from(value: &'a str) -> Self {
        ByteValue::Text(value)
    }
}

fn to_byte_count(value: ByteValue<'_>) -> u128 {
    match value {
        ByteValue::Count(v) => v as u128,
        ByteValue::Float(v) => {
            if !v.is_finite() || v <= 0.0 {
                0
            } else {
                v.floor() as u128
            }
        }
        ByteValue::Text(s) => {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                0
            } else {
                s.parse::<u128>().unwrap_or(0)
            }
        }
    }
}

pub fn format_byte_parts(
    value: ByteValue<'_>,
    unit_system: UnitSystem,
    decimals: u32,
) -> ByteParts {
    let value = to_byte_count(value);
    let units = unit_system.units();
    let base = unit_system.base();
    let mut unit_index = 0usize;
    let mut unit_size: u128 = 1;
    while unit_index < units.len() - 1 && value >= unit_size * base {
        unit_index += 1;
        unit_size *= base;
    }
    if unit_index == 0 {
        return ByteParts {
            number: value.to_string(),
            unit: "B",
        };
    }

    let scale = 10u128.pow(decimals);
    let mut rounded = (value.saturating_mul(scale) + unit_size / 2) / unit_size;
    // Promote after rounding too: never show 1000.00 KB or 1024.00 KiB.
    if rounded >= base * scale && unit_index < units.len() - 1 {
        unit_index += 1;
        unit_size *= base;
        rounded = (value.saturating_mul(scale) + unit_size / 2) / unit_size;
    }
    let number = if decimals == 0 {
        rounded.to_string()
    } else {
        format!(
            "{}.{:0width$}",
            rounded / scale,
            rounded % scale,
            width = decimals as usize
        )
    };
    ByteParts {
        number,
        unit: units[unit_index],
    }
}

pub fn format_bytes(value: ByteValue<'_>, unit_system: UnitSystem, decimals: u32) -> String {
    format_byte_parts(value, unit_system, decimals).display()
}

pub fn format_speed(value: ByteValue<'_>, unit_system: UnitSystem) -> String {
    format!("{}/s", format_byte_parts(value, unit_system, 1).display())
}

/// Static caps drop a trailing `.0`; live speeds keep stable precision.
pub fn format_speed_limit(value: ByteValue<'_>, unit_system: UnitSystem) -> String {
    let parts = format_byte_parts(value, unit_system, 1);
    let number = parts.number.strip_suffix(".0").unwrap_or(&parts.number);
    format!("{number} {}/s", parts.unit)
}

/// `shareRatio` from `share-ratio.ts`, with the JavaScript number semantics:
/// a non-finite operand or a zero total yields 0, negatives clamp at 0.
pub fn share_ratio_number(uploaded_bytes: f64, total_bytes: f64) -> f64 {
    if total_bytes > 0.0 && total_bytes.is_finite() && uploaded_bytes.is_finite() {
        uploaded_bytes.max(0.0) / total_bytes
    } else {
        0.0
    }
}

/// `shareRatio` for the byte counters the task table keeps.
pub fn share_ratio(uploaded_bytes: u64, total_bytes: u64) -> f64 {
    share_ratio_number(uploaded_bytes as f64, total_bytes as f64)
}

/// `extractExtension` from `path-ext.ts`.
pub fn extract_extension(file_path: &str) -> String {
    let dot = file_path.rfind('.').map(|i| i as isize).unwrap_or(-1);
    let slash = file_path
        .rfind('/')
        .map(|i| i as isize)
        .unwrap_or(-1)
        .max(file_path.rfind('\\').map(|i| i as isize).unwrap_or(-1));
    if dot <= slash + 1 {
        return String::new();
    }
    file_path[dot as usize..].to_ascii_lowercase()
}

/// `relativizeTorrentPath` from `path-ext.ts`.
pub fn relativize_torrent_path(absolute_path: &str, anchors: &[Option<&str>]) -> String {
    for anchor in anchors.iter().flatten() {
        if anchor.is_empty() {
            continue;
        }
        let sep = if anchor.contains('\\') { "\\" } else { "/" };
        let prefix = if anchor.ends_with(sep) {
            (*anchor).to_string()
        } else {
            format!("{anchor}{sep}")
        };
        if let Some(rest) = absolute_path.strip_prefix(&prefix) {
            return rest.to_string();
        }
    }
    match absolute_path.rfind(['/', '\\']) {
        Some(index) => absolute_path[index + 1..].to_string(),
        None => absolute_path.to_string(),
    }
}

pub const MAX_HTTP_HEADER_NAME_BYTES: usize = 256;
pub const MAX_HTTP_HEADER_VALUE_BYTES: usize = 16_384;

/// RFC 9110 `token` = 1*tchar.
pub fn is_valid_http_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_HTTP_HEADER_NAME_BYTES
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// Rejects CR/LF/NUL and other C0 controls (tab allowed), DEL, NEL and the
/// Unicode line separators, and anything longer than 16 KiB when UTF-8 encoded.
pub fn is_valid_http_header_value(value: &str) -> bool {
    let forbidden = value.chars().any(|c| {
        let code = c as u32;
        (code <= 0x08)
            || (0x0A..=0x1F).contains(&code)
            || code == 0x7F
            || code == 0x85
            || code == 0x2028
            || code == 0x2029
    });
    if forbidden {
        return false;
    }
    value.len() <= MAX_HTTP_HEADER_VALUE_BYTES
}

/// `assertValidHttpHeaderLine` from `http-header-validation.ts`.
pub fn validate_http_header_line(line: &str) -> Result<(), String> {
    let separator = line
        .find(':')
        .ok_or_else(|| "Invalid HTTP header line".to_string())?;
    if separator == 0 {
        return Err("Invalid HTTP header line".into());
    }
    let name = &line[..separator];
    let raw_value = &line[separator + 1..];
    let value = raw_value.strip_prefix(' ').unwrap_or(raw_value);
    if !is_valid_http_header_name(name) {
        return Err(format!("Invalid HTTP header name: {name}"));
    }
    if !is_valid_http_header_value(value) {
        return Err(format!("Invalid HTTP header value for {name}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_parts_match_motrix() {
        assert_eq!(
            format_byte_parts(0u64.into(), UnitSystem::Decimal, 2).display(),
            "0 B"
        );
        assert_eq!(
            format_byte_parts(999u64.into(), UnitSystem::Decimal, 2).display(),
            "999 B"
        );
        assert_eq!(
            format_byte_parts(1000u64.into(), UnitSystem::Decimal, 2).display(),
            "1.00 KB"
        );
        assert_eq!(
            format_byte_parts(1024u64.into(), UnitSystem::Binary, 2).display(),
            "1.00 KiB"
        );
        assert_eq!(
            format_byte_parts(1023u64.into(), UnitSystem::Binary, 0).display(),
            "1023 B"
        );
        // 999_999 rounds up and promotes instead of printing 1000.00 KB
        assert_eq!(
            format_byte_parts(999_999u64.into(), UnitSystem::Decimal, 2).display(),
            "1.00 MB"
        );
        assert_eq!(
            format_byte_parts((-5.0f64).into(), UnitSystem::Decimal, 2).display(),
            "0 B"
        );
        assert_eq!(
            format_byte_parts("12345".into(), UnitSystem::Decimal, 2).display(),
            "12.35 KB"
        );
        assert_eq!(
            format_byte_parts("12x".into(), UnitSystem::Decimal, 2).display(),
            "0 B"
        );
        assert_eq!(
            format_byte_parts(1_099_511_627_776u64.into(), UnitSystem::Binary, 2).display(),
            "1.00 TiB"
        );
    }

    #[test]
    fn speed_limit_drops_trailing_zero() {
        assert_eq!(
            format_speed_limit(0u64.into(), UnitSystem::Decimal),
            "0 B/s"
        );
        assert_eq!(
            format_speed_limit(1_000_000u64.into(), UnitSystem::Decimal),
            "1 MB/s"
        );
        assert_eq!(
            format_speed_limit(1_234_567u64.into(), UnitSystem::Decimal),
            "1.2 MB/s"
        );
    }

    #[test]
    fn unit_system_resolution_follows_platform() {
        assert_eq!(
            UnitSystem::resolve("system", "MacIntel"),
            UnitSystem::Decimal
        );
        assert_eq!(UnitSystem::resolve("system", "Win32"), UnitSystem::Binary);
        assert_eq!(
            UnitSystem::resolve("system", "Linux x86_64"),
            UnitSystem::Binary
        );
        assert_eq!(UnitSystem::resolve("decimal", "Win32"), UnitSystem::Decimal);
        assert_eq!(
            UnitSystem::resolve("system", "FreeBSD"),
            UnitSystem::Decimal
        );
    }

    #[test]
    fn extension_and_relativize() {
        assert_eq!(extract_extension("/a/b/File.TAR.GZ"), ".gz");
        assert_eq!(extract_extension("/a/b/.hidden"), "");
        assert_eq!(extract_extension("C:\\dir\\x.MP4"), ".mp4");
        assert_eq!(
            relativize_torrent_path("/dl/movie/a.mkv", &[Some("/dl")]),
            "movie/a.mkv"
        );
        assert_eq!(
            relativize_torrent_path("/other/a.mkv", &[Some("/dl")]),
            "a.mkv"
        );
        assert_eq!(relativize_torrent_path("a.mkv", &[None]), "a.mkv");
    }

    #[test]
    fn header_validation() {
        assert!(is_valid_http_header_name("User-Agent"));
        assert!(!is_valid_http_header_name("Bad Header"));
        assert!(!is_valid_http_header_name(""));
        assert!(is_valid_http_header_value("Mozilla/5.0 (X11; Linux)"));
        assert!(!is_valid_http_header_value("a\r\nInjected: 1"));
        assert!(!is_valid_http_header_value("nul\0"));
        assert!(is_valid_http_header_value("tab\tok"));
        assert!(validate_http_header_line("Accept: */*").is_ok());
        assert!(validate_http_header_line("Accept : */*").is_err());
        assert!(validate_http_header_line(": nothing").is_err());
        assert!(validate_http_header_line("X: \r\nY: z").is_err());
    }

    #[test]
    fn ratio() {
        assert_eq!(share_ratio(0, 0), 0.0);
        assert_eq!(share_ratio(50, 100), 0.5);
    }
}
