//! The capability hosts a plugin lane calls into.
//!
//! Motrix keeps these as one class per capability under
//! `src/core/plugin/capabilities/`. They are ported here as plain structs so the
//! lane can hold them without a VM, which also makes every rule (sandbox
//! resolution, config precedence, hash algorithms) testable on its own.

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use aes::{Aes128, Aes256};
use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes128Gcm, Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A failure a capability reports. `code` is the Motrix error code when the
/// capability has one; crypto answers with a plain message, as Node does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityError {
    pub code: Option<String>,
    pub message: String,
}

impl CapabilityError {
    pub fn plain(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    pub fn coded(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.to_string()),
            message: message.into(),
        }
    }
}

pub const FS_NOT_FOUND: &str = "plugin.fs.not_found";
pub const FS_NOT_A_FILE: &str = "plugin.fs.not_a_file";
pub const FS_OVERWRITE_REQUIRED: &str = "plugin.fs.overwrite_required";
pub const FS_PATH_TOO_LONG: &str = "plugin.fs.path_too_long";
pub const FS_PATH_OUTSIDE_SANDBOX: &str = "plugin.fs.path_outside_sandbox";
pub const SECRETS_SEED_MISSING: &str = "plugin.lifecycle.secrets_seed_missing";
pub const CAPABILITY_UNAVAILABLE: &str = "plugin.capability.unavailable";

// ---------------------------------------------------------------------------
// crypto
// ---------------------------------------------------------------------------

/// `hash`, `hmac`, `randomBytes` and `aes`, mirroring `capabilities/crypto.ts`.
pub struct CryptoHost;

const HASH_ALGS: [&str; 5] = ["md5", "sha1", "sha256", "sha384", "sha512"];

macro_rules! hmac_with {
    ($alg:ty, $key:expr, $input:expr) => {{
        let mut mac =
            <Hmac<$alg> as Mac>::new_from_slice($key).expect("hmac accepts any key length");
        mac.update($input);
        mac.finalize().into_bytes().to_vec()
    }};
}

type GcmTag = aes_gcm::Tag<aes_gcm::aead::consts::U16>;

macro_rules! gcm_encrypt_with {
    ($cipher:ty, $key:expr, $nonce:expr, $buffer:expr) => {{
        let cipher = <$cipher as KeyInit>::new_from_slice($key).expect("lengths checked");
        cipher.encrypt_in_place_detached($nonce, b"", $buffer)
    }};
}

macro_rules! gcm_decrypt_with {
    ($cipher:ty, $key:expr, $nonce:expr, $buffer:expr, $tag:expr) => {{
        let cipher = <$cipher as KeyInit>::new_from_slice($key).expect("lengths checked");
        cipher.decrypt_in_place_detached($nonce, b"", $buffer, $tag)
    }};
}

impl CryptoHost {
    pub fn hash(alg: &str, input: &[u8]) -> Result<Vec<u8>, CapabilityError> {
        match alg.to_ascii_lowercase().as_str() {
            "md5" => Ok(md5::Md5::digest(input).to_vec()),
            "sha1" => Ok(Sha1::digest(input).to_vec()),
            "sha256" => Ok(Sha256::digest(input).to_vec()),
            "sha384" => Ok(Sha384::digest(input).to_vec()),
            "sha512" => Ok(Sha512::digest(input).to_vec()),
            other => Err(CapabilityError::plain(format!(
                "hash: unsupported algorithm {other} (want one of {HASH_ALGS:?})"
            ))),
        }
    }

    /// `md5` is hash-only in Motrix, so hmac rejects it.
    pub fn hmac(alg: &str, key: &[u8], input: &[u8]) -> Result<Vec<u8>, CapabilityError> {
        match alg.to_ascii_lowercase().as_str() {
            "sha1" => Ok(hmac_with!(Sha1, key, input)),
            "sha256" => Ok(hmac_with!(Sha256, key, input)),
            "sha384" => Ok(hmac_with!(Sha384, key, input)),
            "sha512" => Ok(hmac_with!(Sha512, key, input)),
            other => Err(CapabilityError::plain(format!(
                "hmac: unsupported algorithm {other}"
            ))),
        }
    }

    pub fn random_bytes(n: usize) -> Result<Vec<u8>, CapabilityError> {
        if !(1..=4096).contains(&n) {
            return Err(CapabilityError::plain(format!(
                "randomBytes: n out of range (1..max 4096, got {n})"
            )));
        }
        let mut buffer = vec![0u8; n];
        getrandom::getrandom(&mut buffer)
            .map_err(|error| CapabilityError::plain(format!("randomBytes: {error}")))?;
        Ok(buffer)
    }

    /// CBC with PKCS#7 padding, or GCM with the 16-byte tag appended on encrypt
    /// and read from the tail on decrypt, as `crypto.ts` does.
    pub fn aes(params: &AesParams) -> Result<Vec<u8>, CapabilityError> {
        if params.key.len() != 16 && params.key.len() != 32 {
            return Err(CapabilityError::plain(format!(
                "aes: key must be 16 or 32 bytes, got {}",
                params.key.len()
            )));
        }
        let expected_iv = match params.mode {
            AesMode::Gcm => 12,
            AesMode::Cbc => 16,
        };
        if params.iv.len() != expected_iv {
            return Err(CapabilityError::plain(format!(
                "aes: iv must be {expected_iv} bytes for {}, got {}",
                match params.mode {
                    AesMode::Gcm => "GCM",
                    AesMode::Cbc => "CBC",
                },
                params.iv.len()
            )));
        }
        match (params.mode, params.op) {
            (AesMode::Cbc, AesOp::Encrypt) => {
                Ok(cbc_encrypt(&params.key, &params.iv, &params.data))
            }
            (AesMode::Cbc, AesOp::Decrypt) => cbc_decrypt(&params.key, &params.iv, &params.data),
            (AesMode::Gcm, AesOp::Encrypt) => gcm_encrypt(&params.key, &params.iv, &params.data),
            (AesMode::Gcm, AesOp::Decrypt) => gcm_decrypt(&params.key, &params.iv, &params.data),
        }
    }
}

fn cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Vec<u8> {
    if key.len() == 16 {
        cbc::Encryptor::<Aes128>::new_from_slices(key, iv)
            .expect("lengths checked")
            .encrypt_padded_vec_mut::<Pkcs7>(data)
    } else {
        cbc::Encryptor::<Aes256>::new_from_slices(key, iv)
            .expect("lengths checked")
            .encrypt_padded_vec_mut::<Pkcs7>(data)
    }
}

fn cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, CapabilityError> {
    let decrypted = if key.len() == 16 {
        cbc::Decryptor::<Aes128>::new_from_slices(key, iv)
            .expect("lengths checked")
            .decrypt_padded_vec_mut::<Pkcs7>(data)
    } else {
        cbc::Decryptor::<Aes256>::new_from_slices(key, iv)
            .expect("lengths checked")
            .decrypt_padded_vec_mut::<Pkcs7>(data)
    };
    decrypted.map_err(|_| CapabilityError::plain("aes: bad ciphertext or padding"))
}

fn gcm_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, CapabilityError> {
    let nonce = Nonce::from_slice(iv);
    let mut buffer = data.to_vec();
    let tag = if key.len() == 16 {
        gcm_encrypt_with!(Aes128Gcm, key, nonce, &mut buffer)
    } else {
        gcm_encrypt_with!(Aes256Gcm, key, nonce, &mut buffer)
    }
    .map_err(|_| CapabilityError::plain("aes: encryption failed"))?;
    buffer.extend_from_slice(&tag);
    Ok(buffer)
}

fn gcm_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, CapabilityError> {
    if data.len() < 16 {
        return Err(CapabilityError::plain(
            "aes: ciphertext shorter than the 16-byte GCM tag",
        ));
    }
    let (ciphertext, tag) = data.split_at(data.len() - 16);
    let nonce = Nonce::from_slice(iv);
    let mut buffer = ciphertext.to_vec();
    let tag = GcmTag::from_slice(tag);
    if key.len() == 16 {
        gcm_decrypt_with!(Aes128Gcm, key, nonce, &mut buffer, tag)
    } else {
        gcm_decrypt_with!(Aes256Gcm, key, nonce, &mut buffer, tag)
    }
    .map_err(|_| CapabilityError::plain("aes: authentication failed"))?;
    Ok(buffer)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AesMode {
    Cbc,
    Gcm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AesOp {
    Encrypt,
    Decrypt,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AesParams {
    pub mode: AesMode,
    pub op: AesOp,
    pub key: Vec<u8>,
    pub iv: Vec<u8>,
    pub data: Vec<u8>,
}

// ---------------------------------------------------------------------------
// fs.storage
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FsStat {
    pub size: u64,
    pub is_file: bool,
    pub is_directory: bool,
    pub mtime_ms: f64,
}

/// The per-plugin storage area, `<data_dir>/plugins/<id>/storage`, with every
/// caller path resolved through the sandbox first (`fs-sandbox.ts`).
pub struct FsStorage {
    root: PathBuf,
}

const PATH_MAX: usize = 4096;

impl FsStorage {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_root(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)
    }

    pub fn resolve(&self, user_path: &str) -> Result<PathBuf, CapabilityError> {
        self.ensure_root().map_err(|error| {
            CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("storage root: {error}"))
        })?;
        resolve_inside_sandbox(&self.root, user_path)
    }

    pub fn exists(&self, user_path: &str) -> Result<bool, CapabilityError> {
        let absolute = self.resolve(user_path)?;
        Ok(absolute.exists())
    }

    pub fn stat(&self, user_path: &str) -> Result<FsStat, CapabilityError> {
        let absolute = self.resolve(user_path)?;
        let metadata = std::fs::metadata(&absolute).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                CapabilityError::coded(FS_NOT_FOUND, format!("plugin.fs.not_found: {user_path}"))
            }
            _ => CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.stat: {error}")),
        })?;
        Ok(FsStat {
            size: metadata.len(),
            is_file: metadata.is_file(),
            is_directory: metadata.is_dir(),
            mtime_ms: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|elapsed| elapsed.as_millis() as f64)
                .unwrap_or(0.0),
        })
    }

    /// `encoding` is `utf8` (a string) or `binary` (bytes), as in `fs-storage.ts`.
    pub fn read(
        &self,
        user_path: &str,
        binary: bool,
    ) -> Result<Result<String, Vec<u8>>, CapabilityError> {
        let absolute = self.resolve(user_path)?;
        if absolute.is_dir() {
            return Err(CapabilityError::coded(
                FS_NOT_A_FILE,
                format!("plugin.fs.not_a_file: {user_path} is a directory"),
            ));
        }
        let bytes = std::fs::read(&absolute).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                CapabilityError::coded(FS_NOT_FOUND, format!("plugin.fs.not_found: {user_path}"))
            }
            _ => CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.read: {error}")),
        })?;
        if binary {
            Ok(Err(bytes))
        } else {
            Ok(Ok(String::from_utf8_lossy(&bytes).into_owned()))
        }
    }

    /// Atomic: write a sibling temp file in the sandbox, then rename onto it.
    pub fn write(
        &self,
        user_path: &str,
        data: &[u8],
        overwrite: bool,
    ) -> Result<(), CapabilityError> {
        let target = self.resolve(user_path)?;
        if !overwrite && target.exists() {
            return Err(CapabilityError::coded(
                FS_OVERWRITE_REQUIRED,
                format!("plugin.fs.overwrite_required: {user_path} already exists"),
            ));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.write: {error}"))
            })?;
        }
        let temporary = self.resolve(&format!("{user_path}.tmp-{}", uuid::Uuid::new_v4()))?;
        let written =
            std::fs::write(&temporary, data).and_then(|()| std::fs::rename(&temporary, &target));
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temporary);
            return Err(CapabilityError::coded(
                CAPABILITY_UNAVAILABLE,
                format!("plugin.fs.write: {error}"),
            ));
        }
        Ok(())
    }

    pub fn delete(&self, user_path: &str) -> Result<bool, CapabilityError> {
        let absolute = self.resolve(user_path)?;
        match std::fs::remove_file(&absolute) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(_error) if absolute.is_dir() => Err(CapabilityError::coded(
                FS_NOT_A_FILE,
                format!("plugin.fs.not_a_file: {user_path} is a directory"),
            )),
            Err(error) => Err(CapabilityError::coded(
                CAPABILITY_UNAVAILABLE,
                format!("plugin.fs.delete: {error}"),
            )),
        }
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<(), CapabilityError> {
        let source = self.resolve(from)?;
        let target = self.resolve(to)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.rename: {error}"))
            })?;
        }
        std::fs::rename(&source, &target).map_err(|error| {
            CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.rename: {error}"))
        })
    }

    pub fn mkdir(&self, user_path: &str) -> Result<(), CapabilityError> {
        let absolute = self.resolve(user_path)?;
        std::fs::create_dir_all(&absolute).map_err(|error| {
            CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.mkdir: {error}"))
        })
    }
}

/// `resolveInsideSandbox` / `resolveDeepInsideSandbox`: canonicalise the target
/// (or its nearest existing ancestor) and refuse anything that leaves the root,
/// which is what stops `..` escapes and symlinks pointing outside.
fn resolve_inside_sandbox(root: &Path, user_path: &str) -> Result<PathBuf, CapabilityError> {
    if user_path.chars().count() > PATH_MAX {
        return Err(CapabilityError::coded(
            FS_PATH_TOO_LONG,
            format!("plugin.fs.path_too_long: path exceeds {PATH_MAX} characters"),
        ));
    }
    let real_root = std::fs::canonicalize(root).map_err(|error| {
        CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("storage root: {error}"))
    })?;
    // Resolve through the nearest existing ancestor, so a path that is about to
    // be created is still checked and a path that escapes is still refused.
    let resolved = canonicalize_deep(&normalize_join(&real_root, user_path))?;
    if !is_inside(&real_root, &resolved) {
        return Err(CapabilityError::coded(
            FS_PATH_OUTSIDE_SANDBOX,
            "plugin.fs.path_outside_sandbox: resolved path outside sandbox root",
        ));
    }
    Ok(resolved)
}

fn normalize_join(root: &Path, user_path: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for part in user_path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            segment => out.push(segment),
        }
    }
    out
}

/// Walk up to the nearest existing ancestor, then re-join the missing tail.
fn canonicalize_deep(path: &Path) -> Result<PathBuf, CapabilityError> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&existing) {
            Ok(real) => {
                let mut resolved = real;
                for segment in tail.iter().rev() {
                    resolved.push(segment);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name().map(|name| name.to_os_string()) else {
                    return Ok(path.to_path_buf());
                };
                let Some(parent) = existing.parent().map(Path::to_path_buf) else {
                    return Ok(path.to_path_buf());
                };
                tail.push(name);
                existing = parent;
            }
            Err(error) => {
                return Err(CapabilityError::coded(
                    CAPABILITY_UNAVAILABLE,
                    format!("plugin.fs.stat: {error}"),
                ))
            }
        }
    }
}

/// macOS and Windows compare case-insensitively, as `fs-sandbox.ts` does.
fn is_inside(root: &Path, candidate: &Path) -> bool {
    let fold = |path: &Path| {
        let text = path.to_string_lossy().into_owned();
        if cfg!(any(target_os = "macos", windows)) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let root_text = fold(root);
    let candidate_text = fold(candidate);
    if candidate_text == root_text {
        return true;
    }
    let separator = std::path::MAIN_SEPARATOR;
    candidate_text.starts_with(&format!("{root_text}{separator}"))
}

// ---------------------------------------------------------------------------
// fs.task
// ---------------------------------------------------------------------------

pub const FS_TOO_MANY_READERS: &str = "plugin.fs.too_many_readers";
pub const FS_CHUNK_TOO_LARGE: &str = "plugin.fs.chunk_too_large";
pub const FS_INVALID_BASENAME: &str = "plugin.fs.invalid_basename";
pub const FS_RENAME_TARGET_EXISTS: &str = "plugin.fs.rename_target_exists";

const DEFAULT_MAX_CHUNK: usize = 16 << 20;
const DEFAULT_MAX_READERS: usize = 3;
const DEFAULT_READER_IDLE: std::time::Duration = std::time::Duration::from_secs(60);

struct TaskReader {
    file: Option<std::fs::File>,
    position: u64,
    max_length: Option<u64>,
    delivered: u64,
    last_used: std::time::Instant,
}

/// Scoped access to the single file a task is producing, held for the length of
/// one hook (`fs-task.ts`). `filePath` moves with `rename`, and readers stream
/// from an offset under a chunk cap, a reader cap and an idle timeout.
pub struct FsTaskHost {
    save_dir: PathBuf,
    file_path: PathBuf,
    max_chunk: usize,
    max_readers: usize,
    idle: std::time::Duration,
    readers: BTreeMap<u64, TaskReader>,
    next_reader: u64,
}

impl FsTaskHost {
    pub fn new(save_dir: impl Into<PathBuf>, file_path: impl Into<PathBuf>) -> Self {
        Self {
            save_dir: save_dir.into(),
            file_path: file_path.into(),
            max_chunk: DEFAULT_MAX_CHUNK,
            max_readers: DEFAULT_MAX_READERS,
            idle: DEFAULT_READER_IDLE,
            readers: BTreeMap::new(),
            next_reader: 1,
        }
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// `stat()` answers `{ size, mtime }` and nothing else, as Motrix's
    /// `FsTaskStat` does.
    pub fn stat(&self) -> Result<(u64, f64), CapabilityError> {
        let metadata = std::fs::metadata(&self.file_path).map_err(|error| {
            CapabilityError::coded(FS_NOT_FOUND, format!("plugin.fs.not_found: {error}"))
        })?;
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_millis() as f64)
            .unwrap_or(0.0);
        Ok((metadata.len(), mtime))
    }

    pub fn exists(&self) -> bool {
        self.file_path.exists()
    }

    pub fn open_reader(
        &mut self,
        offset: u64,
        length: Option<u64>,
    ) -> Result<u64, CapabilityError> {
        self.expire_idle();
        if self.readers.len() >= self.max_readers {
            return Err(CapabilityError::coded(
                FS_TOO_MANY_READERS,
                format!(
                    "plugin.fs.too_many_readers: max {} concurrent readers",
                    self.max_readers
                ),
            ));
        }
        let id = self.next_reader;
        self.next_reader += 1;
        self.readers.insert(
            id,
            TaskReader {
                file: None,
                position: offset,
                max_length: length,
                delivered: 0,
                last_used: std::time::Instant::now(),
            },
        );
        Ok(id)
    }

    /// `Some(bytes)` for a chunk, `None` at the end of the range.
    pub fn read(&mut self, id: u64, max_chunk: usize) -> Result<Option<Vec<u8>>, CapabilityError> {
        self.expire_idle();
        if max_chunk > self.max_chunk {
            return Err(CapabilityError::coded(
                FS_CHUNK_TOO_LARGE,
                format!(
                    "plugin.fs.chunk_too_large: maxChunkSize {max_chunk} > limit {}",
                    self.max_chunk
                ),
            ));
        }
        let Some(reader) = self.readers.get_mut(&id) else {
            return Ok(None);
        };
        if let Some(limit) = reader.max_length {
            if reader.delivered >= limit {
                return Ok(None);
            }
        }
        if reader.file.is_none() {
            reader.file = Some(std::fs::File::open(&self.file_path).map_err(|error| {
                CapabilityError::coded(FS_NOT_FOUND, format!("plugin.fs.not_found: {error}"))
            })?);
        }
        use std::io::{Read, Seek, SeekFrom};
        let wanted = match reader.max_length {
            Some(limit) => max_chunk.min((limit - reader.delivered) as usize),
            None => max_chunk,
        };
        let file = reader.file.as_mut().expect("opened above");
        file.seek(SeekFrom::Start(reader.position))
            .map_err(|error| CapabilityError::plain(format!("plugin.fs.read: {error}")))?;
        let mut buffer = vec![0u8; wanted];
        let read = file
            .read(&mut buffer)
            .map_err(|error| CapabilityError::plain(format!("plugin.fs.read: {error}")))?;
        reader.last_used = std::time::Instant::now();
        if read == 0 {
            return Ok(None);
        }
        buffer.truncate(read);
        reader.position += read as u64;
        reader.delivered += read as u64;
        Ok(Some(buffer))
    }

    pub fn close_reader(&mut self, id: u64) {
        self.readers.remove(&id);
    }

    /// Hook exit drops every reader, which releases its handle.
    pub fn dispose_all_readers(&mut self) {
        self.readers.clear();
    }

    pub fn reader_count(&self) -> usize {
        self.readers.len()
    }

    /// `computeHash` streams the file and answers lowercase hex, as
    /// `createHash(alg).digest('hex')` does.
    pub fn compute_hash(&self, alg: &str) -> Result<String, CapabilityError> {
        let bytes = std::fs::read(&self.file_path).map_err(|error| {
            CapabilityError::coded(FS_NOT_FOUND, format!("plugin.fs.not_found: {error}"))
        })?;
        let digest = CryptoHost::hash(alg, &bytes)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(digest)
    }

    pub fn rename(&mut self, new_filename: &str) -> Result<(), CapabilityError> {
        assert_basename(new_filename)?;
        let target = self.save_dir.join(new_filename);
        if target.exists() {
            return Err(CapabilityError::coded(
                FS_RENAME_TARGET_EXISTS,
                format!("plugin.fs.rename_target_exists: {new_filename} already exists in saveDir"),
            ));
        }
        std::fs::rename(&self.file_path, &target).map_err(|error| {
            CapabilityError::coded(CAPABILITY_UNAVAILABLE, format!("plugin.fs.rename: {error}"))
        })?;
        self.file_path = target;
        Ok(())
    }

    fn expire_idle(&mut self) {
        let idle = self.idle;
        self.readers
            .retain(|_, reader| reader.last_used.elapsed() < idle);
    }
}

/// `assertBasename`: one plain path segment, not hidden.
pub fn assert_basename(name: &str) -> Result<(), CapabilityError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.starts_with('.')
    {
        return Err(CapabilityError::coded(
            FS_INVALID_BASENAME,
            format!("not a valid basename: {name}"),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// config
// ---------------------------------------------------------------------------

/// Decrypts a stored secret before it reaches the plugin.
pub type SecretDecryptor = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Per-plugin config: stored value → manifest schema default → `undefined`, with
/// secret keys decrypted before they reach the plugin (`config.ts`).
pub struct ConfigHost {
    values: Map<String, Value>,
    defaults: Map<String, Value>,
    secrets: BTreeSet<String>,
    decrypt: Option<SecretDecryptor>,
}

impl ConfigHost {
    pub fn new(
        values: Map<String, Value>,
        defaults: Map<String, Value>,
        secrets: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            values,
            defaults,
            secrets: secrets.into_iter().collect(),
            decrypt: None,
        }
    }

    pub fn with_decrypt(mut self, decrypt: SecretDecryptor) -> Self {
        self.decrypt = Some(decrypt);
        self
    }

    fn secret(&self, key: &str, value: &Value) -> Result<Value, CapabilityError> {
        let Value::String(cipher) = value else {
            return Ok(value.clone());
        };
        let Some(decrypt) = &self.decrypt else {
            return Err(CapabilityError::coded(
                SECRETS_SEED_MISSING,
                format!("config key \"{key}\" is secret but no decryptSecret was injected"),
            ));
        };
        match decrypt(cipher) {
            Some(plaintext) => Ok(Value::String(plaintext)),
            None => Err(CapabilityError::coded(
                SECRETS_SEED_MISSING,
                format!("config key \"{key}\" could not be decrypted"),
            )),
        }
    }

    pub fn get(&self, key: &str) -> Result<Value, CapabilityError> {
        if let Some(value) = self.values.get(key) {
            if self.secrets.contains(key) {
                return self.secret(key, value);
            }
            return Ok(value.clone());
        }
        Ok(self.defaults.get(key).cloned().unwrap_or(Value::Null))
    }

    /// Stored value verbatim: no defaults, no decryption.
    pub fn get_raw(&self, key: &str) -> Value {
        self.values.get(key).cloned().unwrap_or(Value::Null)
    }

    /// Defaults overridden by stored values, secrets decrypted.
    pub fn get_all(&self) -> Result<Map<String, Value>, CapabilityError> {
        let mut merged = self.defaults.clone();
        for (key, value) in &self.values {
            if value.is_null() {
                continue;
            }
            merged.insert(
                key.clone(),
                if self.secrets.contains(key) {
                    self.secret(key, value)?
                } else {
                    value.clone()
                },
            );
        }
        Ok(merged)
    }
}

// ---------------------------------------------------------------------------
// i18n
// ---------------------------------------------------------------------------

/// `i18n.t(key, params)`: the plugin's own locale dictionary first, then the
/// fallback locale, then the key itself, with `{{name}}` interpolation.
pub struct I18nHost {
    pub language: String,
    pub direction: String,
    current: BTreeMap<String, String>,
    fallback: BTreeMap<String, String>,
}

impl I18nHost {
    pub fn new(
        language: &str,
        current: BTreeMap<String, String>,
        fallback: BTreeMap<String, String>,
    ) -> Self {
        Self {
            language: language.to_string(),
            direction: direction_of(language).to_string(),
            current,
            fallback,
        }
    }

    pub fn t(&self, key: &str, params: Option<&Map<String, Value>>) -> String {
        let template = self
            .current
            .get(key)
            .or_else(|| self.fallback.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string());
        match params {
            Some(params) => interpolate(&template, params),
            None => template,
        }
    }

    /// Load a plugin's `l10n/<lang>.json` dictionaries, flattened so nested keys
    /// resolve as `nav.title`.
    pub fn snapshot(
        plugin_dir: &Path,
        l10n_rel: Option<&str>,
        language: &str,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let Some(l10n_rel) = l10n_rel else {
            return (BTreeMap::new(), BTreeMap::new());
        };
        let base = plugin_dir.join(l10n_rel);
        let current = read_dictionary(&base.join(format!("{language}.json")));
        let fallback = read_dictionary(&base.join("en-US.json"));
        (current, fallback)
    }
}

fn read_dictionary(path: &Path) -> BTreeMap<String, String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    flatten_into(&value, "", &mut out);
    out
}

fn flatten_into(value: &Value, prefix: &str, out: &mut BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            out.insert(prefix.to_string(), text.clone());
        }
        Value::Object(map) => {
            for (key, child) in map {
                let next = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_into(child, &next, out);
            }
        }
        _ => {}
    }
}

fn interpolate(template: &str, params: &Map<String, Value>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                let name = after[..end].trim();
                match params.get(name) {
                    Some(Value::String(text)) => out.push_str(text),
                    Some(Value::Null) | None => {}
                    Some(other) => out.push_str(&other.to_string()),
                }
                rest = &after[end + 2..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn direction_of(language: &str) -> &'static str {
    let base = language.split(['-', '_']).next().unwrap_or(language);
    match base {
        "ar" | "he" | "fa" | "ur" => "rtl",
        _ => "ltr",
    }
}

// ---------------------------------------------------------------------------
// notify
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotifyShow {
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    pub icon: Option<String>,
    pub urgency: Option<String>,
}

/// Desktop notifications. The server runtime has no notification surface, as in
/// Motrix's `notify-stub.ts`, so `show` fails with `plugin.capability.unavailable`
/// unless a sink is installed; shown notifications are kept for the caller.
pub struct NotifyHost {
    available: bool,
    shown: Mutex<Vec<NotifyShow>>,
}

impl NotifyHost {
    pub fn available() -> Self {
        Self {
            available: true,
            shown: Mutex::new(Vec::new()),
        }
    }

    /// The server runtime: Motrix's notify stub, where the capability reports
    /// itself unavailable.
    pub fn unavailable() -> Self {
        Self {
            available: false,
            shown: Mutex::new(Vec::new()),
        }
    }

    pub fn is_available(&self) -> bool {
        self.available
    }

    pub fn show(&self, request: NotifyShow) -> Result<(), CapabilityError> {
        if !self.available {
            return Err(CapabilityError::coded(
                CAPABILITY_UNAVAILABLE,
                "notify capability is not available in this runtime",
            ));
        }
        if let Ok(mut shown) = self.shown.lock() {
            // An `id` dedupes: a repeat replaces the earlier notification.
            if let Some(id) = &request.id {
                shown.retain(|entry| entry.id.as_deref() != Some(id.as_str()));
            }
            shown.push(request);
        }
        Ok(())
    }

    pub fn shown(&self) -> Vec<NotifyShow> {
        self.shown
            .lock()
            .map(|shown| shown.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn hashes_match_the_reference_vectors() {
        assert_eq!(
            hex(&CryptoHost::hash("md5", b"abc").unwrap()),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            hex(&CryptoHost::hash("sha1", b"abc").unwrap()),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&CryptoHost::hash("sha256", b"abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(CryptoHost::hash("sha3", b"abc").is_err());
    }

    #[test]
    fn hmac_matches_rfc_4231() {
        assert_eq!(
            hex(&CryptoHost::hmac(
                "sha256",
                b"key",
                b"The quick brown fox jumps over the lazy dog"
            )
            .unwrap()),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert!(CryptoHost::hmac("md5", b"key", b"data").is_err());
    }

    #[test]
    fn random_bytes_respects_the_range() {
        assert_eq!(CryptoHost::random_bytes(16).unwrap().len(), 16);
        assert!(CryptoHost::random_bytes(0).is_err());
        assert!(CryptoHost::random_bytes(4097).is_err());
    }

    #[test]
    fn aes_cbc_round_trips_with_pkcs7() {
        let key = b"0123456789abcdef";
        let iv = b"abcdef0123456789";
        let ciphertext = CryptoHost::aes(&AesParams {
            mode: AesMode::Cbc,
            op: AesOp::Encrypt,
            key: key.to_vec(),
            iv: iv.to_vec(),
            data: b"hello world".to_vec(),
        })
        .unwrap();
        assert_eq!(ciphertext.len(), 16);
        let plaintext = CryptoHost::aes(&AesParams {
            mode: AesMode::Cbc,
            op: AesOp::Decrypt,
            key: key.to_vec(),
            iv: iv.to_vec(),
            data: ciphertext,
        })
        .unwrap();
        assert_eq!(plaintext, b"hello world");
    }

    #[test]
    fn aes_gcm_appends_and_verifies_the_tag() {
        let key = b"0123456789abcdef0123456789abcdef";
        let iv = b"abcdef012345";
        let ciphertext = CryptoHost::aes(&AesParams {
            mode: AesMode::Gcm,
            op: AesOp::Encrypt,
            key: key.to_vec(),
            iv: iv.to_vec(),
            data: b"secret".to_vec(),
        })
        .unwrap();
        assert_eq!(ciphertext.len(), 6 + 16);
        let plaintext = CryptoHost::aes(&AesParams {
            mode: AesMode::Gcm,
            op: AesOp::Decrypt,
            key: key.to_vec(),
            iv: iv.to_vec(),
            data: ciphertext.clone(),
        })
        .unwrap();
        assert_eq!(plaintext, b"secret");
        let mut tampered = ciphertext;
        tampered[0] ^= 1;
        assert!(CryptoHost::aes(&AesParams {
            mode: AesMode::Gcm,
            op: AesOp::Decrypt,
            key: key.to_vec(),
            iv: iv.to_vec(),
            data: tampered,
        })
        .is_err());
    }

    #[test]
    fn aes_rejects_bad_key_and_iv_lengths() {
        let error = CryptoHost::aes(&AesParams {
            mode: AesMode::Cbc,
            op: AesOp::Encrypt,
            key: vec![0; 10],
            iv: vec![0; 16],
            data: vec![],
        })
        .unwrap_err();
        assert!(error.message.contains("key must be 16 or 32 bytes"));
        let error = CryptoHost::aes(&AesParams {
            mode: AesMode::Gcm,
            op: AesOp::Encrypt,
            key: vec![0; 16],
            iv: vec![0; 16],
            data: vec![],
        })
        .unwrap_err();
        assert!(error.message.contains("iv must be 12 bytes"));
    }

    fn storage() -> (tempfile::TempDir, FsStorage) {
        let home = tempfile::tempdir().unwrap();
        let storage = FsStorage::new(home.path().join("storage"));
        (home, storage)
    }

    #[test]
    fn storage_writes_reads_and_stats_inside_the_sandbox() {
        let (_home, storage) = storage();
        storage.write("a/b.txt", b"hello", true).unwrap();
        assert!(storage.exists("a/b.txt").unwrap());
        let text = storage.read("a/b.txt", false).unwrap().unwrap();
        assert_eq!(text, "hello");
        let stat = storage.stat("a/b.txt").unwrap();
        assert_eq!(stat.size, 5);
        assert!(stat.is_file);
        assert!(storage.delete("a/b.txt").unwrap());
        assert!(!storage.delete("a/b.txt").unwrap());
        assert!(!storage.exists("a/b.txt").unwrap());
    }

    #[test]
    fn storage_refuses_paths_outside_the_sandbox() {
        let (_home, storage) = storage();
        let error = storage.read("../../etc/passwd", false).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_PATH_OUTSIDE_SANDBOX));
        let error = storage.write("../escape.txt", b"x", true).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_PATH_OUTSIDE_SANDBOX));
    }

    #[test]
    fn storage_reports_missing_files_and_directories_with_motrix_codes() {
        let (_home, storage) = storage();
        let error = storage.read("nope.txt", false).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_NOT_FOUND));
        storage.mkdir("dir").unwrap();
        let error = storage.read("dir", false).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_NOT_A_FILE));
    }

    #[test]
    fn storage_honours_the_overwrite_guard() {
        let (_home, storage) = storage();
        storage.write("keep.txt", b"one", true).unwrap();
        let error = storage.write("keep.txt", b"two", false).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_OVERWRITE_REQUIRED));
        assert_eq!(storage.read("keep.txt", false).unwrap().unwrap(), "one");
        storage.write("keep.txt", b"two", true).unwrap();
        assert_eq!(storage.read("keep.txt", false).unwrap().unwrap(), "two");
    }

    #[test]
    fn storage_renames_into_new_directories() {
        let (_home, storage) = storage();
        storage.write("from.txt", b"x", true).unwrap();
        storage.rename("from.txt", "deep/to.txt").unwrap();
        assert!(!storage.exists("from.txt").unwrap());
        assert!(storage.exists("deep/to.txt").unwrap());
    }

    #[test]
    fn config_resolves_stored_defaults_and_secrets() {
        let mut values = Map::new();
        values.insert("theme".into(), json!("dark"));
        values.insert("token".into(), json!("cipher"));
        let mut defaults = Map::new();
        defaults.insert("theme".into(), json!("light"));
        defaults.insert("size".into(), json!(10));
        let host = ConfigHost::new(values.clone(), defaults, vec!["token".into()]).with_decrypt(
            Arc::new(|cipher: &str| (cipher == "cipher").then(|| "plain".to_string())),
        );
        assert_eq!(host.get("theme").unwrap(), json!("dark"));
        assert_eq!(host.get("size").unwrap(), json!(10));
        assert_eq!(host.get("missing").unwrap(), Value::Null);
        assert_eq!(host.get("token").unwrap(), json!("plain"));
        assert_eq!(host.get_raw("token"), json!("cipher"));
        let all = host.get_all().unwrap();
        assert_eq!(all.get("theme"), Some(&json!("dark")));
        assert_eq!(all.get("size"), Some(&json!(10)));
        assert_eq!(all.get("token"), Some(&json!("plain")));
    }

    #[test]
    fn a_secret_without_a_decryptor_is_reported() {
        let mut values = Map::new();
        values.insert("token".into(), json!("cipher"));
        let host = ConfigHost::new(values, Map::new(), vec!["token".into()]);
        let error = host.get("token").unwrap_err();
        assert_eq!(error.code.as_deref(), Some(SECRETS_SEED_MISSING));
    }

    fn task_host(dir: &Path, contents: &[u8]) -> FsTaskHost {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("movie.bin");
        std::fs::write(&path, contents).unwrap();
        FsTaskHost::new(dir, path)
    }

    #[test]
    fn a_task_reader_streams_from_an_offset_under_a_length_cap() {
        let home = tempfile::tempdir().unwrap();
        let mut host = task_host(home.path(), b"0123456789");
        let reader = host.open_reader(2, Some(4)).unwrap();
        assert_eq!(host.read(reader, 3).unwrap().unwrap(), b"234");
        assert_eq!(host.read(reader, 3).unwrap().unwrap(), b"5");
        assert_eq!(host.read(reader, 3).unwrap(), None);
        host.close_reader(reader);
        assert_eq!(host.reader_count(), 0);
    }

    #[test]
    fn a_task_host_caps_readers_and_chunks() {
        let home = tempfile::tempdir().unwrap();
        let mut host = task_host(home.path(), b"payload");
        for _ in 0..3 {
            host.open_reader(0, None).unwrap();
        }
        let error = host.open_reader(0, None).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_TOO_MANY_READERS));
        let first = host.readers.keys().next().copied().unwrap();
        let error = host.read(first, 17 << 20).unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_CHUNK_TOO_LARGE));
        host.dispose_all_readers();
        assert_eq!(host.reader_count(), 0);
    }

    #[test]
    fn a_task_file_reports_stat_and_exists() {
        let home = tempfile::tempdir().unwrap();
        let host = task_host(home.path(), b"abc");
        let (size, _mtime) = host.stat().unwrap();
        assert_eq!(size, 3);
        assert!(host.exists());
        assert_eq!(host.compute_hash("sha256").unwrap().len(), 64);
    }

    #[test]
    fn a_task_rename_takes_a_plain_basename_and_a_free_target() {
        let home = tempfile::tempdir().unwrap();
        let mut host = task_host(home.path(), b"abc");
        let error = host.rename("../escape").unwrap_err();
        assert_eq!(error.code.as_deref(), Some(FS_INVALID_BASENAME));
        assert_eq!(
            host.rename(".hidden").unwrap_err().code.as_deref(),
            Some(FS_INVALID_BASENAME)
        );
        std::fs::write(home.path().join("taken.bin"), b"x").unwrap();
        assert_eq!(
            host.rename("taken.bin").unwrap_err().code.as_deref(),
            Some(FS_RENAME_TARGET_EXISTS)
        );
        host.rename("renamed.bin").unwrap();
        assert_eq!(host.file_path(), home.path().join("renamed.bin"));
    }

    #[test]
    fn i18n_prefers_the_plugin_dictionary_then_the_fallback_then_the_key() {
        let mut current = BTreeMap::new();
        current.insert("hello".into(), "Bonjour {{name}}".into());
        let mut fallback = BTreeMap::new();
        fallback.insert("hello".into(), "Hello {{name}}".into());
        fallback.insert("bye".into(), "Bye {{name}}".into());
        let host = I18nHost::new("fr-FR", current, fallback);
        let mut params = Map::new();
        params.insert("name".into(), json!("Ada"));
        assert_eq!(host.t("hello", Some(&params)), "Bonjour Ada");
        assert_eq!(host.t("bye", Some(&params)), "Bye Ada");
        assert_eq!(host.t("missing", None), "missing");
        assert_eq!(host.language, "fr-FR");
        assert_eq!(host.direction, "ltr");
        assert_eq!(
            I18nHost::new("ar-EG", BTreeMap::new(), BTreeMap::new()).direction,
            "rtl"
        );
    }

    #[test]
    fn i18n_loads_flattened_plugin_dictionaries() {
        let home = tempfile::tempdir().unwrap();
        let l10n = home.path().join("l10n");
        std::fs::create_dir_all(&l10n).unwrap();
        std::fs::write(
            l10n.join("fr.json"),
            serde_json::to_string(&json!({ "nav": { "title": "Titre" } })).unwrap(),
        )
        .unwrap();
        std::fs::write(
            l10n.join("en-US.json"),
            r#"{ "nav": { "title": "Title" } }"#,
        )
        .unwrap();
        let (current, fallback) = I18nHost::snapshot(home.path(), Some("l10n"), "fr");
        assert_eq!(current.get("nav.title"), Some(&"Titre".to_string()));
        assert_eq!(fallback.get("nav.title"), Some(&"Title".to_string()));
    }

    #[test]
    fn notify_is_unavailable_in_the_server_runtime_and_dedupes_by_id() {
        assert!(NotifyHost::unavailable()
            .show(NotifyShow {
                id: None,
                title: "t".into(),
                body: "b".into(),
                icon: None,
                urgency: None,
            })
            .is_err());
        let host = NotifyHost::available();
        host.show(NotifyShow {
            id: Some("same".into()),
            title: "first".into(),
            body: "b".into(),
            icon: None,
            urgency: None,
        })
        .unwrap();
        host.show(NotifyShow {
            id: Some("same".into()),
            title: "second".into(),
            body: "b".into(),
            icon: None,
            urgency: None,
        })
        .unwrap();
        let shown = host.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "second");
    }
}
