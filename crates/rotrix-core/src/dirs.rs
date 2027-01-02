//! Port of Motrix `src/shared/schemas/directory-preferences.ts` and the
//! controller behind `command:mutateDirectoryPreferences`.
//!
//! Every action answers the same discriminated result the renderer expects:
//! `{ok: true, value}` or `{ok: false, error: {code}}`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FAVORITES_LIMIT: usize = 20;
pub const RECENT_LIMIT: usize = 10;
pub const PATH_LIMIT: usize = 4096;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryPreferences {
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectoryErrorCode {
    InvalidPath,
    OutsideRoots,
    NotFound,
    NotDirectory,
    PermissionDenied,
    TooLarge,
    Unavailable,
    LimitReached,
}

impl DirectoryErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            DirectoryErrorCode::InvalidPath => "invalidPath",
            DirectoryErrorCode::OutsideRoots => "outsideRoots",
            DirectoryErrorCode::NotFound => "notFound",
            DirectoryErrorCode::NotDirectory => "notDirectory",
            DirectoryErrorCode::PermissionDenied => "permissionDenied",
            DirectoryErrorCode::TooLarge => "tooLarge",
            DirectoryErrorCode::Unavailable => "unavailable",
            DirectoryErrorCode::LimitReached => "limitReached",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum DirectoryAction {
    AddFavorite { path: String },
    RecordRecent { path: String },
    RemoveFavorite { paths: Vec<String> },
    RemoveRecent { paths: Vec<String> },
    ClearRecent,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum DirectoryResult {
    Ok {
        ok: bool,
        value: DirectoryPreferences,
    },
    Err {
        ok: bool,
        error: DirectoryError,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectoryError {
    pub code: &'static str,
}

impl DirectoryResult {
    fn ok(value: DirectoryPreferences) -> Self {
        DirectoryResult::Ok { ok: true, value }
    }

    fn err(code: DirectoryErrorCode) -> Self {
        DirectoryResult::Err {
            ok: false,
            error: DirectoryError {
                code: code.as_str(),
            },
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, DirectoryResult::Ok { .. })
    }
}

/// `path.isAbsolute` as Motrix calls it: on Windows a rooted path such as
/// `/downloads` counts as absolute, which `Path::is_absolute` does not.
fn is_absolute_like_node(path: &Path) -> bool {
    path.has_root()
}

/// Rejects the paths Motrix rejects: empty, too long, relative without a root,
/// missing, not a directory, unreadable.
pub fn validate_saved_path(raw: &str) -> Result<String, DirectoryErrorCode> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > PATH_LIMIT {
        return Err(DirectoryErrorCode::InvalidPath);
    }
    let path = Path::new(trimmed);
    if !is_absolute_like_node(path) {
        return Err(DirectoryErrorCode::InvalidPath);
    }
    let resolved: PathBuf = match std::fs::canonicalize(path) {
        Ok(value) => value,
        Err(error) => {
            return Err(match error.kind() {
                std::io::ErrorKind::NotFound => DirectoryErrorCode::NotFound,
                std::io::ErrorKind::PermissionDenied => DirectoryErrorCode::PermissionDenied,
                _ => DirectoryErrorCode::Unavailable,
            })
        }
    };
    if !resolved.is_dir() {
        return Err(DirectoryErrorCode::NotDirectory);
    }
    match std::fs::read_dir(&resolved) {
        Ok(_) => Ok(resolved.to_string_lossy().into_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(DirectoryErrorCode::PermissionDenied)
        }
        Err(_) => Err(DirectoryErrorCode::Unavailable),
    }
}

/// `recordRecent` semantics: newest first, deduplicated, capped at 10.
pub fn record_recent(recent: &mut Vec<String>, path: String) {
    recent.retain(|entry| entry != &path);
    recent.insert(0, path);
    recent.truncate(RECENT_LIMIT);
}

/// `addFavorite` semantics: appended once, capped at 20.
pub fn add_favorite(favorites: &mut Vec<String>, path: String) -> Result<(), DirectoryErrorCode> {
    if favorites.iter().any(|entry| entry == &path) {
        return Ok(());
    }
    if favorites.len() >= FAVORITES_LIMIT {
        return Err(DirectoryErrorCode::LimitReached);
    }
    favorites.push(path);
    Ok(())
}

pub fn apply(prefs: &mut DirectoryPreferences, action: &DirectoryAction) -> DirectoryResult {
    match action {
        DirectoryAction::AddFavorite { path } => {
            let resolved = match validate_saved_path(path) {
                Ok(value) => value,
                Err(code) => return DirectoryResult::err(code),
            };
            match add_favorite(&mut prefs.favorites, resolved) {
                Ok(()) => DirectoryResult::ok(prefs.clone()),
                Err(code) => DirectoryResult::err(code),
            }
        }
        DirectoryAction::RecordRecent { path } => {
            let resolved = match validate_saved_path(path) {
                Ok(value) => value,
                Err(code) => return DirectoryResult::err(code),
            };
            record_recent(&mut prefs.recent, resolved);
            DirectoryResult::ok(prefs.clone())
        }
        DirectoryAction::RemoveFavorite { paths } => {
            prefs.favorites.retain(|entry| !paths.contains(entry));
            DirectoryResult::ok(prefs.clone())
        }
        DirectoryAction::RemoveRecent { paths } => {
            prefs.recent.retain(|entry| !paths.contains(entry));
            DirectoryResult::ok(prefs.clone())
        }
        DirectoryAction::ClearRecent => {
            prefs.recent.clear();
            DirectoryResult::ok(prefs.clone())
        }
    }
}

/// `query:listAllowedSaveDirs`: the default folder plus the favourites, with
/// the settings' default first and duplicates removed.
pub fn allowed_save_dirs(default_dir: &str, favorites: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in std::iter::once(default_dir.to_string()).chain(favorites.iter().cloned()) {
        if entry.trim().is_empty() || out.contains(&entry) {
            continue;
        }
        out.push(entry);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_is_newest_first_deduplicated_and_capped() {
        let mut recent = Vec::new();
        for index in 0..12 {
            record_recent(&mut recent, format!("/tmp/d{index}"));
        }
        record_recent(&mut recent, "/tmp/d5".into());
        assert_eq!(recent.len(), RECENT_LIMIT);
        assert_eq!(recent[0], "/tmp/d5");
        assert_eq!(recent.iter().filter(|p| *p == "/tmp/d5").count(), 1);
    }

    #[test]
    fn favorites_stop_at_the_limit() {
        let mut favorites = Vec::new();
        for index in 0..FAVORITES_LIMIT {
            add_favorite(&mut favorites, format!("/tmp/f{index}")).unwrap();
        }
        assert_eq!(
            add_favorite(&mut favorites, "/tmp/extra".into()),
            Err(DirectoryErrorCode::LimitReached)
        );
        assert!(add_favorite(&mut favorites, "/tmp/f3".into()).is_ok());
        assert_eq!(favorites.len(), FAVORITES_LIMIT);
    }

    #[test]
    fn validation_rejects_relative_empty_and_missing_paths() {
        assert_eq!(
            validate_saved_path(""),
            Err(DirectoryErrorCode::InvalidPath)
        );
        assert_eq!(
            validate_saved_path("relative/dir"),
            Err(DirectoryErrorCode::InvalidPath)
        );
        assert_eq!(
            validate_saved_path("/definitely/not/here/at/all"),
            Err(DirectoryErrorCode::NotFound)
        );
        let dir = std::env::temp_dir();
        assert!(validate_saved_path(&dir.to_string_lossy()).is_ok());
    }

    /// `path.isAbsolute` on Windows accepts a rooted path with no drive prefix,
    /// so such a path is looked up (and reported missing) rather than rejected.
    #[cfg(windows)]
    #[test]
    fn a_rooted_path_without_a_drive_is_looked_up() {
        assert_eq!(
            validate_saved_path("/definitely/not/here/at/all"),
            Err(DirectoryErrorCode::NotFound)
        );
    }

    #[test]
    fn apply_reports_motrix_error_codes() {
        let mut prefs = DirectoryPreferences::default();
        let result = apply(
            &mut prefs,
            &DirectoryAction::AddFavorite {
                path: "/nope/nope".into(),
            },
        );
        match result {
            DirectoryResult::Err { ok, error } => {
                assert!(!ok);
                assert_eq!(error.code, "notFound");
            }
            DirectoryResult::Ok { .. } => panic!("expected an error"),
        }
        let ok = apply(&mut prefs, &DirectoryAction::ClearRecent);
        assert!(ok.is_ok());
    }
}
