//! Link naming and name-clash resolution.
//!
//! When two files share a file name, each link is prefixed with its source folder
//! name, such as `Work - resume.pdf`. If the folder names also clash, more of the
//! path is added until every name is unique.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// One file that will become a link. `source` is the file's original path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub source: PathBuf,
}

impl SourceFile {
    pub fn new(source: impl Into<PathBuf>) -> Self {
        Self { source: source.into() }
    }

    fn file_name(&self) -> String {
        self.source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Returns a link name for each source file, in the same order as `files`.
///
/// Files with unique names keep their plain name. Clashing files get a prefix made
/// of their parent folder names, nearest first, joined with " - ", and that prefix
/// grows one level at a time until all names in the group are unique.
pub fn clash_free_names(files: &[SourceFile]) -> Vec<String> {
    let mut names: Vec<String> = files.iter().map(SourceFile::file_name).collect();
    // Depth of folder context each file uses in its prefix. 0 means plain name.
    let mut depth = vec![0usize; files.len()];

    loop {
        // Count how often each current name appears.
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for n in &names {
            *counts.entry(n.as_str()).or_insert(0) += 1;
        }

        let clashing: Vec<usize> = (0..files.len())
            .filter(|&i| counts[names[i].as_str()] > 1)
            .collect();
        if clashing.is_empty() {
            break;
        }

        let mut progressed = false;
        for i in clashing {
            let next = depth[i] + 1;
            // Stop when the path runs out of folders to add.
            if let Some(candidate) = prefixed_name(&files[i], next) {
                if candidate != names[i] {
                    depth[i] = next;
                    names[i] = candidate;
                    progressed = true;
                }
            }
        }

        if !progressed {
            // Paths are fully used up; identical paths cannot be separated by naming.
            break;
        }
    }

    names
}

/// Builds `"<parent-folder-names> - <file name>"` using the `depth` nearest folders.
/// Returns `None` when the path has fewer folders than `depth`.
fn prefixed_name(file: &SourceFile, depth: usize) -> Option<String> {
    if depth == 0 {
        return Some(file.file_name());
    }
    let folders = parent_folder_names(&file.source);
    if folders.len() < depth {
        return None;
    }
    // folders is ordered root -> leaf; take the `depth` nearest to the file.
    let picked: Vec<&str> = folders[folders.len() - depth..]
        .iter()
        .map(String::as_str)
        .collect();
    Some(format!("{} - {}", picked.join(" - "), file.file_name()))
}

fn parent_folder_names(path: &Path) -> Vec<String> {
    path.parent()
        .map(|p| {
            p.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<SourceFile> {
        paths.iter().map(|p| SourceFile::new(*p)).collect()
    }

    #[test]
    fn unique_names_are_unchanged() {
        let names = clash_free_names(&files(&["/home/mom/Downloads/a.pdf", "/home/mom/b.pdf"]));
        assert_eq!(names, vec!["a.pdf", "b.pdf"]);
    }

    #[test]
    fn clash_is_prefixed_with_source_folder() {
        let names = clash_free_names(&files(&[
            "/home/mom/Downloads/resume.pdf",
            "/home/mom/Documents/Work/resume.pdf",
        ]));
        assert_eq!(names, vec!["Downloads - resume.pdf", "Work - resume.pdf"]);
    }

    #[test]
    fn clashing_folder_names_add_more_path() {
        let names = clash_free_names(&files(&[
            "/home/mom/Documents/Work/resume.pdf",
            "/home/mom/Archive/Work/resume.pdf",
        ]));
        assert_eq!(
            names,
            vec!["Documents - Work - resume.pdf", "Archive - Work - resume.pdf"]
        );
    }

    #[test]
    fn only_clashing_members_get_prefixed() {
        let names = clash_free_names(&files(&[
            "/home/mom/Downloads/resume.pdf",
            "/home/mom/Documents/Work/resume.pdf",
            "/home/mom/Downloads/cover.pdf",
        ]));
        assert_eq!(names[2], "cover.pdf");
        assert_eq!(names[0], "Downloads - resume.pdf");
    }

    #[test]
    fn identical_paths_cannot_be_separated() {
        // Same path twice is not a real clash; the loop must still terminate.
        let names = clash_free_names(&files(&["/a/x.pdf", "/a/x.pdf"]));
        assert_eq!(names.len(), 2);
    }
}
