//! Port of Motrix's DASH manifest reader (`src/core/media/dash-parser.ts`).
//!
//! Motrix reads the MPD with a handful of anchored regular expressions rather
//! than a DOM, so the port does the same: the goal is identical output for the
//! same bytes, including which representations win and how templates expand.

use crate::media_plan::{
    resolve_uri, ByteRange, Container, InitSegment, MediaErrorCode, MediaParseError, MediaPart,
    SegmentPlan,
};
use regex::Regex;
use std::sync::OnceLock;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

fn attr_val(tag: &str, name: &str) -> Option<String> {
    let pattern = format!(r#"(?i)\b{}\s*=\s*"([^"]*)""#, regex::escape(name));
    re(&pattern)
        .captures(tag)
        .and_then(|captures| captures.get(1).map(|found| found.as_str().to_string()))
}

/// `Number(text)` for the attribute values these manifests use.
fn js_number(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn number_attr(tag: &str, name: &str, fallback: f64) -> f64 {
    attr_val(tag, name)
        .map(|value| js_number(&value))
        .unwrap_or(fallback)
}

fn is_media_type(attrs: &str, wanted: &str) -> bool {
    for name in ["contentType", "mimeType"] {
        if let Some(value) = attr_val(attrs, name) {
            return value.to_ascii_lowercase().starts_with(wanted);
        }
    }
    false
}

fn level_base_url(body: &str, parent: &str) -> Result<String, MediaParseError> {
    static BASE: OnceLock<Regex> = OnceLock::new();
    let pattern = BASE.get_or_init(|| re(r"(?is)<BaseURL[^>]*>([^<]*)</BaseURL>"));
    let Some(captures) = pattern.captures(body) else {
        return Ok(parent.to_string());
    };
    let href = captures
        .get(1)
        .map(|found| found.as_str().trim())
        .unwrap_or("");
    if href.is_empty() {
        return Ok(parent.to_string());
    }
    resolve_uri(parent, href).map_err(|failure| {
        MediaParseError::new(
            MediaErrorCode::SourceInvalid,
            format!("BaseURL {href}: {}", failure.diagnostic.reason.as_str()),
        )
    })
}

struct AdaptationSet {
    attrs: String,
    body: String,
}

struct Representation {
    id: String,
    bandwidth: f64,
    attrs: String,
    body: String,
}

pub struct DashPlans {
    pub video: SegmentPlan,
    pub audio: Option<SegmentPlan>,
}

pub fn parse_dash(xml: &str, mpd_url: &str) -> Result<DashPlans, MediaParseError> {
    static DYNAMIC: OnceLock<Regex> = OnceLock::new();
    static PROTECTION: OnceLock<Regex> = OnceLock::new();
    if DYNAMIC
        .get_or_init(|| re(r#"(?i)<MPD\b[^>]*\btype\s*=\s*"dynamic""#))
        .is_match(xml)
    {
        return Err(MediaParseError::new(
            MediaErrorCode::UnsupportedLive,
            "dynamic (live) MPD",
        ));
    }
    if PROTECTION
        .get_or_init(|| re(r"(?i)<ContentProtection\b"))
        .is_match(xml)
    {
        return Err(MediaParseError::new(
            MediaErrorCode::UnsupportedEncryption,
            "DRM-protected MPD",
        ));
    }
    static MPD_BODY: OnceLock<Regex> = OnceLock::new();
    let mpd_body = MPD_BODY
        .get_or_init(|| re(r"(?is)<MPD\b[^>]*>([\s\S]*?)</MPD>"))
        .captures(xml)
        .and_then(|captures| captures.get(1).map(|found| found.as_str().to_string()))
        .unwrap_or_default();
    let mpd_base = level_base_url(&mpd_body, mpd_url)?;

    static PERIOD: OnceLock<Regex> = OnceLock::new();
    let period = PERIOD.get_or_init(|| re(r"(?is)<Period\b([^>]*)>([\s\S]*?)</Period>"));
    let (period_attrs, period_body) = match period.captures(xml) {
        Some(captures) => (
            captures
                .get(1)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default(),
            captures
                .get(2)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default(),
        ),
        None => (String::new(), xml.to_string()),
    };

    static MPD_TAG: OnceLock<Regex> = OnceLock::new();
    let mpd_tag = MPD_TAG
        .get_or_init(|| re(r"(?is)<MPD\b[^>]*>"))
        .find(xml)
        .map(|found| found.as_str().to_string())
        .unwrap_or_default();
    let mpd_duration = parse_duration(&attr_val(&mpd_tag, "mediaPresentationDuration"));
    let period_duration = parse_duration(&attr_val(&period_attrs, "duration")).or(mpd_duration);

    let period_base = level_base_url(&period_body, &mpd_base)?;
    let sets = extract_adaptation_sets(&period_body);
    let video_sets: Vec<&AdaptationSet> = sets
        .iter()
        .filter(|set| is_media_type(&set.attrs, "video"))
        .collect();
    let audio_sets: Vec<&AdaptationSet> = sets
        .iter()
        .filter(|set| is_media_type(&set.attrs, "audio"))
        .collect();
    if video_sets.is_empty() {
        return Err(MediaParseError::new(
            MediaErrorCode::UnsupportedMaster,
            "no video representation",
        ));
    }
    let video =
        pick_best_plan(&video_sets, &period_base, period_duration, mpd_url)?.ok_or_else(|| {
            MediaParseError::new(MediaErrorCode::UnsupportedMaster, "no video representation")
        })?;
    let audio = if audio_sets.is_empty() {
        None
    } else {
        pick_best_plan(&audio_sets, &period_base, period_duration, mpd_url)?
    };
    Ok(DashPlans { video, audio })
}

fn parse_duration(iso: &Option<String>) -> Option<f64> {
    static DURATION: OnceLock<Regex> = OnceLock::new();
    let iso = iso.as_deref()?;
    let pattern = DURATION.get_or_init(|| {
        re(r"(?i)P(?:(\d+)Y)?(?:(\d+)M)?(?:(\d+)D)?T(?:(\d+)H)?(?:(\d+)M)?(?:([\d.]+)S)?")
    });
    let captures = pattern.captures(iso)?;
    let part = |index: usize| -> f64 {
        captures
            .get(index)
            .map(|found| js_number(found.as_str()))
            .unwrap_or(0.0)
    };
    Some(
        part(1) * 31_536_000.0
            + part(2) * 2_592_000.0
            + part(3) * 86_400.0
            + part(4) * 3_600.0
            + part(5) * 60.0
            + part(6),
    )
}

fn extract_adaptation_sets(period_body: &str) -> Vec<AdaptationSet> {
    static SET: OnceLock<Regex> = OnceLock::new();
    let pattern =
        SET.get_or_init(|| re(r"(?is)<AdaptationSet\b([^>]*)>([\s\S]*?)</AdaptationSet>"));
    pattern
        .captures_iter(period_body)
        .map(|captures| AdaptationSet {
            attrs: captures
                .get(1)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default(),
            body: captures
                .get(2)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default(),
        })
        .collect()
}

fn extract_representations(adaptation_body: &str) -> Vec<Representation> {
    static PAIRED: OnceLock<Regex> = OnceLock::new();
    static SELF_CLOSING: OnceLock<Regex> = OnceLock::new();
    let paired =
        PAIRED.get_or_init(|| re(r"(?is)<Representation\b([^>]*?)>([\s\S]*?)</Representation>"));
    let self_closing = SELF_CLOSING.get_or_init(|| re(r"(?is)<Representation\b([^>]*?)/>"));
    let mut out: Vec<Representation> = paired
        .captures_iter(adaptation_body)
        .map(|captures| {
            let attrs = captures
                .get(1)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default();
            let body = captures
                .get(2)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default();
            Representation {
                id: attr_val(&attrs, "id").unwrap_or_default(),
                bandwidth: number_attr(&attrs, "bandwidth", 0.0),
                attrs,
                body,
            }
        })
        .collect();
    out.extend(self_closing.captures_iter(adaptation_body).map(|captures| {
        let attrs = captures
            .get(1)
            .map(|found| found.as_str().to_string())
            .unwrap_or_default();
        Representation {
            id: attr_val(&attrs, "id").unwrap_or_default(),
            bandwidth: number_attr(&attrs, "bandwidth", 0.0),
            attrs,
            body: String::new(),
        }
    }));
    out
}

fn fill_uri_template(template: &str, id: &str, number: f64, bandwidth: f64, time: f64) -> String {
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    let pattern = TOKEN.get_or_init(|| {
        re(r"\$(RepresentationID|Number|Bandwidth|Time|SubNumber)?(?:%0(\d+)([diouxX]))?\$")
    });
    pattern
        .replace_all(template, |captures: &regex::Captures| {
            let token = captures.get(1).map(|found| found.as_str());
            let width = captures.get(2).map(|found| found.as_str());
            let Some(token) = token else {
                return "$".to_string();
            };
            if token == "RepresentationID" {
                return id.to_string();
            }
            let value = match token {
                "Bandwidth" => bandwidth,
                "Time" => time,
                _ => number,
            };
            let rendered = if value.fract() == 0.0 && value.is_finite() {
                format!("{}", value as i64)
            } else {
                format!("{value}")
            };
            match width {
                Some(width) => {
                    let width: usize = width.parse().unwrap_or(0);
                    format!("{rendered:0>width$}")
                }
                None => rendered,
            }
        })
        .into_owned()
}

fn parse_range(range: &str) -> ByteRange {
    let mut parts = range.split('-');
    let start = js_number(parts.next().unwrap_or_default());
    let end = js_number(parts.next().unwrap_or_default());
    ByteRange {
        offset: start.max(0.0) as u64,
        length: (end - start + 1.0).max(0.0) as u64,
    }
}

struct TemplateAttrs {
    timescale: f64,
    start_number: f64,
    duration: Option<f64>,
    initialization: Option<String>,
    media: String,
}

fn parse_template_attrs(tag: &str) -> TemplateAttrs {
    TemplateAttrs {
        timescale: number_attr(tag, "timescale", 1.0),
        start_number: number_attr(tag, "startNumber", 1.0),
        duration: attr_val(tag, "duration").map(|value| js_number(&value)),
        initialization: attr_val(tag, "initialization"),
        media: attr_val(tag, "media").unwrap_or_default(),
    }
}

struct TimelineEntry {
    t: Option<f64>,
    d: f64,
    r: f64,
}

fn parse_segment_timeline(body: &str) -> Vec<TimelineEntry> {
    static ENTRY: OnceLock<Regex> = OnceLock::new();
    let pattern = ENTRY.get_or_init(|| re(r"(?is)<S\b([^>]*)/?\s*>"));
    pattern
        .captures_iter(body)
        .map(|captures| {
            let attrs = captures
                .get(1)
                .map(|found| found.as_str().to_string())
                .unwrap_or_default();
            TimelineEntry {
                t: attr_val(&attrs, "t").map(|value| js_number(&value)),
                d: number_attr(&attrs, "d", 0.0),
                r: number_attr(&attrs, "r", 0.0),
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn expand_timeline(
    entries: &[TimelineEntry],
    period_duration: Option<f64>,
    timescale: f64,
    start_number: f64,
    id: &str,
    bandwidth: f64,
    media: &str,
    base: &str,
) -> Result<Vec<MediaPart>, MediaParseError> {
    let mut parts = Vec::new();
    let mut time = 0.0;
    let mut seq = start_number;
    let mut index = 0usize;
    for (position, entry) in entries.iter().enumerate() {
        if let Some(t) = entry.t {
            time = t;
        }
        let mut repeats = if entry.r >= 0.0 {
            entry.r
        } else {
            let next_t = entries.get(position + 1).and_then(|next| next.t);
            let computed = if let Some(next_t) = next_t {
                (next_t - time) / entry.d
            } else if let Some(duration) = period_duration {
                (duration * timescale - time) / entry.d
            } else {
                return Ok(parts);
            };
            let computed = computed.round() - 1.0;
            if computed < 0.0 {
                0.0
            } else {
                computed
            }
        };
        if repeats.is_nan() {
            repeats = 0.0;
        }
        let mut step = 0.0;
        while step <= repeats {
            let filled = fill_uri_template(media, id, seq, bandwidth, time);
            let url = resolve_uri(base, &filled).map_err(|failure| {
                MediaParseError::new(
                    MediaErrorCode::SourceInvalid,
                    format!("segment {filled}: {}", failure.diagnostic.reason.as_str()),
                )
            })?;
            parts.push(MediaPart {
                url,
                index,
                byte_range: None,
                key: None,
            });
            index += 1;
            time += entry.d;
            seq += 1.0;
            step += 1.0;
        }
    }
    Ok(parts)
}

fn template_plan(
    tag: &str,
    body: &str,
    representation: &Representation,
    base: &str,
    period_duration: Option<f64>,
) -> Result<SegmentPlan, MediaParseError> {
    let template = parse_template_attrs(tag);
    let id = representation.id.as_str();
    let bandwidth = representation.bandwidth;
    let init = match template.initialization.as_deref() {
        Some(initialization) => {
            let filled = fill_uri_template(initialization, id, 0.0, bandwidth, 0.0);
            Some(InitSegment {
                url: resolve_uri(base, &filled).map_err(|failure| {
                    MediaParseError::new(
                        MediaErrorCode::SourceInvalid,
                        format!("init {filled}: {}", failure.diagnostic.reason.as_str()),
                    )
                })?,
                byte_range: None,
                key: None,
            })
        }
        None => None,
    };
    static TIMELINE: OnceLock<Regex> = OnceLock::new();
    let timeline = TIMELINE
        .get_or_init(|| re(r"(?is)<SegmentTimeline\b[^>]*>([\s\S]*?)</SegmentTimeline>"))
        .captures(body)
        .and_then(|captures| captures.get(1).map(|found| found.as_str().to_string()));
    let segments = if let Some(timeline) = timeline {
        let entries = parse_segment_timeline(&timeline);
        expand_timeline(
            &entries,
            period_duration,
            template.timescale,
            template.start_number,
            id,
            bandwidth,
            &template.media,
            base,
        )?
    } else if let (Some(duration), Some(period_duration)) = (template.duration, period_duration) {
        let count = (period_duration * template.timescale / duration).ceil();
        let count = if count.is_finite() && count > 0.0 {
            count as usize
        } else {
            0
        };
        let mut segments = Vec::with_capacity(count);
        for step in 0..count {
            let number = template.start_number + step as f64;
            let time = step as f64 * duration;
            let filled = fill_uri_template(&template.media, id, number, bandwidth, time);
            let url = resolve_uri(base, &filled).map_err(|failure| {
                MediaParseError::new(
                    MediaErrorCode::SourceInvalid,
                    format!("segment {filled}: {}", failure.diagnostic.reason.as_str()),
                )
            })?;
            segments.push(MediaPart {
                url,
                index: step,
                byte_range: None,
                key: None,
            });
        }
        segments
    } else {
        Vec::new()
    };
    Ok(SegmentPlan {
        container: Container::Fmp4,
        stream_bytes: None,
        connections: None,
        init,
        segments,
        is_complete: true,
    })
}

fn list_plan(body: &str, base: &str) -> Result<SegmentPlan, MediaParseError> {
    static INIT: OnceLock<Regex> = OnceLock::new();
    static SEGMENT: OnceLock<Regex> = OnceLock::new();
    let init = INIT
        .get_or_init(|| re(r"(?is)<Initialization\b([^>]*)/?\s*>"))
        .captures(body)
        .and_then(|captures| {
            let attrs = captures.get(1)?.as_str();
            let source = attr_val(attrs, "sourceURL")?;
            Some((source, attr_val(attrs, "range")))
        });
    let init = match init {
        Some((source, range)) => Some(InitSegment {
            url: resolve_uri(base, &source).map_err(|failure| {
                MediaParseError::new(
                    MediaErrorCode::SourceInvalid,
                    format!("init {source}: {}", failure.diagnostic.reason.as_str()),
                )
            })?,
            byte_range: range.map(|range| parse_range(&range)),
            key: None,
        }),
        None => None,
    };
    let mut segments = Vec::new();
    let mut index = 0usize;
    for captures in SEGMENT
        .get_or_init(|| re(r"(?is)<SegmentURL\b([^>]*)/?\s*>"))
        .captures_iter(body)
    {
        let Some(attrs) = captures.get(1).map(|found| found.as_str()) else {
            continue;
        };
        let Some(media) = attr_val(attrs, "media") else {
            continue;
        };
        let url = resolve_uri(base, &media).map_err(|failure| {
            MediaParseError::new(
                MediaErrorCode::SourceInvalid,
                format!("segment {media}: {}", failure.diagnostic.reason.as_str()),
            )
        })?;
        segments.push(MediaPart {
            url,
            index,
            byte_range: attr_val(attrs, "mediaRange").map(|range| parse_range(&range)),
            key: None,
        });
        index += 1;
    }
    Ok(SegmentPlan {
        container: Container::Fmp4,
        stream_bytes: None,
        connections: None,
        init,
        segments,
        is_complete: true,
    })
}

fn single_plan(base: &str) -> SegmentPlan {
    SegmentPlan {
        container: Container::Single,
        stream_bytes: None,
        connections: None,
        init: None,
        segments: vec![MediaPart {
            url: base.to_string(),
            index: 0,
            byte_range: None,
            key: None,
        }],
        is_complete: true,
    }
}

/// The first `SegmentTemplate` in a body, rebuilt as a pseudo-tag whose
/// attributes the template reader can consume.
fn find_segment_template(body: &str) -> Option<(String, String)> {
    static PAIRED: OnceLock<Regex> = OnceLock::new();
    static SELF_CLOSING: OnceLock<Regex> = OnceLock::new();
    if let Some(captures) = PAIRED
        .get_or_init(|| re(r"(?is)<(SegmentTemplate)\b([^>]*)>([\s\S]*?)</SegmentTemplate>"))
        .captures(body)
    {
        let attrs = captures
            .get(2)
            .map(|found| found.as_str())
            .unwrap_or_default();
        let inner = captures
            .get(3)
            .map(|found| found.as_str())
            .unwrap_or_default();
        return Some((format!("<SegmentTemplate {attrs}>"), inner.to_string()));
    }
    SELF_CLOSING
        .get_or_init(|| re(r"(?is)<SegmentTemplate\b([^>]*)/>"))
        .captures(body)
        .map(|captures| {
            let attrs = captures
                .get(1)
                .map(|found| found.as_str())
                .unwrap_or_default();
            (format!("<SegmentTemplate {attrs}>"), String::new())
        })
}

fn find_segment_list(body: &str) -> Option<String> {
    static LIST: OnceLock<Regex> = OnceLock::new();
    LIST.get_or_init(|| re(r"(?is)<SegmentList\b[^>]*>([\s\S]*?)</SegmentList>"))
        .captures(body)
        .and_then(|captures| captures.get(1).map(|found| found.as_str().to_string()))
}

fn find_base_url(body: &str) -> Option<String> {
    static BASE: OnceLock<Regex> = OnceLock::new();
    BASE.get_or_init(|| re(r"(?is)<BaseURL[^>]*>([^<]+)</BaseURL>"))
        .captures(body)
        .and_then(|captures| {
            captures
                .get(1)
                .map(|found| found.as_str().trim().to_string())
        })
}

fn representation_plan(
    representation: &Representation,
    set_body: &str,
    set_base: &str,
    period_duration: Option<f64>,
) -> Result<SegmentPlan, MediaParseError> {
    let base_href =
        find_base_url(&representation.body).or_else(|| attr_val(&representation.attrs, "baseURL"));
    let base = match base_href {
        Some(href) => resolve_uri(set_base, &href).map_err(|failure| {
            MediaParseError::new(
                MediaErrorCode::SourceInvalid,
                format!("baseURL {href}: {}", failure.diagnostic.reason.as_str()),
            )
        })?,
        None => set_base.to_string(),
    };
    if let Some((tag, body)) = find_segment_template(&representation.body) {
        return template_plan(&tag, &body, representation, &base, period_duration);
    }
    if let Some(list) = find_segment_list(&representation.body) {
        return list_plan(&list, &base);
    }
    if let Some((tag, body)) = find_segment_template(set_body) {
        return template_plan(&tag, &body, representation, &base, period_duration);
    }
    if let Some(list) = find_segment_list(set_body) {
        return list_plan(&list, &base);
    }
    Ok(single_plan(&base))
}

fn pick_best_plan(
    sets: &[&AdaptationSet],
    period_base: &str,
    period_duration: Option<f64>,
    _mpd_url: &str,
) -> Result<Option<SegmentPlan>, MediaParseError> {
    let mut best: Option<(Representation, usize, String)> = None;
    for (index, set) in sets.iter().enumerate() {
        let set_base = level_base_url(&set.body, period_base)?;
        for representation in extract_representations(&set.body) {
            let better = match &best {
                Some((current, _, _)) => representation.bandwidth > current.bandwidth,
                None => true,
            };
            if better {
                best = Some((representation, index, set_base.clone()));
            }
        }
    }
    match best {
        Some((representation, index, set_base)) => Ok(Some(representation_plan(
            &representation,
            &sets[index].body,
            &set_base,
            period_duration,
        )?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_plan::Container;

    const BASE: &str = "https://cdn.example/streams/m.mpd";

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/../../scripts/parity/fixtures/media/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture")
    }

    #[test]
    fn timeline_expands_number_and_time_templates() {
        let plans = parse_dash(&fixture("dash-timeline-number.mpd"), BASE).unwrap();
        assert!(plans.audio.is_none());
        assert_eq!(plans.video.container, Container::Fmp4);
        assert_eq!(
            plans.video.init.as_ref().map(|init| init.url.as_str()),
            Some("https://cdn.example/streams/init-v.mp4")
        );
        let urls: Vec<&str> = plans
            .video
            .segments
            .iter()
            .map(|segment| segment.url.as_str())
            .collect();
        assert_eq!(
            urls,
            vec![
                "https://cdn.example/streams/seg-v-00001.m4s",
                "https://cdn.example/streams/seg-v-00002.m4s",
                "https://cdn.example/streams/seg-v-00003.m4s",
                "https://cdn.example/streams/seg-v-00004.m4s",
                "https://cdn.example/streams/seg-v-00005.m4s",
            ]
        );
    }

    #[test]
    fn duration_templates_count_against_the_period() {
        let plans = parse_dash(&fixture("dash-duration-template.mpd"), BASE).unwrap();
        let urls: Vec<&str> = plans
            .video
            .segments
            .iter()
            .map(|segment| segment.url.as_str())
            .collect();
        assert_eq!(
            urls,
            vec![
                "https://cdn.example/streams/seg-r1-5-2000000.m4s",
                "https://cdn.example/streams/seg-r1-6-2000000.m4s",
                "https://cdn.example/streams/seg-r1-7-2000000.m4s",
            ]
        );
    }

    #[test]
    fn segment_lists_keep_ranges_and_audio_plans() {
        let plans = parse_dash(&fixture("dash-segment-list.mpd"), BASE).unwrap();
        assert_eq!(plans.video.segments.len(), 2);
        assert_eq!(
            plans.video.init.as_ref().unwrap().byte_range,
            Some(ByteRange {
                offset: 0,
                length: 1024
            })
        );
        assert_eq!(
            plans.video.segments[1].byte_range,
            Some(ByteRange {
                offset: 4096,
                length: 4096
            })
        );
        let audio = plans.audio.expect("audio adaptation set");
        assert_eq!(
            audio.segments[0].url,
            "https://cdn.example/streams/audio.mp4"
        );
    }

    #[test]
    fn plain_baseurl_becomes_a_single_segment() {
        let plans = parse_dash(&fixture("dash-plain-baseurl.mpd"), BASE).unwrap();
        assert_eq!(plans.video.container, Container::Single);
        assert_eq!(
            plans.video.segments[0].url,
            "https://cdn.example/streams/v2.mp4"
        );
    }

    #[test]
    fn baseurl_hierarchies_resolve_level_by_level() {
        let plans = parse_dash(&fixture("dash-baseurl-hierarchy.mpd"), BASE).unwrap();
        assert_eq!(
            plans.video.segments[0].url,
            "https://cdn2.example/content/show1/video/1080p.mp4"
        );
    }

    #[test]
    fn highest_bandwidth_representations_win_for_each_kind() {
        let plans = parse_dash(&fixture("dash-bandwidth-select.mpd"), BASE).unwrap();
        assert_eq!(
            plans.video.segments[0].url,
            "https://cdn.example/streams/seg-v-1.m4s"
        );
        let audio = plans.audio.expect("audio");
        assert_eq!(
            audio.segments[0].url,
            "https://cdn.example/streams/seg-a-1.m4s"
        );
        assert_eq!(
            audio.init.as_ref().map(|init| init.url.as_str()),
            Some("https://cdn.example/streams/init-a.mp4")
        );
    }

    #[test]
    fn dynamic_and_drm_manifests_are_refused() {
        assert_eq!(
            parse_dash(&fixture("dash-dynamic.mpd"), BASE)
                .err()
                .map(|error| error.code),
            Some(MediaErrorCode::UnsupportedLive)
        );
        assert_eq!(
            parse_dash(&fixture("dash-drm.mpd"), BASE)
                .err()
                .map(|error| error.code),
            Some(MediaErrorCode::UnsupportedEncryption)
        );
    }

    #[test]
    fn manifests_without_video_are_unsupported() {
        assert_eq!(
            parse_dash(&fixture("dash-no-video.mpd"), BASE)
                .err()
                .map(|error| error.code),
            Some(MediaErrorCode::UnsupportedMaster)
        );
    }

    #[test]
    fn negative_repeat_fills_the_period() {
        let plans = parse_dash(&fixture("dash-timeline-neg-r.mpd"), BASE).unwrap();
        assert_eq!(plans.video.segments.len(), 5);
        assert_eq!(
            plans.video.segments[4].url,
            "https://cdn.example/streams/seg-5.m4s"
        );
    }

    #[test]
    fn a_dynamic_child_does_not_make_the_manifest_live() {
        let plans = parse_dash(&fixture("dash-static-dynamic-child.mpd"), BASE).unwrap();
        assert_eq!(plans.video.segments.len(), 2);
    }

    #[test]
    fn content_type_selects_the_kind_when_mime_type_is_absent() {
        let plans = parse_dash(&fixture("dash-contenttype.mpd"), BASE).unwrap();
        assert_eq!(
            plans.video.segments[0].url,
            "https://cdn.example/streams/v/1.m4s"
        );
        assert!(plans.audio.is_some());
    }

    #[test]
    fn templates_expand_escaped_dollars_and_zero_padding() {
        let plans = parse_dash(&fixture("dash-subnumber-template.mpd"), BASE).unwrap();
        assert_eq!(
            plans.video.init.as_ref().map(|init| init.url.as_str()),
            Some("https://cdn.example/streams/init-7000.mp4")
        );
        assert_eq!(
            plans.video.segments[0].url,
            "https://cdn.example/streams/seg-3-$-0.m4s"
        );
    }
}
