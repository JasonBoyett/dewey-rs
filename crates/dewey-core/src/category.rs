//! Categories and the extension-to-category mapping.

use serde::{Deserialize, Serialize};

use crate::layout::LayoutStrategy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CategoryId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    Grid,
    List,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategorySettings {
    pub layout: LayoutStrategy,
    pub enabled: bool,
    pub min_size_bytes: Option<u64>,
    pub default_view: ViewMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub name: String,
    pub icon: String,
    pub extensions: Vec<String>,
    pub built_in: bool,
    pub settings: CategorySettings,
}

impl Category {
    /// Returns true when `ext` (with or without a leading dot, any case) belongs to this category.
    pub fn matches_extension(&self, ext: &str) -> bool {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        self.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext))
    }
}

/// Built-in categories with the default extensions and suggested layouts from the spec.
///
/// Code has no extension list here: code is detected by `code_detect`, not by extension alone.
pub fn default_categories() -> Vec<Category> {
    let mk = |id: u32, name: &str, icon: &str, exts: &[&str], layout: LayoutStrategy| Category {
        id: CategoryId(id),
        name: name.to_string(),
        icon: icon.to_string(),
        extensions: exts.iter().map(|e| e.to_string()).collect(),
        built_in: true,
        settings: CategorySettings {
            layout,
            enabled: true,
            min_size_bytes: None,
            default_view: ViewMode::Grid,
        },
    };

    vec![
        mk(
            1,
            "Documents",
            "document",
            &[
                "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "ppt",
                "pptx", "odp", "pages", "numbers", "key",
            ],
            LayoutStrategy::Alphabetical,
        ),
        mk(
            2,
            "Images",
            "image",
            &[
                "jpg", "jpeg", "png", "webp", "gif", "heic", "tiff", "bmp", "svg",
            ],
            LayoutStrategy::ByYear,
        ),
        mk(
            3,
            "Music",
            "music",
            &["mp3", "flac", "m4a", "aac", "ogg", "wav", "opus"],
            LayoutStrategy::Flat,
        ),
        mk(
            4,
            "Video",
            "video",
            &["mp4", "mov", "mkv", "webm", "avi", "m4v"],
            LayoutStrategy::ByYear,
        ),
        mk(5, "Code", "code", &[], LayoutStrategy::Flat),
    ]
}

/// Finds the first category whose extension list contains `ext`.
pub fn category_for_extension(categories: &[Category], ext: &str) -> Option<CategoryId> {
    categories
        .iter()
        .find(|c| c.settings.enabled && c.matches_extension(ext))
        .map(|c| c.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_extensions_case_insensitively() {
        let cats = default_categories();
        let docs = CategoryId(1);
        assert_eq!(category_for_extension(&cats, "PDF"), Some(docs));
        assert_eq!(category_for_extension(&cats, ".docx"), Some(docs));
        assert_eq!(category_for_extension(&cats, "HEIC"), Some(CategoryId(2)));
    }

    #[test]
    fn unknown_extension_has_no_category() {
        let cats = default_categories();
        assert_eq!(category_for_extension(&cats, "stl"), None);
    }

    #[test]
    fn disabled_category_is_skipped() {
        let mut cats = default_categories();
        cats[0].settings.enabled = false;
        assert_eq!(category_for_extension(&cats, "pdf"), None);
    }

    #[test]
    fn custom_category_matches_its_extensions() {
        let mut cats = default_categories();
        cats.push(Category {
            id: CategoryId(6),
            name: "3D Models".into(),
            icon: "cube".into(),
            extensions: vec!["stl".into(), "obj".into()],
            built_in: false,
            settings: CategorySettings {
                layout: LayoutStrategy::Flat,
                enabled: true,
                min_size_bytes: None,
                default_view: ViewMode::List,
            },
        });
        assert_eq!(category_for_extension(&cats, "OBJ"), Some(CategoryId(6)));
    }
}
