//! A12 — Multi-language init scaffolds.
//!
//! Each scaffold writes starter files into a project directory so operators can
//! immediately wire a language-native agent to the URACE runtime.

pub mod go;
pub mod node;
pub mod python;
pub mod rust;

use std::path::{Path, PathBuf};

/// Language-specific starter scaffold.
pub trait Scaffold {
    /// Write starter files into `project_dir`.  Returns the list of created paths.
    /// Files that already exist are skipped (idempotent).
    fn apply(&self, project_dir: &Path) -> anyhow::Result<Vec<PathBuf>>;

    fn lang_name(&self) -> &'static str;
}

/// Create the requested scaffold by language name.  Returns `None` for unknown lang.
pub fn for_lang(lang: &str) -> Option<Box<dyn Scaffold>> {
    match lang {
        "python" | "py" => Some(Box::new(python::PythonScaffold)),
        "node" | "nodejs" | "js" => Some(Box::new(node::NodeScaffold)),
        "go" | "golang" => Some(Box::new(go::GoScaffold)),
        "rust" | "rs" => Some(Box::new(rust::RustScaffold)),
        _ => None,
    }
}

/// Write `content` to `path`, creating parent directories.
/// Returns the path if the file was created; `None` if it already exists.
pub(crate) fn write_if_absent(path: &Path, content: &str) -> anyhow::Result<Option<PathBuf>> {
    if path.exists() {
        return Ok(None);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(Some(path.to_path_buf()))
}
