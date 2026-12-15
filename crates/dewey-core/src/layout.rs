//! Layout strategies: where a link sits inside its category folder.

use serde::{Deserialize, Serialize};

use std::path::PathBuf;

use crate::naming::SourceFile;

/// How links are arranged inside a category's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutStrategy {
    /// All links in one folder.
    Flat,
    /// `2024/`, `2025/` ... from created time.
    ByYear,
    /// `2025/2025-03/` ...
    ByYearMonth,
    /// `A/`, `B/` ... `#/` for digits and symbols.
    Alphabetical,
    /// `pdf/`, `docx/` ...
    ByExtension,
    /// Mirrors the parent folder name.
    BySourceFolder,
}

/// The sub-folder (relative to the category folder) a link should live in.
///
/// `name` is the link's display name, `created_year` and `created_month` come from
/// the file's creation time, and `extension` is lowercase without the dot.
/// Returns an empty path for [`LayoutStrategy::Flat`].
pub fn link_subpath(
    strategy: LayoutStrategy,
    name: &str,
    extension: &str,
    created_year: i32,
    created_month: u32,
    source: &SourceFile,
) -> PathBuf {
    match strategy {
        LayoutStrategy::Flat => PathBuf::new(),
        LayoutStrategy::ByYear => PathBuf::from(created_year.to_string()),
        LayoutStrategy::ByYearMonth => {
            PathBuf::from(created_year.to_string())
                .join(format!("{created_year}-{created_month:02}"))
        }
        LayoutStrategy::Alphabetical => PathBuf::from(alpha_bucket(name)),
        LayoutStrategy::ByExtension => {
            let ext = if extension.is_empty() { "no-extension" } else { extension };
            PathBuf::from(ext.to_ascii_lowercase())
        }
        LayoutStrategy::BySourceFolder => source
            .source
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| PathBuf::from(n.to_string_lossy().into_owned()))
            .unwrap_or_default(),
    }
}

/// `A`..`Z` for letters, `#` for digits and symbols.
fn alpha_bucket(name: &str) -> String {
    match name.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
        _ => "#".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(p: &str) -> SourceFile {
        SourceFile::new(p)
    }

    #[test]
    fn flat_has_no_subfolder() {
        let p = link_subpath(LayoutStrategy::Flat, "a.mp3", "mp3", 2024, 1, &src("/x/a.mp3"));
        assert_eq!(p, PathBuf::new());
    }

    #[test]
    fn by_year_uses_created_year() {
        let p = link_subpath(LayoutStrategy::ByYear, "a.jpg", "jpg", 2024, 6, &src("/x/a.jpg"));
        assert_eq!(p, PathBuf::from("2024"));
    }

    #[test]
    fn by_year_month_nests_month_under_year() {
        let p = link_subpath(
            LayoutStrategy::ByYearMonth,
            "a.jpg",
            "jpg",
            2025,
            3,
            &src("/x/a.jpg"),
        );
        assert_eq!(p, PathBuf::from("2025").join("2025-03"));
    }

    #[test]
    fn alphabetical_buckets_letters_and_symbols() {
        let a = link_subpath(LayoutStrategy::Alphabetical, "resume.pdf", "pdf", 2024, 1, &src("/x/resume.pdf"));
        assert_eq!(a, PathBuf::from("R"));
        let d = link_subpath(LayoutStrategy::Alphabetical, "2024 taxes.pdf", "pdf", 2024, 1, &src("/x/2024 taxes.pdf"));
        assert_eq!(d, PathBuf::from("#"));
    }

    #[test]
    fn by_extension_lowercases() {
        let p = link_subpath(LayoutStrategy::ByExtension, "a.PDF", "PDF", 2024, 1, &src("/x/a.PDF"));
        assert_eq!(p, PathBuf::from("pdf"));
    }

    #[test]
    fn by_source_folder_uses_parent_name() {
        let p = link_subpath(
            LayoutStrategy::BySourceFolder,
            "resume.pdf",
            "pdf",
            2024,
            1,
            &src("/home/mom/Documents/Work/resume.pdf"),
        );
        assert_eq!(p, PathBuf::from("Work"));
    }
}
