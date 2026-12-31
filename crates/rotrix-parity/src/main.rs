//! Parity binary: the Rust side of `scripts/parity/run.sh`.
//!
//! Reads the case file the Motrix harness writes and prints Rotrix's answers in
//! the same shape, so the two can be compared case by case.

use rotrix_core::format::{format_bytes, format_speed, format_speed_limit, ByteValue, UnitSystem};
use rotrix_core::i18n;
use rotrix_core::protocol;
use rotrix_core::settings::SpeedLimitSettings;
use rotrix_core::speed_limit::{compute_effective_limits, within_window, LimitContext, LocalTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::error::Error;

#[derive(Deserialize)]
struct Cases {
    format: Vec<FormatCase>,
    window: Vec<WindowCase>,
    limits: Vec<LimitCase>,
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
            let expected = Expected {
                format,
                speed,
                speed_limit,
                window,
                limits,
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
