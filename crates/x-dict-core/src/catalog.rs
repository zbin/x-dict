//! Dictionary catalog discovery.
//!
//! The catalog owns filesystem discovery and the metadata needed to present an
//! MDX dictionary. It intentionally does not keep dictionaries open: opening a
//! file here reads the header and key index, and consumers can open it again
//! through [`crate::MdxDictionary`] when they need to read records.

use std::{
    collections::HashMap,
    fmt,
    fs,
    path::{Path, PathBuf},
};

use rust_mdict::Mdd;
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
    /// Readable MDD volumes associated with this MDX, in volume order.
    pub mdd_paths: Vec<PathBuf>,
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
///
/// Discovery opens each file to read its header and index; [`DictionaryCatalog::discover_roots_with_readers`]
/// hands those readers to the caller instead of dropping them, so a service
/// does not open every dictionary a second time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DictionaryCatalog {
    root: Option<PathBuf>,
    roots: Vec<PathBuf>,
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
        Self::discover_opening(root).0
    }

    /// [`Self::discover`] that also returns the readers it opened.
    ///
    /// Discovery reads each file's header and key index, so the reader it used
    /// is ready for lookups. Handing it on saves opening every dictionary a
    /// second time, which doubled startup on a real collection.
    pub fn discover_opening(root: impl AsRef<Path>) -> (Self, OpenedDictionaries) {
        let root = root.as_ref().to_path_buf();
        let mut catalog = Self {
            root: Some(root.clone()),
            roots: vec![root.clone()],
            ..Self::default()
        };
        let mut opened = OpenedDictionaries::default();
        let candidates = collect_candidates(&root, &mut catalog.diagnostics);
        catalog.open_candidates(root, candidates, &mut opened);
        (catalog, opened)
    }
    /// Scans multiple configured directories in stable order.
    ///
    /// Entries use root-relative identifiers. Collisions are retained with a
    /// deterministic `#2`, `#3`, ... suffix and reported as diagnostics.
    pub fn discover_roots(roots: &[PathBuf]) -> Self {
        Self::discover_roots_opening(roots).0
    }

    /// [`Self::discover_roots`] that also returns the readers it opened.
    ///
    /// See [`Self::discover_opening`] for why that matters.
    pub fn discover_roots_opening(roots: &[PathBuf]) -> (Self, OpenedDictionaries) {
        let mut catalog = Self {
            root: roots.first().cloned(),
            roots: roots.to_vec(),
            ..Self::default()
        };
        let mut opened = OpenedDictionaries::default();
        let mut used = std::collections::BTreeSet::new();
        for root in roots {
            let candidates = collect_candidates(root, &mut catalog.diagnostics);
            catalog.open_candidates_with_ids(root.clone(), candidates, &mut used, &mut opened);
        }
        catalog.entries.sort_by(|left, right| left.metadata.id.cmp(&right.metadata.id));
        catalog.diagnostics.sort_by(|left, right| left.path.cmp(&right.path));
        (catalog, opened)
    }

    /// Alias for [`Self::discover`] emphasizing that this operation scans.
    pub fn scan(root: impl AsRef<Path>) -> Self {
        Self::discover(root)
    }

    /// Scans the platform-neutral default directory selected from environment
    /// variables. Platform adapters may choose a different root and call
    /// [`Self::discover`] instead.
    pub fn discover_default() -> Self {
        Self::discover_default_opening().0
    }

    /// [`Self::discover_default`] that also returns the readers it opened.
    pub fn discover_default_opening() -> (Self, OpenedDictionaries) {
        match default_dictionary_root() {
            Some(root) => Self::discover_opening(root),
            None => (
                Self {
                    diagnostics: vec![DiscoveryDiagnostic {
                        path: PathBuf::from("$HOME/Documents/dict"),
                        error: "cannot determine default dictionary directory: HOME is unset"
                            .to_owned(),
                    }],
                    ..Self::default()
                },
                OpenedDictionaries::default(),
            ),
        }
    }
    /// Returns all configured roots in their supplied order.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Returns the supplied root, or `None` when no default could be selected.
    pub fn root(&self) -> Option<&Path> { self.root.as_deref() }
    /// Returns successfully opened dictionary metadata in stable order.
    pub fn entries(&self) -> &[DictionaryCatalogEntry] { &self.entries }
    /// Alias for entries.
    pub fn dictionaries(&self) -> &[DictionaryCatalogEntry] { self.entries() }
    /// Returns all discovery diagnostics.
    pub fn diagnostics(&self) -> &[DiscoveryDiagnostic] { &self.diagnostics }

    fn open_candidates(&mut self, root: PathBuf, candidates: Vec<PathBuf>, opened: &mut OpenedDictionaries) {
        let mut used = self.entries.iter().map(|entry| entry.metadata.id.clone()).collect();
        self.open_candidates_with_ids(root, candidates, &mut used, opened);
        self.entries.sort_by(|left, right| left.metadata.id.cmp(&right.metadata.id));
        self.diagnostics.sort_by(|left, right| left.path.cmp(&right.path));
    }

    fn open_candidates_with_ids(
        &mut self,
        root: PathBuf,
        candidates: Vec<PathBuf>,
        used: &mut std::collections::BTreeSet<x_dict_domain::DictionaryId>,
        opened: &mut OpenedDictionaries,
    ) {
        for path in candidates {
            let relative = path
                .strip_prefix(&root)
                .unwrap_or(path.as_path())
                .to_string_lossy()
                .replace('\\', "/");
            let mut id = match x_dict_domain::DictionaryId::new(relative.clone()) {
                Ok(id) => id,
                Err(error) => {
                    self.diagnostics.push(DiscoveryDiagnostic { path, error: error.to_string() });
                    continue;
                }
            };
            if used.contains(&id) {
                let mut suffix = 2;
                loop {
                    let candidate = x_dict_domain::DictionaryId::new(format!("{relative}#{suffix}"))
                        .expect("path-derived collision identifier is valid");
                    if used.insert(candidate.clone()) {
                        self.diagnostics.push(DiscoveryDiagnostic {
                            path: path.clone(),
                            error: format!("dictionary identifier collision for {relative:?}; using {candidate}"),
                        });
                        id = candidate;
                        break;
                    }
                    suffix += 1;
                }
            } else {
                used.insert(id.clone());
            }
            match MdxDictionary::open(&path) {
                Ok(dictionary) => {
                    let name = display_name(&path, &root, dictionary.header());
                    let mdd_paths = associated_mdd_paths(&path, &mut self.diagnostics);
                    self.entries.push(DictionaryCatalogEntry {
                        metadata: DictionaryMetadata { id: id.clone(), name },
                        path,
                        header: dictionary.header().clone(),
                        key_count: dictionary.key_count(),
                        mdd_paths,
                    });
                    opened.by_id.insert(id, dictionary);
                }
                Err(error) => self.diagnostics.push(DiscoveryDiagnostic { path, error: error.to_string() }),
            }
        }
    }
}

/// Readers opened while discovering a catalog, keyed by dictionary id.
///
/// Discovery already read each file's header and index, so these are the same
/// readers a service would open. Passing them on halves startup.
#[derive(Debug, Default)]
pub struct OpenedDictionaries {
    by_id: HashMap<x_dict_domain::DictionaryId, MdxDictionary>,
}

impl OpenedDictionaries {
    /// Takes the reader for `id`, if discovery opened one.
    pub fn take(&mut self, id: &x_dict_domain::DictionaryId) -> Option<MdxDictionary> {
        self.by_id.remove(id)
    }

    /// Returns how many readers are still held.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Returns whether no reader is held.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Drops the readers discovery opened.
    pub fn clear(&mut self) {
        self.by_id.clear();
    }
}

/// Returns the default dictionary directory without platform-specific code.
//
/// `XDG_DOCUMENTS_DIR` takes precedence when non-empty. Otherwise the existing
/// `$HOME/Documents/dict` directory is preferred, with `$HOME/Documents/词典`
/// used when the former does not exist. If neither HOME directory exists, the
/// conventional `dict` path is retained so discovery can report its failure.
/// Platform services can provide a different root to [`DictionaryCatalog::discover`]
/// when needed.
pub fn default_dictionary_root() -> Option<PathBuf> {
    default_dictionary_root_from_filesystem(
        std::env::var_os("XDG_DOCUMENTS_DIR"),
        std::env::var_os("HOME"),
    )
}

#[cfg(test)]
fn default_dictionary_root_from(
    xdg_documents_dir: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    default_dictionary_root_from_candidates(xdg_documents_dir, home, false, false)
}

fn default_dictionary_root_from_filesystem(
    xdg_documents_dir: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let home_path = home.as_ref().filter(|value| !value.is_empty()).map(PathBuf::from);
    let (primary_exists, alternate_exists) = home_path
        .as_ref()
        .map(|home| {
            (
                home.join("Documents").join("dict").is_dir(),
                home.join("Documents").join("词典").is_dir(),
            )
        })
        .unwrap_or((false, false));
    default_dictionary_root_from_candidates(
        xdg_documents_dir,
        home,
        primary_exists,
        alternate_exists,
    )
}

fn default_dictionary_root_from_candidates(
    xdg_documents_dir: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    primary_exists: bool,
    alternate_exists: bool,
) -> Option<PathBuf> {
    if let Some(path) = xdg_documents_dir.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(path).join("dict"));
    }

    home.filter(|value| !value.is_empty()).map(|value| {
        let documents = PathBuf::from(value).join("Documents");
        if !primary_exists && alternate_exists {
            documents.join("词典")
        } else {
            documents.join("dict")
        }
    })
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

fn associated_mdd_paths(mdx_path: &Path, diagnostics: &mut Vec<DiscoveryDiagnostic>) -> Vec<PathBuf> {
    let Some(stem) = mdx_path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let Some(parent) = mdx_path.parent() else { return Vec::new() };
    let mut paths = Vec::new();
    for suffix in 0.. {
        let filename = if suffix == 0 { format!("{stem}.mdd") } else { format!("{stem}.{suffix}.mdd") };
        let path = parent.join(filename);
        if !path.exists() {
            if suffix == 0 { continue; }
            break;
        }
        match Mdd::new(&path) {
            Ok(_) => paths.push(path),
            Err(error) => diagnostics.push(DiscoveryDiagnostic {
                path,
                error: format!("failed to open associated MDD: {error}"),
            }),
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::{default_dictionary_root_from, DictionaryCatalog};
    use std::{
        ffi::OsString,
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before epoch")
                .as_nanos();
            let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "x-dict-catalog-{}-{nonce}-{sequence}", std::process::id(),
            ));
            fs::create_dir(&path).expect("create temporary catalog directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    fn invalid(path: &Path) {
        fs::write(path, b"not an mdx file").expect("write invalid mdx");
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn default_root_falls_back_to_chinese_documents_directory() {
        assert_eq!(
            super::default_dictionary_root_from_candidates(
                None,
                Some(OsString::from("/home/user")),
                false,
                true,
            ),
            Some(PathBuf::from("/home/user/Documents/词典")),
        );
        assert_eq!(
            super::default_dictionary_root_from_candidates(
                None,
                Some(OsString::from("/home/user")),
                true,
                true,
            ),
            Some(PathBuf::from("/home/user/Documents/dict")),
        );
    }

    #[test]
    fn xdg_default_root_stays_preferred_over_home_fallback() {
        assert_eq!(
            super::default_dictionary_root_from_candidates(
                Some(OsString::from("/custom/Documents")),
                Some(OsString::from("/home/user")),
                false,
                true,
            ),
            Some(PathBuf::from("/custom/Documents/dict")),
        );
    }

    #[test]
    fn default_root_input_output_helper_does_not_require_filesystem() {
        assert_eq!(
            default_dictionary_root_from(None, Some(OsString::from("/home/user"))),
            Some(PathBuf::from("/home/user/Documents/dict")),
        );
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
