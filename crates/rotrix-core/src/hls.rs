//! Port of Motrix's HLS manifest reader (`src/core/media/hls-parser.ts`).

use crate::media_plan::{
    resolve_uri, seq_number_iv, ByteRange, Container, InitSegment, KeyMethod, KeyRef,
    MediaErrorCode, MediaParseError, MediaPart, SegmentPlan,
};
use std::collections::BTreeMap;

const TAG_MEDIA: &str = "#EXT-X-MEDIA:";
const TAG_STREAM_INF: &str = "#EXT-X-STREAM-INF:";
const TAG_KEY: &str = "#EXT-X-KEY:";
const TAG_MAP: &str = "#EXT-X-MAP:";
const TAG_BYTERANGE: &str = "#EXT-X-BYTERANGE:";
const TAG_INF: &str = "#EXTINF:";
const TAG_ENDLIST: &str = "#EXT-X-ENDLIST";
const TAG_PLAYLIST_TYPE: &str = "#EXT-X-PLAYLIST-TYPE:";
const TAG_MEDIA_SEQUENCE: &str = "#EXT-X-MEDIA-SEQUENCE:";

/// Extract a quoted or unquoted attribute by name from an attribute list.
fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let offset = lower.find(&needle)?;
    let start = offset + needle.len();
    if attrs[start..].starts_with('"') {
        let value = &attrs[start + 1..];
        let end = value.find('"').unwrap_or(value.len());
        return Some(value[..end].to_string());
    }
    let value = &attrs[start..];
    let end = value.find(',').unwrap_or(value.len());
    Some(value[..end].trim().to_string())
}

/// `BYTERANGE="length[@offset]"`.
fn parse_byte_range_attr(value: &str) -> (f64, Option<f64>) {
    let mut parts = value.split('@');
    let length = js_number(parts.next().unwrap_or_default());
    let offset = parts.next().map(js_number);
    (length, offset)
}

fn js_number(text: &str) -> f64 {
    text.trim().parse::<f64>().unwrap_or(f64::NAN)
}

/// Hex IV, with an optional `0x` prefix, left-padded to 16 bytes.
fn parse_iv_hex(hex: &str) -> Vec<u8> {
    let stripped = hex
        .strip_prefix("0x")
        .or_else(|| hex.strip_prefix("0X"))
        .unwrap_or(hex);
    let clean = format!("{stripped:0>32}");
    (0..16)
        .map(|index| {
            u8::from_str_radix(&clean[index * 2..index * 2 + 2], 16).unwrap_or_else(|_| {
                let digits: String = clean[index * 2..index * 2 + 2]
                    .chars()
                    .map(|ch| if ch.is_ascii_hexdigit() { ch } else { '0' })
                    .collect();
                u8::from_str_radix(&digits, 16).unwrap_or(0)
            })
        })
        .collect()
}

/// Parse a master playlist: highest `BANDWIDTH` variant, plus the matching
/// `EXT-X-MEDIA` audio rendition when the variant names an `AUDIO` group.
pub fn parse_hls_master(
    text: &str,
    url: &str,
) -> Result<(String, Option<String>), MediaParseError> {
    let lines = split_lines(text);
    let to_error = |error: String| MediaParseError::new(MediaErrorCode::UnsupportedMaster, error);
    let mut renditions: BTreeMap<String, String> = BTreeMap::new();
    for line in &lines {
        if !line.starts_with(TAG_MEDIA) {
            continue;
        }
        let attrs = &line[TAG_MEDIA.len()..];
        if attr(attrs, "TYPE").as_deref() != Some("AUDIO") {
            continue;
        }
        if let (Some(group), Some(uri)) = (attr(attrs, "GROUP-ID"), attr(attrs, "URI")) {
            let resolved = resolve_uri(url, &uri).map_err(|failure| {
                to_error(format!(
                    "audio rendition {uri}: {}",
                    failure.diagnostic.reason.as_str()
                ))
            })?;
            renditions.insert(group, resolved);
        }
    }
    let mut variants: Vec<(String, f64, Option<String>)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with(TAG_STREAM_INF) {
            continue;
        }
        let attrs = &line[TAG_STREAM_INF.len()..];
        let bandwidth = attr(attrs, "BANDWIDTH")
            .map(|value| js_number(&value))
            .unwrap_or(0.0);
        let audio_group = attr(attrs, "AUDIO");
        let uri_line = lines.get(index + 1).map(|line| line.trim()).unwrap_or("");
        if !uri_line.is_empty() && !uri_line.starts_with('#') {
            let resolved = resolve_uri(url, uri_line).map_err(|failure| {
                to_error(format!(
                    "variant {uri_line}: {}",
                    failure.diagnostic.reason.as_str()
                ))
            })?;
            variants.push((resolved, bandwidth, audio_group));
        }
    }
    if variants.is_empty() {
        return Err(to_error("master playlist has no variants".to_string()));
    }
    let mut best = &variants[0];
    for variant in &variants[1..] {
        if variant.1 > best.1 {
            best = variant;
        }
    }
    let audio = best
        .2
        .as_ref()
        .and_then(|group| renditions.get(group).cloned());
    Ok((best.0.clone(), audio))
}

fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// A key as written, before the per-segment IV is chosen.
struct ActiveKey {
    uri: String,
    explicit_iv: Option<Vec<u8>>,
}

impl ActiveKey {
    /// Explicit IV wins; otherwise the media sequence number is the IV.
    fn for_seq(&self, seq: u64) -> KeyRef {
        KeyRef {
            method: KeyMethod::Aes128,
            uri: self.uri.clone(),
            iv: self
                .explicit_iv
                .clone()
                .unwrap_or_else(|| seq_number_iv(seq).to_vec()),
        }
    }
}

/// Parse a media playlist into a segment plan.
pub fn parse_hls_media(text: &str, url: &str) -> Result<SegmentPlan, MediaParseError> {
    let lines = split_lines(text);
    let has_endlist = lines.iter().any(|line| line.starts_with(TAG_ENDLIST));
    let playlist_type = lines
        .iter()
        .find(|line| line.starts_with(TAG_PLAYLIST_TYPE))
        .map(|line| line[TAG_PLAYLIST_TYPE.len()..].trim().to_ascii_uppercase());
    let is_vod = playlist_type.as_deref() == Some("VOD");
    if !has_endlist && !is_vod {
        return Err(MediaParseError::new(
            MediaErrorCode::UnsupportedLive,
            "live HLS is not supported",
        ));
    }
    let seq_start = lines
        .iter()
        .find(|line| line.starts_with(TAG_MEDIA_SEQUENCE))
        .map(|line| js_number(line[TAG_MEDIA_SEQUENCE.len()..].trim()))
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    let mut seq = seq_start as u64;
    let mut active_key: Option<ActiveKey> = None;
    let mut active_init: Option<InitSegment> = None;
    let mut running_offset: BTreeMap<String, u64> = BTreeMap::new();
    let mut pending_range: Option<(f64, Option<f64>)> = None;
    let mut segments: Vec<MediaPart> = Vec::new();
    let mut index = 0usize;
    let mut position = 0usize;
    while position < lines.len() {
        let line = lines[position];
        position += 1;
        if let Some(attrs) = line.strip_prefix(TAG_KEY) {
            match attr(attrs, "METHOD").as_deref() {
                Some("NONE") => active_key = None,
                Some("AES-128") => {
                    let Some(key_uri) = attr(attrs, "URI") else {
                        return Err(MediaParseError::new(
                            MediaErrorCode::UnsupportedEncryption,
                            "AES-128 key missing URI",
                        ));
                    };
                    let resolved = resolve_uri(url, &key_uri).map_err(|failure| {
                        MediaParseError::new(
                            MediaErrorCode::UnsupportedEncryption,
                            format!("key {key_uri}: {}", failure.diagnostic.reason.as_str()),
                        )
                    })?;
                    active_key = Some(ActiveKey {
                        uri: resolved,
                        explicit_iv: attr(attrs, "IV").as_deref().map(parse_iv_hex),
                    });
                }
                other => {
                    return Err(MediaParseError::new(
                        MediaErrorCode::UnsupportedEncryption,
                        format!("unsupported HLS encryption method: {}", other.unwrap_or("")),
                    ));
                }
            }
            continue;
        }
        if let Some(attrs) = line.strip_prefix(TAG_MAP) {
            let Some(map_uri) = attr(attrs, "URI") else {
                continue;
            };
            let resolved = resolve_uri(url, &map_uri).map_err(|failure| {
                MediaParseError::new(
                    MediaErrorCode::SourceInvalid,
                    format!("init {map_uri}: {}", failure.diagnostic.reason.as_str()),
                )
            })?;
            let byte_range = attr(attrs, "BYTERANGE").map(|value| {
                let (length, offset) = parse_byte_range_attr(&value);
                let offset = offset
                    .map(|offset| offset as u64)
                    .unwrap_or_else(|| running_offset.get(&resolved).copied().unwrap_or(0));
                running_offset.insert(resolved.clone(), offset + length as u64);
                ByteRange {
                    offset,
                    length: length as u64,
                }
            });
            active_init = Some(InitSegment {
                url: resolved,
                byte_range,
                key: active_key.as_ref().map(|key| key.for_seq(seq)),
            });
            continue;
        }
        if let Some(value) = line.strip_prefix(TAG_BYTERANGE) {
            pending_range = Some(parse_byte_range_attr(value.trim()));
            continue;
        }
        if line.starts_with(TAG_INF) {
            let mut uri_line = "";
            let mut inline_range: Option<(f64, Option<f64>)> = None;
            let mut cursor = position;
            while cursor < lines.len() {
                let next = lines[cursor];
                if next.trim().is_empty() {
                    cursor += 1;
                    continue;
                }
                if let Some(value) = next.strip_prefix(TAG_BYTERANGE) {
                    inline_range = Some(parse_byte_range_attr(value.trim()));
                    cursor += 1;
                    continue;
                }
                if !next.starts_with('#') {
                    uri_line = next.trim();
                    position = cursor + 1;
                }
                break;
            }
            if uri_line.is_empty() {
                continue;
            }
            let resolved = resolve_uri(url, uri_line).map_err(|failure| {
                MediaParseError::new(
                    MediaErrorCode::SourceInvalid,
                    format!("segment {uri_line}: {}", failure.diagnostic.reason.as_str()),
                )
            })?;
            let raw_range = inline_range.or(pending_range.take());
            let byte_range = raw_range.map(|(length, offset)| {
                let offset = offset
                    .map(|offset| offset as u64)
                    .unwrap_or_else(|| running_offset.get(&resolved).copied().unwrap_or(0));
                running_offset.insert(resolved.clone(), offset + length as u64);
                ByteRange {
                    offset,
                    length: length as u64,
                }
            });
            segments.push(MediaPart {
                url: resolved,
                index,
                byte_range,
                key: active_key.as_ref().map(|key| key.for_seq(seq)),
            });
            index += 1;
            seq += 1;
        }
    }
    let container = if active_init.is_some() {
        Container::Fmp4
    } else {
        Container::Mpegts
    };
    Ok(SegmentPlan {
        container,
        stream_bytes: None,
        connections: None,
        init: active_init,
        segments,
        is_complete: has_endlist || is_vod,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_MASTER: &str = "https://h.example/master.m3u8";
    const BASE_MEDIA: &str = "https://h.example/hi/index.m3u8";

    const MASTER_NO_AUDIO: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2400000,RESOLUTION=1280x720\nhi/index.m3u8\n";
    const MASTER_WITH_AUDIO: &str = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",LANGUAGE=\"en\",NAME=\"English\",DEFAULT=YES,URI=\"audio/en.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO=\"aac\"\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2400000,AUDIO=\"aac\"\nhi/index.m3u8\n";
    const MEDIA_VOD_TS: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:10\n#EXTINF:9.009,\nseg10.ts\n#EXTINF:9.009,\nseg11.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_VOD_FMP4: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6.0,\nseg0.m4s\n#EXTINF:6.0,\nseg1.m4s\n#EXT-X-ENDLIST\n";
    const MEDIA_AES_EXPLICIT: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:5\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://keys.example/key.bin\",IV=0x000102030405060708090a0b0c0d0e0f\n#EXTINF:6.0,\nseg0.ts\n#EXTINF:6.0,\nseg1.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_AES_SEQ: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:3\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:6.0,\nseg3.ts\n#EXTINF:6.0,\nseg4.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_KEY_THEN_NONE: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x00000000000000000000000000000001\n#EXTINF:6.0,\nenc0.ts\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:6.0,\nplain1.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_SAMPLE_AES: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"key.bin\",IV=0x00000000000000000000000000000000\n#EXTINF:6.0,\nseg0.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_LIVE: &str = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:6.0,\nseg0.ts\n";
    const MEDIA_BYTERANGE: &str = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-BYTERANGE:1000@0\n#EXTINF:6.0,\nfile.ts\n#EXT-X-BYTERANGE:500\n#EXTINF:6.0,\nfile.ts\n#EXT-X-BYTERANGE:300\n#EXTINF:6.0,\nfile.ts\n#EXT-X-ENDLIST\n";
    const MEDIA_VOD_TYPE_NO_ENDLIST: &str =
        "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:6.0,\nseg0.ts\n";

    #[test]
    fn master_picks_the_highest_bandwidth_variant() {
        let (variant, audio) = parse_hls_master(MASTER_NO_AUDIO, BASE_MASTER).unwrap();
        assert_eq!(variant, "https://h.example/hi/index.m3u8");
        assert_eq!(audio, None);
    }

    #[test]
    fn master_resolves_the_audio_rendition() {
        let (variant, audio) = parse_hls_master(MASTER_WITH_AUDIO, BASE_MASTER).unwrap();
        assert_eq!(variant, "https://h.example/hi/index.m3u8");
        assert_eq!(audio.as_deref(), Some("https://h.example/audio/en.m3u8"));
    }

    #[test]
    fn master_resolves_against_its_own_directory() {
        let (variant, _) =
            parse_hls_master(MASTER_NO_AUDIO, "https://cdn.example/streams/master.m3u8").unwrap();
        assert_eq!(variant, "https://cdn.example/streams/hi/index.m3u8");
    }

    #[test]
    fn master_without_variants_is_unsupported() {
        let error = parse_hls_master("#EXTM3U\n", BASE_MASTER).unwrap_err();
        assert_eq!(error.code, MediaErrorCode::UnsupportedMaster);
    }

    #[test]
    fn vod_playlist_produces_ordered_ts_segments() {
        let plan = parse_hls_media(MEDIA_VOD_TS, BASE_MEDIA).unwrap();
        assert!(plan.is_complete);
        assert_eq!(plan.container, Container::Mpegts);
        assert_eq!(plan.segments.len(), 2);
        assert_eq!(plan.segments[0].url, "https://h.example/hi/seg10.ts");
        assert_eq!(plan.segments[1].url, "https://h.example/hi/seg11.ts");
        assert_eq!(plan.segments[1].index, 1);
        assert!(plan.init.is_none());
        assert!(plan.segments[0].key.is_none());
    }

    #[test]
    fn ext_x_map_makes_it_fmp4_with_an_init_segment() {
        let plan = parse_hls_media(MEDIA_VOD_FMP4, BASE_MEDIA).unwrap();
        assert_eq!(plan.container, Container::Fmp4);
        assert_eq!(
            plan.init.as_ref().map(|init| init.url.as_str()),
            Some("https://h.example/hi/init.mp4")
        );
        assert_eq!(plan.segments[0].url, "https://h.example/hi/seg0.m4s");
    }

    #[test]
    fn explicit_iv_is_decoded_and_reused() {
        let plan = parse_hls_media(MEDIA_AES_EXPLICIT, BASE_MEDIA).unwrap();
        let key = plan.segments[0].key.as_ref().unwrap();
        assert_eq!(key.uri, "https://keys.example/key.bin");
        assert_eq!(key.iv, (0u8..16).collect::<Vec<u8>>());
        assert_eq!(plan.segments[0].key, plan.segments[1].key);
    }

    #[test]
    fn missing_iv_uses_the_media_sequence_number() {
        let plan = parse_hls_media(MEDIA_AES_SEQ, BASE_MEDIA).unwrap();
        assert_eq!(
            plan.segments[0].key.as_ref().unwrap().iv,
            seq_number_iv(3).to_vec()
        );
        assert_eq!(
            plan.segments[1].key.as_ref().unwrap().iv,
            seq_number_iv(4).to_vec()
        );
    }

    #[test]
    fn method_none_clears_the_key() {
        let plan = parse_hls_media(MEDIA_KEY_THEN_NONE, BASE_MEDIA).unwrap();
        assert!(plan.segments[0].key.is_some());
        assert!(plan.segments[1].key.is_none());
    }

    #[test]
    fn other_encryption_methods_are_refused() {
        let error = parse_hls_media(MEDIA_SAMPLE_AES, BASE_MEDIA).unwrap_err();
        assert_eq!(error.code, MediaErrorCode::UnsupportedEncryption);
    }

    #[test]
    fn live_playlists_are_refused() {
        let error = parse_hls_media(MEDIA_LIVE, BASE_MEDIA).unwrap_err();
        assert_eq!(error.code, MediaErrorCode::UnsupportedLive);
    }

    #[test]
    fn byte_ranges_accumulate_per_resource() {
        let plan = parse_hls_media(MEDIA_BYTERANGE, BASE_MEDIA).unwrap();
        let ranges: Vec<_> = plan
            .segments
            .iter()
            .map(|segment| segment.byte_range.unwrap())
            .collect();
        assert_eq!(
            ranges,
            vec![
                ByteRange {
                    offset: 0,
                    length: 1000
                },
                ByteRange {
                    offset: 1000,
                    length: 500
                },
                ByteRange {
                    offset: 1500,
                    length: 300
                },
            ]
        );
    }

    #[test]
    fn vod_type_alone_marks_the_plan_complete() {
        let plan = parse_hls_media(MEDIA_VOD_TYPE_NO_ENDLIST, BASE_MEDIA).unwrap();
        assert!(plan.is_complete);
        assert_eq!(plan.segments.len(), 1);
    }
}
