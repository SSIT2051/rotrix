//! Parity binary: the Rust side of `scripts/parity/run.sh`.
//!
//! Reads the case file the Motrix harness writes and prints Rotrix's answers in
//! the same shape, so the two can be compared case by case.

use rotrix_core::format::{format_bytes, format_speed, format_speed_limit, ByteValue, UnitSystem};
use rotrix_core::i18n;
use rotrix_core::progress::{self, MediaDownload, MediaProgress, ProgressTask};
use rotrix_core::protocol;
use rotrix_core::settings::SpeedLimitSettings;
use rotrix_core::speed_limit::{compute_effective_limits, within_window, LimitContext, LocalTime};
use rotrix_core::tray;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::error::Error;

#[derive(Deserialize)]
struct Cases {
    format: Vec<FormatCase>,
    window: Vec<WindowCase>,
    limits: Vec<LimitCase>,
    progress: Vec<Value>,
    share: Vec<ShareCase>,
    #[serde(rename = "pureProgress")]
    pure_progress: Vec<Value>,
    segment: Vec<SegmentCase>,
    #[serde(rename = "traySpeed")]
    tray_speed: Vec<TraySpeedCase>,
    #[serde(rename = "trayPolicy")]
    tray_policy: Vec<TrayPolicyCase>,
    #[serde(rename = "traySvg")]
    tray_svg: Vec<TraySvgCase>,
    #[serde(rename = "mediaUrls")]
    media_urls: Vec<String>,
    #[serde(rename = "downloadSources")]
    download_sources: Vec<String>,
    #[serde(rename = "sourceLists")]
    source_lists: Vec<Vec<String>>,
    hls: Vec<MediaCase>,
    dash: Vec<MediaCase>,
}

#[derive(Deserialize)]
struct MediaCase {
    #[allow(dead_code)]
    name: String,
    text: String,
    url: String,
}

#[derive(Deserialize)]
struct ShareCase {
    uploaded: Value,
    total: Value,
}

#[derive(Deserialize)]
struct SegmentCase {
    downloaded: f64,
    total: f64,
    completed: bool,
}

#[derive(Deserialize)]
struct FormatCase {
    bytes: Value,
    #[serde(rename = "unitSystem")]
    unit_system: String,
    decimals: u32,
}

#[derive(Deserialize)]
struct Schedule {
    enabled: bool,
    from: String,
    to: String,
    days: Vec<u8>,
}

#[derive(Deserialize)]
struct WindowCase {
    schedule: Schedule,
    now: Time,
}

#[derive(Deserialize)]
struct LimitCase {
    settings: SpeedLimitSettings,
    now: Time,
    #[serde(rename = "videoAppRunning")]
    video_app_running: bool,
}

#[derive(Deserialize)]
struct TraySpeedCase {
    bytes: Value,
    #[serde(rename = "unitSystem")]
    unit_system: String,
}

#[derive(Deserialize)]
struct TrayPolicyCase {
    #[serde(rename = "lightweightMode")]
    lightweight_mode: bool,
    platform: String,
    #[serde(rename = "runMode")]
    run_mode: u8,
}

#[derive(Deserialize)]
struct TraySvgCase {
    #[serde(rename = "uploadSpeed")]
    upload_speed: Value,
    #[serde(rename = "downloadSpeed")]
    download_speed: Value,
    #[serde(rename = "unitSystem")]
    unit_system: String,
}

#[derive(Deserialize, Serialize)]
struct Time {
    weekday: u8,
    hour: u32,
    minute: u32,
}

#[derive(Serialize)]
struct Expected {
    format: Vec<String>,
    speed: Vec<String>,
    #[serde(rename = "speedLimit")]
    speed_limit: Vec<String>,
    window: Vec<bool>,
    limits: Vec<Value>,
    progress: Vec<Value>,
    #[serde(rename = "pureProgress")]
    pure_progress: Vec<f64>,
    segment: Vec<f64>,
    percent: Vec<f64>,
    share: Vec<f64>,
    #[serde(rename = "traySpeed")]
    tray_speed: Vec<String>,
    #[serde(rename = "trayPolicy")]
    tray_policy: Vec<Value>,
    #[serde(rename = "traySvg")]
    tray_svg: Vec<String>,
    #[serde(rename = "mediaClassify")]
    media_classify: Vec<String>,
    #[serde(rename = "mediaSite")]
    media_site: Vec<bool>,
    #[serde(rename = "mediaYouTube")]
    media_youtube: Vec<bool>,
    #[serde(rename = "downloadSources")]
    download_sources: Vec<Value>,
    #[serde(rename = "sourceLists")]
    source_lists: Vec<Value>,
    #[serde(rename = "hlsMaster")]
    hls_master: Vec<Value>,
    #[serde(rename = "hlsMedia")]
    hls_media: Vec<Value>,
    dash: Vec<Value>,
}

#[derive(Serialize)]
struct Catalog {
    commands: Vec<String>,
    queries: Vec<String>,
    events: Vec<String>,
    locales: Vec<String>,
    #[serde(rename = "enUSKeys")]
    en_us_keys: Vec<String>,
}

/// JSON numbers and the `"NaN"`/`"Infinity"` strings the harness uses for the
/// values JavaScript can hold and JSON cannot.
fn number(value: &Value) -> f64 {
    match value {
        Value::Number(number) => number.as_f64().unwrap_or(0.0),
        Value::String(text) => match text.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            other => other.parse().unwrap_or(0.0),
        },
        _ => f64::NAN,
    }
}

fn progress_task(value: &Value) -> ProgressTask {
    let media = value
        .get("mediaProgress")
        .filter(|m| !m.is_null())
        .map(|m| MediaProgress {
            version: m.get("version").and_then(Value::as_u64).unwrap_or(1) as u32,
            phase: m
                .get("phase")
                .and_then(Value::as_str)
                .unwrap_or("preparing")
                .to_string(),
            download: MediaDownload {
                progress: number(
                    m.get("download")
                        .and_then(|d| d.get("progress"))
                        .unwrap_or(&Value::Null),
                ),
                completed_parts: m
                    .get("download")
                    .and_then(|d| d.get("completedParts"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32,
                total_parts: m
                    .get("download")
                    .and_then(|d| d.get("totalParts"))
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u32,
                total_bytes: m
                    .get("download")
                    .and_then(|d| d.get("totalBytes"))
                    .filter(|v| !v.is_null())
                    .map(number),
            },
            mux_progress: m.get("muxProgress").filter(|v| !v.is_null()).map(number),
            output_bytes: m.get("outputBytes").filter(|v| !v.is_null()).map(number),
        });
    ProgressTask {
        kind: match value
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("direct")
        {
            "bt" => rotrix_core::model::TaskKind::Bt,
            "hls" => rotrix_core::model::TaskKind::Hls,
            "mux" => rotrix_core::model::TaskKind::Mux,
            _ => rotrix_core::model::TaskKind::Direct,
        },
        status: match value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("queued")
        {
            "fetching_metadata" => rotrix_core::TaskStatus::FetchingMetadata,
            "metadata_ready" => rotrix_core::TaskStatus::MetadataReady,
            "downloading" => rotrix_core::TaskStatus::Downloading,
            "finalizing" => rotrix_core::TaskStatus::Finalizing,
            "seeding" => rotrix_core::TaskStatus::Seeding,
            "paused" => rotrix_core::TaskStatus::Paused,
            "completed" => rotrix_core::TaskStatus::Completed,
            "error" => rotrix_core::TaskStatus::Error,
            "removed" => rotrix_core::TaskStatus::Removed,
            _ => rotrix_core::TaskStatus::Queued,
        },
        progress: number(value.get("progress").unwrap_or(&Value::Null)),
        total_bytes: number(value.get("totalBytes").unwrap_or(&Value::Null)),
        download_speed: number(value.get("downloadSpeed").unwrap_or(&Value::Null)),
        eta_seconds: number(value.get("etaSeconds").unwrap_or(&Value::Null)),
        size_when_done: number(value.get("sizeWhenDone").unwrap_or(&Value::Null)),
        media_progress: media,
    }
}

fn json_number(value: f64) -> Value {
    if value.is_nan() {
        // `JSON.stringify` writes NaN as null, and so does the harness.
        Value::Null
    } else if value.is_infinite() {
        Value::String(if value > 0.0 { "Infinity" } else { "-Infinity" }.into())
    } else {
        serde_json::Number::from_f64(value)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

fn opt_number(value: Option<f64>) -> Value {
    value.map(json_number).unwrap_or(Value::Null)
}

fn byte_value(value: &Value) -> ByteValue<'_> {
    match value {
        Value::Number(number) => ByteValue::Float(number.as_f64().unwrap_or(0.0)),
        Value::String(text) => ByteValue::Text(text),
        _ => ByteValue::Float(0.0),
    }
}

fn units(name: &str) -> UnitSystem {
    UnitSystem::parse(name).unwrap_or(UnitSystem::Decimal)
}

fn schedule_of(schedule: &Schedule) -> rotrix_core::settings::SpeedLimitSchedule {
    rotrix_core::settings::SpeedLimitSchedule {
        enabled: schedule.enabled,
        from: schedule.from.clone(),
        to: schedule.to.clone(),
        days: schedule.days.clone(),
    }
}

fn flatten(value: &Value, prefix: &str, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let next = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(child, &next, out);
            }
        }
        Value::Array(_) => {
            out.insert(prefix.to_string());
        }
        _ => {
            out.insert(prefix.to_string());
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "calc".into());
    match command.as_str() {
        "calc" => {
            let cases_path = args
                .next()
                .ok_or("usage: rotrix-parity calc <cases.json> <out.json>")?;
            let out_path = args
                .next()
                .ok_or("usage: rotrix-parity calc <cases.json> <out.json>")?;
            let cases: Cases = serde_json::from_str(&std::fs::read_to_string(&cases_path)?)?;
            let format: Vec<String> = cases
                .format
                .iter()
                .map(|case| {
                    format_bytes(
                        byte_value(&case.bytes),
                        units(&case.unit_system),
                        case.decimals,
                    )
                })
                .collect();
            let speed: Vec<String> = cases
                .format
                .iter()
                .map(|case| format_speed(byte_value(&case.bytes), units(&case.unit_system)))
                .collect();
            let speed_limit: Vec<String> = cases
                .format
                .iter()
                .map(|case| format_speed_limit(byte_value(&case.bytes), units(&case.unit_system)))
                .collect();
            let window: Vec<bool> = cases
                .window
                .iter()
                .map(|case| {
                    within_window(
                        LocalTime {
                            weekday: case.now.weekday,
                            hour: case.now.hour,
                            minute: case.now.minute,
                        },
                        &schedule_of(&case.schedule),
                    )
                })
                .collect();
            let limits: Vec<Value> = cases
                .limits
                .iter()
                .map(|case| {
                    let profile = compute_effective_limits(
                        &case.settings,
                        LimitContext {
                            now: LocalTime {
                                weekday: case.now.weekday,
                                hour: case.now.hour,
                                minute: case.now.minute,
                            },
                            video_app_running: case.video_app_running,
                        },
                    );
                    serde_json::json!({ "download": profile.download, "upload": profile.upload })
                })
                .collect();
            let progress: Vec<Value> = cases
                .progress
                .iter()
                .map(|case| {
                    let task = progress_task(case);
                    let metrics = progress::transfer_metrics(&task);
                    serde_json::json!({
                        "downloadProgress": opt_number(progress::download_progress(&task)),
                        "stageProgress": opt_number(progress::stage_progress(&task)),
                        "isMediaProcessing": progress::is_media_processing(&task),
                        "mediaPhaseLabel": progress::media_phase_label(&task),
                        "outputSize": opt_number(progress::output_size(&task)),
                        "progressSortValue": opt_number(progress::progress_sort_value(&task)),
                        "transferMetrics": {
                            "bytesTotal": opt_number(metrics.bytes_total),
                            "speedBps": json_number(metrics.speed_bps),
                            "etaSec": opt_number(metrics.eta_sec),
                        },
                    })
                })
                .collect();
            let pure_progress: Vec<f64> = cases
                .pure_progress
                .iter()
                .map(|value| progress::finite_progress(number(value)))
                .collect();
            let percent: Vec<f64> = cases
                .pure_progress
                .iter()
                .map(|value| progress::media_progress_percent(number(value)))
                .collect();
            let segment: Vec<f64> = cases
                .segment
                .iter()
                .map(|case| progress::segment_fraction(case.downloaded, case.total, case.completed))
                .collect();
            let share: Vec<f64> = cases
                .share
                .iter()
                .map(|case| {
                    rotrix_core::format::share_ratio_number(
                        number(&case.uploaded),
                        number(&case.total),
                    )
                })
                .collect();
            let tray_speed: Vec<String> = cases
                .tray_speed
                .iter()
                .map(|case| {
                    tray::format_speed(
                        number(&case.bytes),
                        tray::ByteUnitSystem::resolve(&case.unit_system, tray::Platform::Linux),
                    )
                })
                .collect();
            let tray_policy: Vec<Value> = cases
                .tray_policy
                .iter()
                .map(|case| {
                    let platform = tray::Platform::from_node_name(&case.platform)
                        .unwrap_or(tray::Platform::Linux);
                    let policy = tray::resolve_desktop_background_policy(
                        case.lightweight_mode,
                        platform,
                        tray::RunMode::from_setting(case.run_mode),
                    );
                    serde_json::json!({
                        "keepTray": policy.keep_tray,
                        "releaseMainWindowWhenHidden": policy.release_main_window_when_hidden,
                    })
                })
                .collect();
            let tray_svg: Vec<String> = cases
                .tray_svg
                .iter()
                .map(|case| {
                    tray::build_speedometer_svg(
                        "<g id=\"icon\"/>",
                        number(&case.upload_speed),
                        number(&case.download_speed),
                        tray::ByteUnitSystem::resolve(&case.unit_system, tray::Platform::Linux),
                    )
                })
                .collect();
            let hls_master: Vec<Value> = cases
                .hls
                .iter()
                .map(
                    |case| match rotrix_core::hls::parse_hls_master(&case.text, &case.url) {
                        Ok((variant, audio)) => match audio {
                            Some(audio) => serde_json::json!({
                                "variantUrl": variant,
                                "audioUrl": audio,
                            }),
                            None => serde_json::json!({ "variantUrl": variant }),
                        },
                        Err(error) => serde_json::json!({ "error": error.code.as_str() }),
                    },
                )
                .collect();
            let hls_media: Vec<Value> = cases
                .hls
                .iter()
                .map(
                    |case| match rotrix_core::hls::parse_hls_media(&case.text, &case.url) {
                        Ok(plan) => serde_json::to_value(plan).unwrap_or(Value::Null),
                        Err(error) => serde_json::json!({ "error": error.code.as_str() }),
                    },
                )
                .collect();
            let dash: Vec<Value> = cases
                .dash
                .iter()
                .map(
                    |case| match rotrix_core::dash::parse_dash(&case.text, &case.url) {
                        Ok(plans) => match plans.audio {
                            Some(audio) => serde_json::json!({
                                "video": plans.video,
                                "audio": audio,
                            }),
                            None => serde_json::json!({ "video": plans.video }),
                        },
                        Err(error) => serde_json::json!({ "error": error.code.as_str() }),
                    },
                )
                .collect();
            let download_sources: Vec<Value> = cases
                .download_sources
                .iter()
                .map(|uri| {
                    serde_json::to_value(rotrix_core::download_source::analyze_download_source(
                        uri,
                        &rotrix_core::download_source::ALL_PROTOCOLS,
                    ))
                    .unwrap_or(Value::Null)
                })
                .collect();
            let source_lists: Vec<Value> = cases
                .source_lists
                .iter()
                .map(|uris| {
                    match rotrix_core::download_source::admit_download_sources(
                        uris,
                        "input",
                        &rotrix_core::download_source::ALL_PROTOCOLS,
                    ) {
                        Ok(sources) => {
                            let sources: Vec<Value> = sources
                                .iter()
                                .map(|source| {
                                    serde_json::json!({
                                        "status": "accepted",
                                        "protocol": source.protocol,
                                        "sourceUrl": source.source_url,
                                        "requestUrl": source.request_url,
                                        "host": source.host,
                                    })
                                })
                                .collect();
                            serde_json::json!({ "status": "ok", "sources": sources })
                        }
                        Err(details) => {
                            serde_json::json!({ "status": "error", "details": details })
                        }
                    }
                })
                .collect();
            let media_classify: Vec<String> = cases
                .media_urls
                .iter()
                .map(|url| {
                    match rotrix_core::media_url::classify_media_url(url) {
                        rotrix_core::media_url::MediaUrlKind::VideoPage => "video-page",
                        rotrix_core::media_url::MediaUrlKind::DirectFile => "direct-file",
                        rotrix_core::media_url::MediaUrlKind::Unknown => "unknown",
                    }
                    .to_string()
                })
                .collect();
            let media_site: Vec<bool> = cases
                .media_urls
                .iter()
                .map(|url| rotrix_core::media_url::is_media_site_url(url))
                .collect();
            let media_youtube: Vec<bool> = cases
                .media_urls
                .iter()
                .map(|url| rotrix_core::media_url::is_youtube_url(url))
                .collect();
            let expected = Expected {
                format,
                speed,
                speed_limit,
                window,
                limits,
                progress,
                pure_progress,
                segment,
                percent,
                share,
                tray_speed,
                tray_policy,
                tray_svg,
                media_classify,
                media_site,
                media_youtube,
                download_sources,
                source_lists,
                hls_master,
                hls_media,
                dash,
            };
            std::fs::write(out_path, serde_json::to_string(&expected)?)?;
            Ok(())
        }
        "catalog" => {
            let out_path = args
                .next()
                .ok_or("usage: rotrix-parity catalog <out.json>")?;
            let en_us = i18n::locale_catalog("en-US");
            let mut keys = BTreeSet::new();
            flatten(&en_us, "", &mut keys);
            let mut commands: Vec<String> =
                protocol::COMMANDS.iter().map(|s| s.to_string()).collect();
            let mut queries: Vec<String> =
                protocol::QUERIES.iter().map(|s| s.to_string()).collect();
            let mut events: Vec<String> = protocol::EVENTS.iter().map(|s| s.to_string()).collect();
            commands.sort();
            queries.sort();
            events.sort();
            let catalog = Catalog {
                commands,
                queries,
                events,
                locales: i18n::SUPPORTED_LOCALES
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                en_us_keys: keys.into_iter().collect(),
            };
            std::fs::write(out_path, serde_json::to_string(&catalog)?)?;
            Ok(())
        }
        other => Err(format!("unknown command {other}").into()),
    }
}
