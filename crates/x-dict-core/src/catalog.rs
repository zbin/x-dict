//! Dictionary catalog discovery.
//!
//! The catalog owns filesystem discovery and the metadata needed to present an
//! MDX dictionary. It intentionally does not keep dictionaries open: opening a
//! file here reads the header and key index, and consumers can open it again
//! through [`crate::MdxDictionary`] when they need to read records.

use std::{
    fmt,
    fs,
    path::{Path, PathBuf},
};

use x_dict_domain::DictionaryMetadata;

use crate::{MdxDictionary, MdxHeader};

/// A dictionary successfully discovered in a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryCatalogEntry {
    /// Stable identity and display metadata.
    pub metadata: DictionaryMetadata,
    /// Path of the MDX file that was opened.
    pub path: PathBuf,
    /// Parsed MDX header attributes.
    pub header: MdxHeader,
    /// Number of indexed keys reported by the MDX reader.
    pub key_count: usize,
}

impl DictionaryCatalogEntry {
    /// Returns the stable catalog identifier.
    pub fn id(&self) -> &x_dict_domain::DictionaryId {
        &self.metadata.id
    }

    /// Returns the display name selected from the header or path.
    pub fn display_name(&self) -> &str {
        &self.metadata.name
    }
}

/// A filesystem failure or invalid MDX file encountered during discovery.
///
/// Discovery is best-effort: one diagnostic does not prevent other candidate
/// files from being opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryDiagnostic {
    /// Path being inspected when the failure occurred.
    pub path: PathBuf,
    /// Human-readable failure from filesystem access or MDX parsing.
    pub error: String,
}

impl fmt::Display for DiscoveryDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path.display(), self.error)
    }
}

/// The dictionaries and per-entry diagnostics found below a directory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DictionaryCatalog {
    root: Option<PathBuf>,
    entries: Vec<DictionaryCatalogEntry>,
    diagnostics: Vec<DiscoveryDiagnostic>,
}

impl DictionaryCatalog {
    /// Scans a supplied directory.
    ///
    /// The scan considers `.mdx` files directly in `root` and directly in its
    /// child directories. It does not recurse into deeper directories. Entries
    /// and diagnostics are sorted by their root-relative path, independent of
    /// filesystem directory iteration order.
    pub fn discover(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        let mut catalog = Self {
            root: Some(root.clone()),
            ..Self::default()
        };
        let candidates = collect_candidates(&root, &mut catalog.diagnostics);
        catalog.open_candidates(root, candidates);
        catalog
    }

    /// Alias for [`Self::discover`] emphasizing that this operation scans.
    pub fn scan(root: impl AsRef<Path>) -> Self {
        Self::discover(root)
    }

    /// Scans the platform-neutral default directory selected from environment
    /// variables. Platform adapters may choose a different root and call
    /// [`Self::discover`] instead.
    pub fn discover_default() -> Self {
        match default_dictionary_root() {
            Some(root) => Self::discover(root),
            None => Self {
                diagnostics: vec![DiscoveryDiagnostic {
                    path: PathBuf::from("$HOME/Documents/dict"),
                    error: "cannot determine default dictionary directory: HOME is unset"
                        .to_owned(),
                }],
                ..Self::default()
            },
        }
    }

    /// Returns the supplied root, or `None` when no default could be selected.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Returns successfully opened dictionary metadata in stable order.
    pub fn entries(&self) -> &[DictionaryCatalogEntry] {
        &self.entries
    }

    /// Alias for [`Self::entries`].
    pub fn dictionaries(&self) -> &[DictionaryCatalogEntry] {
        self.entries()
    }

    /// Returns all failures encountered while scanning or opening candidates.
    pub fn diagnostics(&self) -> &[DiscoveryDiagnostic] {
        &self.diagnostics
    }

    fn open_candidates(&mut self, root: PathBuf, candidates: Vec<PathBuf>) {
        for path in candidates {
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(path.as_path())
                .to_string_lossy()
                .replace('\\', "/");
            let id = match x_dict_domain::DictionaryId::new(relative) {
                Ok(id) => id,
                Err(error) => {
                    self.diagnostics.push(DiscoveryDiagnostic {
                        path,
                        error: error.to_string(),
                    });
                    continue;
                }
            };

            match MdxDictionary::open(&path) {
                Ok(dictionary) => {
                    let name = display_name(&path, &root, dictionary.header());
                    self.entries.push(DictionaryCatalogEntry {
                        metadata: DictionaryMetadata { id, name },
                        path,
                        header: dictionary.header().clone(),
                        key_count: dictionary.key_count(),
                    });
                }
                Err(error) => self.diagnostics.push(DiscoveryDiagnostic {
                    path,
                    error: error.to_string(),
                }),
            }
        }
        self.entries
            .sort_by(|left, right| left.metadata.id.cmp(&right.metadata.id));
        self.diagnostics.sort_by(|left, right| left.path.cmp(&right.path));
    }
}

/// Returns the default dictionary directory without platform-specific code.
///
/// `XDG_DOCUMENTS_DIR` takes precedence when non-empty. Otherwise the
/// directory is `$HOME/Documents/dict`. Platform services can provide a
/// different root to [`DictionaryCatalog::discover`] when needed.
pub fn default_dictionary_root() -> Option<PathBuf> {
    default_dictionary_root_from(
        std::env::var_os("XDG_DOCUMENTS_DIR"),
        std::env::var_os("HOME"),
    )
}

fn default_dictionary_root_from(
    xdg_documents_dir: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    xdg_documents_dir
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|value| !value.is_empty())
                .map(|value| PathBuf::from(value).join("Documents"))
        })
        .map(|path| path.join("dict"))
}

fn collect_candidates(root: &Path, diagnostics: &mut Vec<DiscoveryDiagnostic>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            diagnostics.push(DiscoveryDiagnostic {
                path: root.to_path_buf(),
                error: error.to_string(),
            });
            return candidates;
        }
    };

    let mut child_directories = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                diagnostics.push(DiscoveryDiagnostic {
                    path: root.to_path_buf(),
                    error: error.to_string(),
                });
                continue;
            }
        };
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                diagnostics.push(DiscoveryDiagnostic {
                    path,
                    error: error.to_string(),
                });
                continue;
            }
        };
        if file_type.is_dir() {
            child_directories.push(path);
        } else if file_type.is_file() && is_mdx(&path) {
            candidates.push(path);
        }
    }

    child_directories.sort();
    for directory in child_directories {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                diagnostics.push(DiscoveryDiagnostic {
                    path: directory,
                    error: error.to_string(),
                });
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    diagnostics.push(DiscoveryDiagnostic {
                        path: directory.clone(),
                        error: error.to_string(),
                    });
                    continue;
                }
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(file_type) if file_type.is_file() && is_mdx(&path) => candidates.push(path),
                Ok(_) => {}
                Err(error) => diagnostics.push(DiscoveryDiagnostic {
                    path,
                    error: error.to_string(),
                }),
            }
        }
    }

    candidates.sort();
    candidates
}

fn is_mdx(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("mdx")
}

fn display_name(path: &Path, root: &Path, header: &MdxHeader) -> String {
    if let Some(title) = header.attributes().get("Title") {
        if !title.trim().is_empty() {
            return title.clone();
        }
    }
    let stem = path.file_stem();
    if path.parent() == Some(root) {
        return stem
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
    }
    path.parent()
        .and_then(Path::file_name)
        .map(|parent| parent.to_string_lossy().into_owned())
        .or_else(|| stem.map(|stem| stem.to_string_lossy().into_owned()))
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::{default_dictionary_root_from, DictionaryCatalog};
    use std::{
        ffi::OsString,
        fs,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!("x-dict-catalog-{nonce}"));
            fs::create_dir(&path).expect("create temporary catalog directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn invalid(path: &Path) {
        fs::write(path, b"not an mdx file").expect("write invalid mdx");
    }

    #[test]
    fn scans_root_and_one_child_level_in_stable_order() {
        let temporary = TempDirectory::new();
        fs::create_dir(temporary.path().join("child-z")).expect("create child-z");
        fs::create_dir_all(temporary.path().join("child-a/deeper")).expect("create child-a");
        invalid(&temporary.path().join("root-z.mdx"));
        invalid(&temporary.path().join("root-a.mdx"));
        invalid(&temporary.path().join("child-z/z.mdx"));
        invalid(&temporary.path().join("child-a/a.mdx"));
        invalid(&temporary.path().join("child-a/deeper/ignored.mdx"));

        let catalog = DictionaryCatalog::discover(temporary.path());
        let paths: Vec<_> = catalog.diagnostics().iter().map(|diagnostic| diagnostic.path.clone()).collect();
        assert_eq!(paths, vec![
            temporary.path().join("child-a/a.mdx"),
            temporary.path().join("child-z/z.mdx"),
            temporary.path().join("root-a.mdx"),
            temporary.path().join("root-z.mdx"),
        ]);
        assert!(catalog.entries().is_empty());
    }

    #[test]
    fn invalid_mdx_is_reported_without_panicking_or_hiding_other_candidates() {
        let temporary = TempDirectory::new();
        invalid(&temporary.path().join("bad.mdx"));
        invalid(&temporary.path().join("also-bad.mdx"));

        let catalog = DictionaryCatalog::discover(temporary.path());
        assert_eq!(catalog.diagnostics().len(), 2);
        assert!(catalog
            .diagnostics()
            .iter()
            .all(|diagnostic| diagnostic.error.contains("failed to open")));
    }

    #[test]
    fn default_root_prefers_xdg_documents_directory() {
        assert_eq!(
            default_dictionary_root_from(
                Some(OsString::from("/custom/Documents")),
                Some(OsString::from("/home/user")),
            ),
            Some(PathBuf::from("/custom/Documents/dict")),
        );
        assert_eq!(
            default_dictionary_root_from(None, Some(OsString::from("/home/user"))),
            Some(PathBuf::from("/home/user/Documents/dict")),
        );
        assert_eq!(default_dictionary_root_from(None, None), None);
    }
}
