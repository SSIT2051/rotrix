//! `rotrix` — command line client for a running `rotrixd`.
//!
//! Same RPC channels as the UI (and as Motrix's renderer), so scripting Rotrix
//! is identical to driving Motrix from its own renderer.

use clap::{Parser, Subcommand};
use rotrix_core::format::{format_bytes, format_speed, UnitSystem};
use serde_json::{json, Value};

#[derive(Debug, Parser)]
#[command(
    name = "rotrix",
    version,
    about = "Rotrix download manager CLI (Motrix, in Rust)"
)]
struct Cli {
    /// Base URL of the Rotrix server.
    #[arg(
        long,
        env = "ROTRIX_URL",
        default_value = "http://127.0.0.1:29100",
        global = true
    )]
    url: String,

    /// Bearer token, when the server was started with `--token`.
    #[arg(long, env = "ROTRIX_TOKEN", global = true)]
    token: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Add one or more downloads.
    Add {
        uris: Vec<String>,
        /// Target folder.
        #[arg(long, short)]
        dir: Option<String>,
        /// Override the file name.
        #[arg(long, short)]
        name: Option<String>,
    },
    /// List tasks.
    List {
        #[arg(long, default_value = "all")]
        filter: String,
        #[arg(long)]
        search: Option<String>,
        /// Print the raw JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Pause a task (or every task with `--all`).
    Pause {
        id: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Resume a task (or every task with `--all`).
    Resume {
        id: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Remove a task from the list.
    Rm {
        id: String,
        /// Also delete the downloaded file.
        #[arg(long)]
        delete_file: bool,
    },
    /// Pause everything.
    PauseAll,
    /// Resume everything.
    ResumeAll,
    /// Remove completed, failed and paused tasks.
    Clear,
    /// Engine and transfer statistics.
    Stats {
        #[arg(long)]
        json: bool,
    },
    /// Engine status.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Read or write settings (`key=value`, dotted keys allowed).
    Settings {
        #[arg(long)]
        json: bool,
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
    },
    /// Notifications.
    Notifications {
        #[arg(long)]
        json: bool,
    },
    /// Format a byte count with Motrix's unit rules.
    Format {
        bytes: u64,
        #[arg(long, value_parser = ["decimal", "binary"], default_value = "decimal")]
        units: String,
        #[arg(long, default_value_t = 2)]
        decimals: u32,
        /// Format as a transfer speed instead.
        #[arg(long)]
        speed: bool,
    },
    /// Server health.
    Health,
}

struct Client {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

impl Client {
    fn new(base: String, token: Option<String>) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            token,
            http: reqwest::Client::new(),
        }
    }

    async fn call(&self, kind: &str, channel: &str, args: Value) -> Result<Value, String> {
        let mut request = self
            .http
            .post(format!("{}/rpc/{kind}/{}", self.base, channel))
            .json(&json!({ "args": args }));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(&text).map_err(|_| {
            format!(
                "HTTP {status}: {}",
                text.chars().take(200).collect::<String>()
            )
        })?;
        if !status.is_success() {
            let message = value
                .get("error")
                .map(|error| error.to_string())
                .unwrap_or_else(|| text.clone());
            return Err(format!("HTTP {status}: {message}"));
        }
        Ok(value)
    }

    async fn command(&self, channel: &str, args: Value) -> Result<Value, String> {
        self.call("command", channel, args).await
    }

    async fn query(&self, channel: &str, args: Value) -> Result<Value, String> {
        self.call("query", channel, args).await
    }
}

fn units(value: &str) -> UnitSystem {
    if value == "binary" {
        UnitSystem::Binary
    } else {
        UnitSystem::Decimal
    }
}

fn human_bytes(value: u64) -> String {
    format_bytes(value.into(), UnitSystem::Binary, 2)
}

fn set_dotted(root: &mut Value, path: &str, raw: &str) {
    let parsed = match raw {
        "true" => json!(true),
        "false" => json!(false),
        other => match other.parse::<i64>() {
            Ok(number) => json!(number),
            Err(_) => json!(other),
        },
    };
    let mut current = root;
    let parts: Vec<&str> = path.split('.').collect();
    for part in &parts[..parts.len() - 1] {
        if !current.is_object() {
            *current = json!({});
        }
        current = current
            .as_object_mut()
            .expect("object")
            .entry((*part).to_string())
            .or_insert(json!({}));
    }
    current
        .as_object_mut()
        .expect("object")
        .insert(parts[parts.len() - 1].to_string(), parsed);
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let client = Client::new(cli.url, cli.token);
    if let Err(error) = run(&client, cli.command).await {
        eprintln!("rotrix: {error}");
        std::process::exit(1);
    }
}

async fn run(client: &Client, command: Command) -> Result<(), String> {
    match command {
        Command::Add { uris, dir, name } => {
            if uris.is_empty() {
                return Err("no uri supplied".into());
            }
            let task = client
                .command(
                    "command:createTask",
                    json!([{ "uris": uris, "saveDir": dir, "filename": name }]),
                )
                .await?;
            println!("added {}", task["id"].as_str().unwrap_or("?"));
        }
        Command::List {
            filter,
            search,
            json: raw,
        } => {
            let tasks = client
                .query(
                    "query:listTasks",
                    json!([{ "filter": filter, "search": search }]),
                )
                .await?;
            if raw {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&tasks).unwrap_or_default()
                );
                return Ok(());
            }
            let list = tasks.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("no tasks");
                return Ok(());
            }
            println!(
                "{:<38} {:>10} {:>10}  {:<12} NAME",
                "ID", "SIZE", "SPEED", "STATUS"
            );
            for task in list {
                println!(
                    "{:<38} {:>10} {:>10}  {:<12} {}",
                    task["id"].as_str().unwrap_or(""),
                    human_bytes(task["totalBytes"].as_u64().unwrap_or(0)),
                    format_speed(
                        task["downloadSpeed"].as_u64().unwrap_or(0).into(),
                        UnitSystem::Binary
                    ),
                    task["status"].as_str().unwrap_or(""),
                    task["filename"].as_str().unwrap_or(""),
                );
            }
        }
        Command::Pause { id, all } => {
            if all {
                client.command("command:pauseAllTasks", json!([])).await?;
                println!("paused all");
            } else {
                let id = id.ok_or("task id required (or --all)")?;
                client.command("command:pauseTask", json!([id])).await?;
                println!("paused");
            }
        }
        Command::Resume { id, all } => {
            if all {
                client.command("command:resumeAllTasks", json!([])).await?;
                println!("resumed all");
            } else {
                let id = id.ok_or("task id required (or --all)")?;
                client.command("command:resumeTask", json!([id])).await?;
                println!("resumed");
            }
        }
        Command::Rm { id, delete_file } => {
            client
                .command(
                    "command:removeTask",
                    json!([{ "id": id, "deleteFile": delete_file }]),
                )
                .await?;
            println!("removed");
        }
        Command::PauseAll => {
            client.command("command:pauseAllTasks", json!([])).await?;
            println!("paused all");
        }
        Command::ResumeAll => {
            client.command("command:resumeAllTasks", json!([])).await?;
            println!("resumed all");
        }
        Command::Clear => {
            let result = client
                .command("command:clearStoppedTasks", json!([]))
                .await?;
            println!("removed {}", result["removed"].as_u64().unwrap_or(0));
        }
        Command::Stats { json: raw } => {
            let stats = client.query("query:getStats", json!([])).await?;
            if raw {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&stats).unwrap_or_default()
                );
            } else {
                println!(
                    "down {}  up {}  active {}  waiting {}  stopped {}",
                    format_speed(
                        stats["totalDownloadSpeed"].as_u64().unwrap_or(0).into(),
                        UnitSystem::Binary
                    ),
                    format_speed(
                        stats["totalUploadSpeed"].as_u64().unwrap_or(0).into(),
                        UnitSystem::Binary
                    ),
                    stats["activeTasks"].as_u64().unwrap_or(0),
                    stats["waitingTasks"].as_u64().unwrap_or(0),
                    stats["stoppedTasks"].as_u64().unwrap_or(0),
                );
            }
        }
        Command::Status { json: raw } => {
            let status = client.query("query:getEngineStatus", json!([])).await?;
            if raw {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).unwrap_or_default()
                );
            } else {
                println!(
                    "engine {} backend {} rpc {} listen {} version {}",
                    status["state"].as_str().unwrap_or("?"),
                    status["backend"].as_str().unwrap_or("?"),
                    status["rpcPort"].as_u64().unwrap_or(0),
                    status["listenPort"].as_u64().unwrap_or(0),
                    status["version"].as_str().unwrap_or("—"),
                );
            }
        }
        Command::Settings { json: raw, set } => {
            if set.is_empty() {
                let settings = client.query("query:getSettings", json!([])).await?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&settings).unwrap_or_default()
                );
                return Ok(());
            }
            let mut patch = json!({});
            for assignment in set {
                let (key, value) = assignment
                    .split_once('=')
                    .ok_or_else(|| format!("expected key=value, got {assignment}"))?;
                set_dotted(&mut patch, key, value);
            }
            let updated = client
                .command("command:updateSettings", json!([{ "settings": patch }]))
                .await?;
            if raw {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&updated).unwrap_or_default()
                );
            } else {
                println!("settings updated");
            }
        }
        Command::Notifications { json: raw } => {
            let list = client.query("query:listNotifications", json!([])).await?;
            if raw {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).unwrap_or_default()
                );
            } else {
                for item in list.as_array().cloned().unwrap_or_default() {
                    println!(
                        "[{}] {}: {}",
                        item["level"].as_str().unwrap_or("info"),
                        item["title"].as_str().unwrap_or(""),
                        item["body"].as_str().unwrap_or("")
                    );
                }
            }
        }
        Command::Format {
            bytes,
            units: unit,
            decimals,
            speed,
        } => {
            if speed {
                println!("{}", format_speed(bytes.into(), units(&unit)));
            } else {
                println!("{}", format_bytes(bytes.into(), units(&unit), decimals));
            }
        }
        Command::Health => {
            let response = client
                .http
                .get(format!("{}/healthz", client.base))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let text = response.text().await.map_err(|e| e.to_string())?;
            println!("{text}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_set_builds_nested_patch() {
        let mut patch = json!({});
        set_dotted(&mut patch, "engine.split", "32");
        set_dotted(&mut patch, "app.theme", "dark");
        set_dotted(&mut patch, "app.reduceMotion", "true");
        assert_eq!(patch["engine"]["split"], 32);
        assert_eq!(patch["app"]["theme"], "dark");
        assert_eq!(patch["app"]["reduceMotion"], true);
    }
}
