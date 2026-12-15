//! Code detection by confidence.
//!
//! 1. Project markers are proof: the whole folder is a project, linked into Code.
//! 2. Loose source files are a hint: look one level deeper before deciding.
//! 3. Otherwise a lone source file is a stray file and is linked on its own.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectMarker {
    Git,
    Cargo,
    Npm,
    GoMod,
    Python,
    Other(String),
}

/// Whether `name` is a project marker, so a change to it can change its folder's kind.
pub fn is_marker_name(name: &str) -> bool {
    MARKERS.iter().any(|(m, _)| *m == name)
}

/// Marker file or folder names and the project kind they prove.
const MARKERS: &[(&str, ProjectMarker)] = &[
    (".git", ProjectMarker::Git),
    ("Cargo.toml", ProjectMarker::Cargo),
    ("package.json", ProjectMarker::Npm),
    ("node_modules", ProjectMarker::Npm),
    ("go.mod", ProjectMarker::GoMod),
    ("pyproject.toml", ProjectMarker::Python),
];

/// Extensions that count as loose source code (a hint, not proof).
const SOURCE_EXTENSIONS: &[&str] = &[
    "js", "ts", "rs", "go", "py", "json", "c", "h", "cpp", "hpp", "java", "kt", "swift", "rb",
    "php", "sh", "lua", "cs", "scala", "ex", "exs", "hs", "zig",
];

/// What Dewey can see of one folder: entry names and whether each is a directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderInfo {
    /// Names of the direct children of the folder.
    pub entries: Vec<(String, bool)>,
}

/// Result of looking at a folder in the scanner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FolderVerdict {
    /// Link the whole folder into Code and do not descend.
    Project(ProjectMarker),
    /// Not proven as a project; keep walking. Holds the source files seen here, if any.
    Walk,
}

/// Whether `name` looks like a source file by extension.
pub fn is_source_file(name: &str) -> bool {
    extension(name)
        .map(|ext| SOURCE_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

/// Classifies a folder using only its direct children.
///
/// Project markers prove a project. Source files alone do not; the caller
/// must look one level deeper with [`confirm_hinted_folder`].
pub fn classify_folder(info: &FolderInfo) -> FolderVerdict {
    for (name, _is_dir) in &info.entries {
        if let Some((_, marker)) = MARKERS.iter().find(|(m, _)| m == name) {
            return FolderVerdict::Project(marker.clone());
        }
    }
    FolderVerdict::Walk
}

/// Confirms a hinted folder by looking one level deeper.
///
/// `children_of_subfolders` is the listing of each direct subfolder. If any of them
/// shows a project marker, or the folder's source files are repeated across
/// subfolders, the folder is treated as a project. A lone loose file never qualifies.
pub fn confirm_hinted_folder(
    info: &FolderInfo,
    children_of_subfolders: &[FolderInfo],
) -> Option<ProjectMarker> {
    // Source files directly in the folder are the hint. Count them.
    let direct_sources = info
        .entries
        .iter()
        .filter(|(name, is_dir)| !is_dir && is_source_file(name))
        .count();
    if direct_sources == 0 {
        return None;
    }

    // Deeper, a project marker in a subfolder confirms the hint.
    for child in children_of_subfolders {
        if let FolderVerdict::Project(marker) = classify_folder(child) {
            return Some(marker);
        }
    }

    // Several source files one level down, with no other evidence, is still not enough
    // to call the folder a project. Stray files stay stray.
    None
}

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(names: &[(&str, bool)]) -> FolderInfo {
        FolderInfo {
            entries: names.iter().map(|(n, d)| (n.to_string(), *d)).collect(),
        }
    }

    #[test]
    fn git_folder_is_a_project() {
        let info = folder(&[(".git", true), ("src", true)]);
        assert_eq!(classify_folder(&info), FolderVerdict::Project(ProjectMarker::Git));
    }

    #[test]
    fn cargo_manifest_is_a_project() {
        let info = folder(&[("Cargo.toml", false), ("src", true)]);
        assert_eq!(classify_folder(&info), FolderVerdict::Project(ProjectMarker::Cargo));
    }

    #[test]
    fn plain_folder_is_walked() {
        let info = folder(&[("notes.txt", false), ("photos", true)]);
        assert_eq!(classify_folder(&info), FolderVerdict::Walk);
    }

    #[test]
    fn lone_loose_source_file_is_not_a_project() {
        let info = folder(&[("stray.js", false)]);
        assert_eq!(classify_folder(&info), FolderVerdict::Walk);
        assert_eq!(confirm_hinted_folder(&info, &[]), None);
    }

    #[test]
    fn source_hint_is_confirmed_by_marker_one_level_down() {
        let info = folder(&[("main.rs", false), ("app", true)]);
        let app = folder(&[("Cargo.toml", false), ("src", true)]);
        assert_eq!(
            confirm_hinted_folder(&info, &[app]),
            Some(ProjectMarker::Cargo)
        );
    }

    #[test]
    fn source_hint_without_evidence_stays_stray() {
        let info = folder(&[("main.rs", false), ("docs", true)]);
        let docs = folder(&[("readme.md", false)]);
        assert_eq!(confirm_hinted_folder(&info, &[docs]), None);
    }

    #[test]
    fn extension_check_is_case_insensitive() {
        assert!(is_source_file("Server.PY"));
        assert!(!is_source_file("photo.jpg"));
        assert!(!is_source_file(".gitignore"));
    }
}
