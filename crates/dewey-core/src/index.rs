//! SQLite index of every link Dewey manages, plus stored settings and a trigram full-text index.

use std::path::{Path, PathBuf};

use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::category::CategoryId;
use crate::error::Result;
use crate::protocol::Page;
use crate::settings::Settings;
use crate::types::{EntryKind, FileEntry, FileId};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS links (
    id             TEXT PRIMARY KEY,
    volume_id      INTEGER NOT NULL,
    file_id        TEXT NOT NULL,
    created        INTEGER NOT NULL,
    kind           TEXT NOT NULL,
    original_path  TEXT NOT NULL,
    link_path      TEXT NOT NULL UNIQUE,
    name           TEXT NOT NULL,
    category       INTEGER NOT NULL,
    size           INTEGER NOT NULL,
    modified       INTEGER NOT NULL,
    is_cloud_only  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS links_category ON links(category);
CREATE VIRTUAL TABLE IF NOT EXISTS links_fts USING fts5(id UNINDEXED, name, tokenize = 'trigram');
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// Column list for queries against `links`, in the order `row_to_entry` reads them.
const COLS: &str = "volume_id, file_id, created, kind, original_path, link_path, name, category, size, modified, is_cloud_only";
/// The same columns, qualified for joins.
const COLS_L: &str = "l.volume_id, l.file_id, l.created, l.kind, l.original_path, l.link_path, l.name, l.category, l.size, l.modified, l.is_cloud_only";

pub struct Index {
    conn: Connection,
}

impl Index {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::from_conn(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::from_conn(Connection::open_in_memory()?)
    }

    fn from_conn(conn: Connection) -> Result<Self> {
        use rusqlite::functions::FunctionFlags;
        conn.create_scalar_function("file_type", 2, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
            let kind = ctx.get_raw(1).as_str()?;
            if kind != r#""File""# {
                return Ok(String::from("Projects"));
            }
            let path = Path::new(ctx.get_raw(0).as_str()?);
            Ok(path.extension().and_then(|s| s.to_str()).filter(|s| !s.is_empty())
                .map(str::to_ascii_uppercase).unwrap_or_else(|| String::from("No extension")))
        })?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn load_settings(&self) -> Result<Option<Settings>> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = 'settings'", [], |r| r.get(0))
            .optional()?;
        Ok(match json {
            Some(j) => Some(serde_json::from_str(&j)?),
            None => None,
        })
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let json = serde_json::to_string(s)?;
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
        Ok(())
    }

    pub fn entries(&self) -> Result<Vec<FileEntry>> {
        self.query(&format!("SELECT {COLS} FROM links ORDER BY link_path"), &[])
    }

    /// Replaces every row in one transaction. Simple and correct; incremental updates can come later.
    pub fn replace_all(&mut self, entries: &[FileEntry]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM links", [])?;
        tx.execute("DELETE FROM links_fts", [])?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO links (id, volume_id, file_id, created, kind, original_path, link_path,
                                    name, category, size, modified, is_cloud_only)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            let mut fts = tx.prepare("INSERT INTO links_fts (id, name) VALUES (?1, ?2)")?;
            for e in entries {
                let key = e.id.key();
                let kind = serde_json::to_string(&e.kind)?;
                ins.execute(params![
                    key,
                    e.id.volume_id as i64,
                    e.id.file_id.to_string(),
                    e.id.created,
                    kind,
                    e.original_path.to_string_lossy(),
                    e.link_path.to_string_lossy(),
                    e.name,
                    e.category.0,
                    e.size as i64,
                    e.modified,
                    e.is_cloud_only as i64,
                ])?;
                fts.execute(params![key, e.name])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Writes only the rows that changed: deletes `removed` ids and replaces the rows in
    /// `upserts`. Rows being replaced are deleted first, so a rename that frees a name for
    /// another row cannot collide with it.
    pub fn apply(&mut self, removed: &[String], upserts: &[FileEntry]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut del_row = tx.prepare("DELETE FROM links WHERE id = ?1")?;
            let mut del_fts = tx.prepare("DELETE FROM links_fts WHERE id = ?1")?;
            let upsert_keys: Vec<String> = upserts.iter().map(|e| e.id.key()).collect();
            for key in removed.iter().chain(upsert_keys.iter()) {
                del_row.execute(params![key])?;
                del_fts.execute(params![key])?;
            }
            let mut ins = tx.prepare(
                "INSERT INTO links (id, volume_id, file_id, created, kind, original_path, link_path,
                                    name, category, size, modified, is_cloud_only)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            let mut fts = tx.prepare("INSERT INTO links_fts (id, name) VALUES (?1, ?2)")?;
            for e in upserts {
                let key = e.id.key();
                let kind = serde_json::to_string(&e.kind)?;
                ins.execute(params![
                    key,
                    e.id.volume_id as i64,
                    e.id.file_id.to_string(),
                    e.id.created,
                    kind,
                    e.original_path.to_string_lossy(),
                    e.link_path.to_string_lossy(),
                    e.name,
                    e.category.0,
                    e.size as i64,
                    e.modified,
                    e.is_cloud_only as i64,
                ])?;
                fts.execute(params![key, e.name])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep the most common types within reach, independent of the current search or page.
    pub fn file_types(&self, category: Option<CategoryId>) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT file_type(original_path, kind) AS ext FROM links
             WHERE (?1 IS NULL OR category = ?1) GROUP BY ext ORDER BY count(*) DESC, ext",
        )?;
        let rows = stmt.query_map([category.map(|c| c.0)], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn filtered_page(&self, category: Option<CategoryId>, types: &[String], query: &str,
        offset: u64, limit: u64) -> Result<Page> {
        let filter = if types.is_empty() { None } else { Some(serde_json::to_string(types)?) };
        if !query.trim().is_empty() {
            let hits = self.search_types(query, category, 200, filter.as_deref())?;
            return Ok(Page {
                total: hits.len() as u64,
                files: hits.into_iter().skip(offset as usize).take(limit as usize).collect(),
            });
        }
        let cat = category.map(|c| c.0);
        let scope = "FROM links WHERE (?1 IS NULL OR category = ?1)
                     AND (?2 IS NULL OR file_type(original_path, kind) IN (SELECT value FROM json_each(?2)))";
        let total: i64 = self.conn.query_row(&format!("SELECT count(*) {scope}"),
            params![cat, filter], |r| r.get(0))?;
        let files = self.query(
            &format!("SELECT {COLS} {scope} ORDER BY name, link_path LIMIT ?3 OFFSET ?4"),
            &[&cat, &filter, &(limit as i64), &(offset as i64)],
        )?;
        Ok(Page { total: total as u64, files })
    }

    /// Number of rows, optionally within one category.
    pub fn count(&self, category: Option<CategoryId>) -> Result<u64> {
        let cat = category.map(|c| c.0);
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM links WHERE (?1 IS NULL OR category = ?1)",
            params![cat],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// One page of a category (or of everything), ordered by name.
    pub fn page(&self, category: Option<CategoryId>, offset: u64, limit: u64) -> Result<Vec<FileEntry>> {
        let cat = category.map(|c| c.0);
        self.query(
            &format!(
                "SELECT {COLS} FROM links WHERE (?1 IS NULL OR category = ?1)
                 ORDER BY name, link_path LIMIT ?2 OFFSET ?3"
            ),
            &[&cat, &(limit as i64), &(offset as i64)],
        )
    }

    /// True when `original` is a file the library has mapped. Previews are limited to these.
    pub fn is_indexed(&self, original: &Path) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM links WHERE original_path = ?1 LIMIT 1",
                [original.to_string_lossy()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn list(&self, category: Option<CategoryId>) -> Result<Vec<FileEntry>> {
        let cat = category.map(|c| c.0);
        self.query(
            &format!("SELECT {COLS} FROM links WHERE (?1 IS NULL OR category = ?1) ORDER BY name"),
            &[&cat],
        )
    }

    /// Ranked name search. Queries of three or more characters first narrow candidates with the
    /// trigram index (substring matches). Shorter queries scan the category. Either way the
    /// candidates are then ranked with a fuzzy subsequence score.
    pub fn search(&self, query: &str, category: Option<CategoryId>, limit: usize) -> Result<Vec<FileEntry>> {
        self.search_types(query, category, limit, None)
    }

    fn search_types(&self, query: &str, category: Option<CategoryId>, limit: usize, filter: Option<&str>) -> Result<Vec<FileEntry>> {
        let q = query.trim();
        if q.is_empty() {
            let mut all = self.list(category)?;
            all.truncate(limit);
            return Ok(all);
        }
        let cat = category.map(|c| c.0);
        let candidates = if q.chars().count() >= 3 {
            let phrase = format!("\"{}\"", q.replace('"', "\"\""));
            self.query(
                &format!(
                    "SELECT {COLS_L} FROM links_fts JOIN links l ON l.id = links_fts.id
                     WHERE links_fts MATCH ?1 AND (?2 IS NULL OR l.category = ?2)
                     AND (?3 IS NULL OR file_type(l.original_path, l.kind) IN (SELECT value FROM json_each(?3))) LIMIT 5000"
                ),
                &[&phrase, &cat, &filter],
            )?
        } else {
            self.query(
                &format!("SELECT {COLS} FROM links WHERE (?1 IS NULL OR category = ?1)
                    AND (?2 IS NULL OR file_type(original_path, kind) IN (SELECT value FROM json_each(?2))) LIMIT 50000"),
                &[&cat, &filter],
            )?
        };
        let mut scored: Vec<(i64, FileEntry)> = candidates
            .into_iter()
            .filter_map(|e| fuzzy_score(q, &e.name).map(|s| (s, e)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.truncate(limit);
        Ok(scored.into_iter().map(|(_, e)| e).collect())
    }

    fn query(&self, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Vec<FileEntry>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, row_to_entry)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

fn row_to_entry(row: &Row) -> rusqlite::Result<FileEntry> {
    let file_id_text: String = row.get(1)?;
    let file_id = file_id_text
        .parse::<u128>()
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(e)))?;
    let kind_json: String = row.get(3)?;
    let kind: EntryKind = serde_json::from_str(&kind_json)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(3, Type::Text, Box::new(e)))?;
    let volume: i64 = row.get(0)?;
    let size: i64 = row.get(8)?;
    let cloud: i64 = row.get(10)?;
    Ok(FileEntry {
        id: FileId {
            volume_id: volume as u64,
            file_id,
            created: row.get(2)?,
        },
        kind,
        original_path: PathBuf::from(row.get::<_, String>(4)?),
        link_path: PathBuf::from(row.get::<_, String>(5)?),
        name: row.get(6)?,
        category: CategoryId(row.get(7)?),
        size: size as u64,
        modified: row.get(9)?,
        is_cloud_only: cloud != 0,
    })
}

/// Subsequence match. Every query character must appear in order. Consecutive matches and
/// matches at word starts score higher. Returns None when the query does not match.
pub fn fuzzy_score(query: &str, name: &str) -> Option<i64> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let mut score = 0i64;
    let mut pos = 0usize;
    let mut last: Option<usize> = None;
    for qc in q {
        let found = (pos..n.len()).find(|&i| n[i] == qc)?;
        score += 10;
        match last {
            Some(l) if found == l + 1 => score += 15,
            Some(l) => score -= ((found - l - 1) as i64).min(5),
            None => {}
        }
        if found == 0 || !n[found - 1].is_alphanumeric() {
            score += 10;
        }
        last = Some(found);
        pos = found + 1;
    }
    Some(score - n.len() as i64 / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_requires_subsequence_in_order() {
        assert!(fuzzy_score("rsm", "resume.pdf").is_some());
        assert!(fuzzy_score("mrs", "resume.pdf").is_none());
        assert!(fuzzy_score("RES", "resume.pdf").is_some());
    }

    #[test]
    fn word_start_and_contiguous_rank_higher() {
        let a = fuzzy_score("tax", "taxes-2023.pdf").unwrap();
        let b = fuzzy_score("tax", "my-old-stuff-with-a-x.pdf").unwrap();
        assert!(a > b);
    }
}
