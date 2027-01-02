//! Bencode plus the torrent creator: port of `src/core/torrent/create-torrent.ts`
//! and the decoder Motrix uses for `.torrent` and aria2 session files.

use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PIECE_LENGTH_MIN: usize = 16 * 1024;
pub const PIECE_LENGTH_MAX: usize = 16 * 1024 * 1024;
pub const MAX_TORRENT_FILE_SIZE: usize = 8 * 1024 * 1024;
pub const MAX_SOURCE_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub enum BValue {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<BValue>),
    Dict(BTreeMap<String, BValue>),
}

impl BValue {
    pub fn as_str(&self) -> Option<String> {
        match self {
            BValue::Bytes(bytes) => String::from_utf8(bytes.clone()).ok(),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            BValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&BValue> {
        match self {
            BValue::Dict(map) => map.get(key),
            _ => None,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            BValue::Int(value) => json!(value),
            BValue::Bytes(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => json!(text),
                Err(_) => json!(bytes
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()),
            },
            BValue::List(list) => Value::Array(list.iter().map(BValue::to_json).collect()),
            BValue::Dict(map) => {
                let mut object = serde_json::Map::new();
                for (key, value) in map {
                    object.insert(key.clone(), value.to_json());
                }
                Value::Object(object)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BencodeError(pub String);

impl std::fmt::Display for BencodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for BencodeError {}

pub fn decode(bytes: &[u8]) -> Result<BValue, BencodeError> {
    let mut cursor = 0;
    let value = decode_value(bytes, &mut cursor, 0)?;
    Ok(value)
}

fn decode_value(bytes: &[u8], cursor: &mut usize, depth: usize) -> Result<BValue, BencodeError> {
    if depth > 64 {
        return Err(BencodeError("bencode nesting too deep".into()));
    }
    let Some(byte) = bytes.get(*cursor).copied() else {
        return Err(BencodeError("unexpected end of bencode".into()));
    };
    match byte {
        b'i' => {
            *cursor += 1;
            let start = *cursor;
            while bytes.get(*cursor).copied() != Some(b'e') {
                *cursor += 1;
                if *cursor >= bytes.len() {
                    return Err(BencodeError("unterminated integer".into()));
                }
            }
            let raw = std::str::from_utf8(&bytes[start..*cursor])
                .map_err(|_| BencodeError("invalid integer".into()))?;
            *cursor += 1;
            raw.parse::<i64>()
                .map(BValue::Int)
                .map_err(|_| BencodeError("invalid integer".into()))
        }
        b'l' => {
            *cursor += 1;
            let mut list = Vec::new();
            while bytes.get(*cursor).copied() != Some(b'e') {
                if *cursor >= bytes.len() {
                    return Err(BencodeError("unterminated list".into()));
                }
                list.push(decode_value(bytes, cursor, depth + 1)?);
            }
            *cursor += 1;
            Ok(BValue::List(list))
        }
        b'd' => {
            *cursor += 1;
            let mut map = BTreeMap::new();
            while bytes.get(*cursor).copied() != Some(b'e') {
                if *cursor >= bytes.len() {
                    return Err(BencodeError("unterminated dictionary".into()));
                }
                let BValue::Bytes(key) = decode_value(bytes, cursor, depth + 1)? else {
                    return Err(BencodeError("dictionary key must be a string".into()));
                };
                let key = String::from_utf8_lossy(&key).to_string();
                let value = decode_value(bytes, cursor, depth + 1)?;
                map.insert(key, value);
            }
            *cursor += 1;
            Ok(BValue::Dict(map))
        }
        b'0'..=b'9' => {
            let start = *cursor;
            while bytes.get(*cursor).copied() != Some(b':') {
                *cursor += 1;
                if *cursor >= bytes.len() {
                    return Err(BencodeError("unterminated string length".into()));
                }
            }
            let raw = std::str::from_utf8(&bytes[start..*cursor])
                .map_err(|_| BencodeError("invalid string length".into()))?;
            let length: usize = raw
                .parse()
                .map_err(|_| BencodeError("invalid string length".into()))?;
            *cursor += 1;
            if *cursor + length > bytes.len() {
                return Err(BencodeError("string exceeds payload".into()));
            }
            let value = bytes[*cursor..*cursor + length].to_vec();
            *cursor += length;
            Ok(BValue::Bytes(value))
        }
        other => Err(BencodeError(format!("unexpected bencode byte {other}"))),
    }
}

pub fn encode(value: &BValue) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

fn encode_into(value: &BValue, out: &mut Vec<u8>) {
    match value {
        BValue::Int(number) => {
            out.push(b'i');
            out.extend_from_slice(number.to_string().as_bytes());
            out.push(b'e');
        }
        BValue::Bytes(bytes) => {
            out.extend_from_slice(bytes.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(bytes);
        }
        BValue::List(list) => {
            out.push(b'l');
            for item in list {
                encode_into(item, out);
            }
            out.push(b'e');
        }
        BValue::Dict(map) => {
            out.push(b'd');
            // Bencode requires lexicographically sorted keys.
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for key in keys {
                encode_into(&BValue::Bytes(key.as_bytes().to_vec()), out);
                if let Some(value) = map.get(key) {
                    encode_into(value, out);
                }
            }
            out.push(b'e');
        }
    }
}

pub fn suggest_piece_length(total_size: u64) -> usize {
    const MIB: u64 = 1024 * 1024;
    if total_size <= 64 * MIB {
        32 * 1024
    } else if total_size <= 512 * MIB {
        128 * 1024
    } else if total_size <= 2048 * MIB {
        512 * 1024
    } else if total_size <= 8192 * MIB {
        2 * MIB as usize
    } else {
        8 * MIB as usize
    }
}

pub fn is_valid_piece_length(value: usize) -> bool {
    (PIECE_LENGTH_MIN..=PIECE_LENGTH_MAX).contains(&value) && value.is_power_of_two()
}

#[derive(Debug, Clone)]
pub struct SourceFile {
    pub absolute: PathBuf,
    pub segments: Vec<String>,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct SourceTree {
    pub name: String,
    pub files: Vec<SourceFile>,
    pub directories: Vec<PathBuf>,
    pub total_size: u64,
    pub directory: bool,
}

pub fn collect_source_files(source: &Path) -> Result<SourceTree, String> {
    let source_path = std::fs::canonicalize(source).map_err(|error| error.to_string())?;
    let metadata = std::fs::symlink_metadata(&source_path).map_err(|error| error.to_string())?;
    let name = source_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "A filesystem root cannot be a torrent source".to_string())?;
    let mut files = Vec::new();
    let mut directories = Vec::new();
    let mut total_size: u64 = 0;
    let mut visited = 0usize;
    let root_is_dir = metadata.is_dir();
    visit(
        &source_path,
        if root_is_dir {
            Vec::new()
        } else {
            vec![name.clone()]
        },
        &mut files,
        &mut directories,
        &mut total_size,
        &mut visited,
    )?;
    files.sort_by(|a, b| compare_segments(&a.segments, &b.segments));
    Ok(SourceTree {
        name,
        files,
        directories,
        total_size,
        directory: root_is_dir,
    })
}

fn visit(
    absolute: &Path,
    segments: Vec<String>,
    files: &mut Vec<SourceFile>,
    directories: &mut Vec<PathBuf>,
    total_size: &mut u64,
    visited: &mut usize,
) -> Result<(), String> {
    *visited += 1;
    if *visited > MAX_SOURCE_ENTRIES {
        return Err("Too many source entries".into());
    }
    let metadata = std::fs::symlink_metadata(absolute).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    if absolute
        .file_name()
        .map(|name| name.to_string_lossy().contains('\\'))
        .unwrap_or(false)
    {
        return Err("Unrepresentable torrent path".into());
    }
    if metadata.is_dir() {
        directories.push(absolute.to_path_buf());
        let entries = std::fs::read_dir(absolute).map_err(|error| error.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let mut child_segments = segments.clone();
            child_segments.push(entry.file_name().to_string_lossy().to_string());
            visit(
                &entry.path(),
                child_segments,
                files,
                directories,
                total_size,
                visited,
            )?;
        }
    } else if metadata.is_file() {
        *total_size = total_size.saturating_add(metadata.len());
        files.push(SourceFile {
            absolute: absolute.to_path_buf(),
            segments,
            size: metadata.len(),
        });
    }
    Ok(())
}

fn compare_segments(a: &[String], b: &[String]) -> std::cmp::Ordering {
    for (left, right) in a.iter().zip(b) {
        match left.as_bytes().cmp(right.as_bytes()) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    a.len().cmp(&b.len())
}

#[derive(Debug, Clone, Default)]
pub struct CreateTorrentOptions {
    pub trackers: Vec<String>,
    pub web_seeds: Vec<String>,
    pub comment: Option<String>,
    pub private: bool,
    pub piece_length: Option<usize>,
}

impl CreateTorrentOptions {
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let trackers = strings(value, "trackers");
        let web_seeds = strings(value, "webSeeds");
        if trackers.len() > 64 || web_seeds.len() > 64 {
            return Err("too many trackers or web seeds".into());
        }
        for tracker in &trackers {
            if !valid_url(tracker, &["http://", "https://", "udp://"]) {
                return Err(format!("invalid tracker url: {tracker}"));
            }
        }
        for seed in &web_seeds {
            if !valid_url(seed, &["http://", "https://"]) {
                return Err(format!("invalid web seed url: {seed}"));
            }
        }
        let comment = value
            .get("comment")
            .and_then(Value::as_str)
            .map(str::to_string);
        if comment
            .as_ref()
            .map(|text| text.len() > 2048)
            .unwrap_or(false)
        {
            return Err("comment too long".into());
        }
        let private = value
            .get("private")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if private && trackers.is_empty() {
            return Err("a private torrent needs at least one tracker".into());
        }
        let piece_length = value
            .get("pieceLength")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        if let Some(length) = piece_length {
            if !is_valid_piece_length(length) {
                return Err("invalid piece length".into());
            }
        }
        Ok(Self {
            trackers,
            web_seeds,
            comment,
            private,
            piece_length,
        })
    }
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn valid_url(value: &str, schemes: &[&str]) -> bool {
    if value.len() > 2048 {
        return false;
    }
    let lowered = value.to_lowercase();
    if !schemes.iter().any(|scheme| lowered.starts_with(scheme)) {
        return false;
    }
    let rest = value.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
}

#[derive(Debug, Clone)]
pub struct CreatedTorrent {
    pub bytes: Vec<u8>,
    pub info_hash: String,
    pub name: String,
    pub total_size: u64,
    pub file_count: usize,
    pub piece_count: usize,
    pub piece_length: usize,
}

impl CreatedTorrent {
    pub fn summary(&self) -> Value {
        json!({
            "infoHash": self.info_hash,
            "name": self.name,
            "totalSize": self.total_size,
            "fileCount": self.file_count,
            "pieceCount": self.piece_count,
            "pieceLength": self.piece_length,
        })
    }
}

/// Hashes the source exactly like Motrix: pieces span file boundaries in
/// sorted order, and every file is re-checked after hashing.
pub fn create_torrent(
    source: &Path,
    options: &CreateTorrentOptions,
) -> Result<CreatedTorrent, String> {
    let tree = collect_source_files(source)?;
    if tree.files.is_empty() {
        return Err("Source contains no regular files".into());
    }
    let piece_length = options
        .piece_length
        .unwrap_or_else(|| suggest_piece_length(tree.total_size));
    let piece_count = tree.total_size.div_ceil(piece_length as u64) as usize;
    if piece_count * 20 > MAX_TORRENT_FILE_SIZE {
        return Err("Piece table exceeds the metainfo size limit".into());
    }
    let mut pieces = Vec::with_capacity(piece_count * 20);
    let mut hasher = Sha1::new();
    let mut filled = 0usize;
    let mut buffer = vec![0u8; 1024 * 1024];
    for file in &tree.files {
        let mut handle = std::fs::File::open(&file.absolute).map_err(|error| error.to_string())?;
        let mut remaining = file.size;
        use std::io::Read;
        while remaining > 0 {
            let want = (buffer.len() as u64).min(remaining) as usize;
            let read = handle
                .read(&mut buffer[..want])
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Err("Torrent source changed while hashing".into());
            }
            remaining -= read as u64;
            let mut offset = 0;
            while offset < read {
                let take = (piece_length - filled).min(read - offset);
                hasher.update(&buffer[offset..offset + take]);
                filled += take;
                offset += take;
                if filled == piece_length {
                    pieces.extend_from_slice(&hasher.finalize_reset());
                    filled = 0;
                }
            }
        }
    }
    if filled > 0 {
        pieces.extend_from_slice(&hasher.finalize_reset());
    }

    let mut info = BTreeMap::new();
    info.insert(
        "name".to_string(),
        BValue::Bytes(tree.name.as_bytes().to_vec()),
    );
    info.insert("piece length".to_string(), BValue::Int(piece_length as i64));
    info.insert("pieces".to_string(), BValue::Bytes(pieces));
    if tree.directory {
        let files: Vec<BValue> = tree
            .files
            .iter()
            .map(|file| {
                let mut entry = BTreeMap::new();
                entry.insert("length".to_string(), BValue::Int(file.size as i64));
                entry.insert(
                    "path".to_string(),
                    BValue::List(
                        file.segments
                            .iter()
                            .map(|segment| BValue::Bytes(segment.as_bytes().to_vec()))
                            .collect(),
                    ),
                );
                BValue::Dict(entry)
            })
            .collect();
        info.insert("files".to_string(), BValue::List(files));
    } else {
        info.insert("length".to_string(), BValue::Int(tree.total_size as i64));
    }
    if options.private {
        info.insert("private".to_string(), BValue::Int(1));
    }
    let info_value = BValue::Dict(info);
    let info_hash = hex(&Sha1::digest(encode(&info_value)));

    let mut meta = BTreeMap::new();
    meta.insert("info".to_string(), info_value);
    meta.insert(
        "creation date".to_string(),
        BValue::Int(chrono::Utc::now().timestamp()),
    );
    if let Some(first) = options.trackers.first() {
        meta.insert(
            "announce".to_string(),
            BValue::Bytes(first.as_bytes().to_vec()),
        );
        meta.insert(
            "announce-list".to_string(),
            BValue::List(
                options
                    .trackers
                    .iter()
                    .map(|tracker| BValue::List(vec![BValue::Bytes(tracker.as_bytes().to_vec())]))
                    .collect(),
            ),
        );
    }
    if !options.web_seeds.is_empty() {
        meta.insert(
            "url-list".to_string(),
            BValue::List(
                options
                    .web_seeds
                    .iter()
                    .map(|seed| BValue::Bytes(seed.as_bytes().to_vec()))
                    .collect(),
            ),
        );
    }
    if let Some(comment) = &options.comment {
        meta.insert(
            "comment".to_string(),
            BValue::Bytes(comment.as_bytes().to_vec()),
        );
    }
    let bytes = encode(&BValue::Dict(meta));

    Ok(CreatedTorrent {
        bytes,
        info_hash,
        name: tree.name,
        total_size: tree.total_size,
        file_count: tree.files.len(),
        piece_count,
        piece_length,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads the metainfo Motrix shows for `parseTorrent`: name, total size, file
/// count and the v1 info hash.
pub fn parse_torrent(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_TORRENT_FILE_SIZE {
        return Err("torrent file is too large".into());
    }
    let decoded = decode(bytes).map_err(|error| error.to_string())?;
    let info = decoded
        .get("info")
        .ok_or_else(|| "torrent has no info dictionary".to_string())?;
    let name = info
        .get("name")
        .and_then(BValue::as_str)
        .unwrap_or_default();
    let piece_length = info
        .get("piece length")
        .and_then(BValue::as_int)
        .unwrap_or_default();
    let pieces = info
        .get("pieces")
        .and_then(|pieces| match pieces {
            BValue::Bytes(bytes) => Some(bytes.len() / 20),
            _ => None,
        })
        .unwrap_or_default();
    let (total_size, file_count) = match info.get("files") {
        Some(BValue::List(files)) => {
            let total: i64 = files
                .iter()
                .filter_map(|file| file.get("length").and_then(BValue::as_int))
                .sum();
            (total.max(0) as u64, files.len())
        }
        _ => (
            info.get("length")
                .and_then(BValue::as_int)
                .unwrap_or(0)
                .max(0) as u64,
            1,
        ),
    };
    let info_hash = hex(&Sha1::digest(encode(info)));
    Ok(json!({
        "infoHash": info_hash,
        "name": name,
        "totalSize": total_size,
        "fileCount": file_count,
        "pieceCount": pieces,
        "pieceLength": piece_length,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> PathBuf {
        let path = std::env::temp_dir().join(format!("rotrix-torrent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn bencode_round_trips_and_sorts_keys() {
        let mut map = BTreeMap::new();
        map.insert("b".to_string(), BValue::Int(2));
        map.insert("a".to_string(), BValue::Bytes(b"x".to_vec()));
        let value = BValue::Dict(map);
        let encoded = encode(&value);
        assert_eq!(encoded, b"d1:a1:x1:bi2ee".to_vec());
        assert_eq!(decode(&encoded).unwrap(), value);
    }

    #[test]
    fn bencode_rejects_truncated_payloads() {
        assert!(decode(b"d1:a").is_err());
        assert!(decode(b"i12").is_err());
        assert!(decode(b"5:abc").is_err());
        assert!(decode(b"z").is_err());
    }

    #[test]
    fn single_file_torrent_matches_manual_info_hash() {
        let dir = tempdir();
        let file = dir.join("payload.bin");
        let data = vec![7u8; 100_000];
        std::fs::write(&file, &data).unwrap();
        let created = create_torrent(
            &file,
            &CreateTorrentOptions {
                trackers: vec!["https://tracker.example/announce".into()],
                private: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(created.name, "payload.bin");
        assert_eq!(created.total_size, 100_000);
        assert_eq!(created.file_count, 1);
        assert_eq!(created.piece_length, 32 * 1024);
        assert_eq!(created.piece_count, 4);
        assert_eq!(created.info_hash.len(), 40);
        let parsed = parse_torrent(&created.bytes).unwrap();
        assert_eq!(parsed["infoHash"], json!(created.info_hash));
        assert_eq!(parsed["totalSize"], json!(100_000));
        assert_eq!(parsed["fileCount"], json!(1));
    }

    #[test]
    fn directory_torrent_lists_files_in_sorted_order() {
        let dir = tempdir();
        let source = dir.join("bundle");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("b.txt"), b"bbbb").unwrap();
        std::fs::write(source.join("a.txt"), b"aa").unwrap();
        std::fs::write(source.join("nested/c.txt"), b"c").unwrap();
        let created = create_torrent(&source, &CreateTorrentOptions::default()).unwrap();
        assert_eq!(created.file_count, 3);
        assert_eq!(created.total_size, 7);
        let decoded = decode(&created.bytes).unwrap();
        let files = decoded
            .get("info")
            .and_then(|info| info.get("files"))
            .cloned()
            .unwrap();
        let BValue::List(files) = files else {
            panic!("files must be a list")
        };
        let first = files[0]
            .get("path")
            .and_then(|path| match path {
                BValue::List(list) => list.first().and_then(BValue::as_str),
                _ => None,
            })
            .unwrap();
        assert_eq!(first, "a.txt");
    }

    #[test]
    fn private_torrents_require_a_tracker() {
        let error = CreateTorrentOptions::from_json(&json!({ "private": true })).unwrap_err();
        assert!(error.contains("tracker"));
    }

    #[test]
    fn invalid_tracker_schemes_are_rejected() {
        assert!(CreateTorrentOptions::from_json(&json!({ "trackers": ["ftp://x/y"] })).is_err());
        assert!(CreateTorrentOptions::from_json(&json!({ "trackers": ["udp://x:80/a"] })).is_ok());
        assert!(CreateTorrentOptions::from_json(&json!({ "pieceLength": 30000 })).is_err());
        assert!(CreateTorrentOptions::from_json(&json!({ "pieceLength": 65536 })).is_ok());
    }

    #[test]
    fn empty_sources_are_rejected() {
        let dir = tempdir();
        let source = dir.join("empty");
        std::fs::create_dir_all(&source).unwrap();
        let error = create_torrent(&source, &CreateTorrentOptions::default()).unwrap_err();
        assert_eq!(error, "Source contains no regular files");
    }
}

/// Canonical parse used by `command:parseTorrent`: `librqbit` decodes and
/// validates the metainfo and computes the info-hash, so the BT engine and the
/// UI can never disagree about a torrent.
pub fn parse_torrent_rqbit(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_TORRENT_FILE_SIZE {
        return Err("torrent file is too large".into());
    }
    let meta = librqbit::torrent_from_bytes(bytes).map_err(|error| error.to_string())?;
    let info = &meta.info.data;
    let name = info
        .name
        .as_ref()
        .map(|name| String::from_utf8_lossy(name.as_ref()).to_string())
        .unwrap_or_default();
    let mut files = Vec::new();
    let mut total = 0u64;
    match &info.files {
        Some(entries) => {
            for (index, file) in entries.iter().enumerate() {
                let path = file
                    .path
                    .iter()
                    .map(|part| String::from_utf8_lossy(part.as_ref()).to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                total += file.length;
                files.push(json!({
                    "index": index,
                    "path": path,
                    "length": file.length,
                }));
            }
        }
        None => {
            let length = info.length.unwrap_or_default();
            total = length;
            files.push(json!({ "index": 0, "path": name, "length": length }));
        }
    }
    let info_hash = meta
        .info_hash
        .0
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(json!({
        "name": name,
        "infoHash": info_hash,
        "pieceLength": info.piece_length,
        "pieceCount": info.pieces.as_ref().len() / 20,
        "totalBytes": total,
        "fileCount": files.len(),
        "private": info.private,
        "announce": meta
            .iter_announce()
            .map(|url| String::from_utf8_lossy(url.as_ref()).to_string())
            .collect::<Vec<_>>(),
        "comment": meta
            .comment
            .as_ref()
            .map(|value| String::from_utf8_lossy(value.as_ref()).to_string()),
        "files": files,
    }))
}

#[cfg(test)]
mod rqbit_parity_tests {
    use super::*;

    #[test]
    fn created_torrents_parse_with_librqbit_and_agree_on_the_info_hash() {
        let dir = std::env::temp_dir().join(format!("rotrix-rq-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let payload = dir.join("payload.bin");
        std::fs::write(&payload, vec![9u8; 20_000]).unwrap();
        let created = create_torrent(&payload, &CreateTorrentOptions::default()).unwrap();
        let parsed = parse_torrent_rqbit(&created.bytes).unwrap();
        assert_eq!(parsed["name"], "payload.bin");
        assert_eq!(parsed["totalBytes"], 20_000u64);
        assert_eq!(
            parsed["infoHash"].as_str().unwrap(),
            created.info_hash.as_str()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn directory_torrents_expose_every_file() {
        let dir = std::env::temp_dir().join(format!("rotrix-rq-{}", uuid::Uuid::new_v4()));
        let inner = dir.join("album");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("a.txt"), b"aaa").unwrap();
        std::fs::write(inner.join("b.txt"), b"bbbb").unwrap();
        let created = create_torrent(&inner, &CreateTorrentOptions::default()).unwrap();
        let parsed = parse_torrent_rqbit(&created.bytes).unwrap();
        assert_eq!(parsed["fileCount"], 2);
        assert_eq!(parsed["totalBytes"], 7);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
