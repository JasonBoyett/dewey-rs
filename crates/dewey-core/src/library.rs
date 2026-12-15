//! The library map. Scanned entries get a clash-free name and a position in the library view
//! (`link_path`, a virtual path). Nothing here touches the disk; the index stores the map.
//!
//! `remove_all` is kept only to clean up symlinks left by earlier versions of Dewey, which did
//! write links into the library folder.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use crate::category::{Category, CategoryId};
use crate::fs::FileSystem;
use crate::layout::link_subpath;
use crate::naming::{clash_free_names, SourceFile};
use crate::time::year_month;
use crate::types::{FileEntry, FileId};

/// Gives every entry its library path and clash-free name. Entries in disabled or unknown
/// categories are dropped. Duplicate IDs keep their first occurrence.
pub fn plan(library_root: &Path, categories: &[Category], entries: &[FileEntry]) -> Vec<FileEntry> {
    let mut seen = HashSet::new();
    let unique: Vec<FileEntry> = entries
        .iter()
        .filter(|e| seen.insert(e.id.key()))
        .cloned()
        .collect();

    let mut groups: HashMap<CategoryId, Vec<usize>> = HashMap::new();
    for (i, e) in unique.iter().enumerate() {
        groups.entry(e.category).or_default().push(i);
    }

    let mut out: Vec<Option<FileEntry>> = unique.iter().cloned().map(Some).collect();
    for (cat_id, idxs) in groups {
        let cat = categories.iter().find(|c| c.id == cat_id);
        let cat = match cat {
            Some(c) if c.settings.enabled => c,
            _ => {
                for i in idxs {
                    out[i] = None;
                }
                continue;
            }
        };
        let sources: Vec<SourceFile> = idxs
            .iter()
            .map(|&i| SourceFile::new(&unique[i].original_path))
            .collect();
        let names = clash_free_names(&sources);
        for (pos, &i) in idxs.iter().enumerate() {
            let e = out[i].as_mut().expect("entry was just pushed");
            let (year, month) = year_month(e.id.created);
            let ext = e
                .original_path
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let sub = link_subpath(cat.settings.layout, &names[pos], &ext, year, month, &sources[pos]);
            e.link_path = library_root.join(&cat.name).join(sub).join(&names[pos]);
            e.name = names[pos].clone();
        }
    }
    out.into_iter().flatten().collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Added(FileEntry),
    Removed(FileId),
    /// Same place in the library, but the original moved.
    Moved { id: FileId, new_path: PathBuf },
}

/// What changed between the previous map and the new one. Pure: nothing is written.
pub fn diff(old: &[FileEntry], planned: &[FileEntry]) -> Vec<Change> {
    let old_by: HashMap<String, &FileEntry> = old.iter().map(|e| (e.id.key(), e)).collect();
    let new_by: HashMap<String, &FileEntry> = planned.iter().map(|e| (e.id.key(), e)).collect();
    let mut changes = Vec::new();

    for o in old {
        match new_by.get(&o.id.key()) {
            None => changes.push(Change::Removed(o.id.clone())),
            Some(n) if n.link_path != o.link_path => changes.push(Change::Removed(o.id.clone())),
            _ => {}
        }
    }
    for n in planned {
        match old_by.get(&n.id.key()) {
            None => changes.push(Change::Added(n.clone())),
            Some(o) if o.link_path != n.link_path => changes.push(Change::Added(n.clone())),
            Some(o) if o.original_path != n.original_path => changes.push(Change::Moved {
                id: n.id.clone(),
                new_path: n.original_path.clone(),
            }),
            Some(_) => {}
        }
    }
    changes
}

/// Removes every symlink under `library_root` left by older versions, then the empty folders.
/// Only links are removed, never their targets.
pub fn remove_all(fs: &dyn FileSystem, library_root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    for link in list_links(fs, library_root) {
        if let Err(e) = remove_link(fs, library_root, &link) {
            errors.push(e);
        }
    }
    remove_empty_tree(fs, library_root);
    errors
}

fn remove_empty_tree(fs: &dyn FileSystem, dir: &Path) {
    if let Ok(entries) = fs.read_dir(dir) {
        for e in entries {
            if fs.metadata(&e.path).is_ok_and(|m| m.is_dir && !m.is_symlink) {
                remove_empty_tree(fs, &e.path);
            }
        }
    }
    // Fails harmlessly when the folder is not empty.
    let _ = fs.remove_dir(dir);
}

fn remove_link(fs: &dyn FileSystem, root: &Path, link: &Path) -> Result<(), String> {
    if !link.starts_with(root) {
        return Err(format!("{} is outside the library", link.display()));
    }
    match fs.remove_link(link) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {}", link.display(), e)),
    }
}

/// Every symlink under `dir`, without following any link.
pub fn list_links(fs: &dyn FileSystem, dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs.read_dir(dir) else {
        return out;
    };
    for e in entries {
        match fs.metadata(&e.path) {
            Ok(m) if m.is_symlink => out.push(e.path),
            Ok(m) if m.is_dir => out.extend(list_links(fs, &e.path)),
            _ => {}
        }
    }
    out
}
