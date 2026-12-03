//! TOML configuration for dictionary directories and lookup preferences.

use std::{env, error::Error, fmt, fs, path::{Path, PathBuf}};

use serde::{Deserialize, Serialize};
use x_dict_domain::DictionaryId;

/// Dictionary scope preferred for lookups from a reader's text selection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "dictionary_id", rename_all = "snake_case")]
pub enum SelectionDictionary {
    /// Start with the dictionary the selection came from.
    #[default]
    Source,
    /// Search across all loaded dictionaries.
    All,
    /// Start with a specific dictionary.
    Dictionary(DictionaryId),
}

impl SelectionDictionary {
    fn uses_source(&self) -> bool {
        matches!(self, Self::Source)
    }
}

/// User configuration: where dictionaries are, and what the app may ask a model.
///
/// Unknown keys are kept out of this type, but a file holding them is not
/// rejected: the app owns its own sections, and writing the dictionary
/// directories must not drop them. See [`save_dictionary_config`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryConfig {
    /// Directories to scan, in stable configured order.
    pub dictionary_dirs: Vec<PathBuf>,
    /// Default dictionary scope for the reader's selection popup.
    #[serde(default, skip_serializing_if = "SelectionDictionary::uses_source")]
    pub selection_dictionary: SelectionDictionary,
}

impl DictionaryConfig {
    /// A configuration naming no directories.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Resolves directory paths as if the configuration were loaded from `path`.
    pub fn resolve_paths(&mut self, path: &Path) -> Result<(), ConfigError> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        for directory in &mut self.dictionary_dirs {
            *directory = resolve_directory(directory, parent).map_err(|message| ConfigError::Resolve {
                path: path.to_path_buf(), message,
            })?;
        }
        Ok(())
    }
}

/// A successfully loaded configuration, or the absence of a default file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedDictionaryConfig {
    /// Configuration file path when one was found.
    pub path: Option<PathBuf>,
    /// Parsed configuration. An absent default uses an empty value.
    pub config: DictionaryConfig,
    /// Whether a file was found and parsed. An explicit empty list remains present.
    pub present: bool,
}

impl LoadedDictionaryConfig {
    /// Returns configured directory paths, resolved relative to the config file.
    pub fn dictionary_dirs(&self) -> &[PathBuf] {
        &self.config.dictionary_dirs
    }
}

/// Failure while selecting, reading, parsing, resolving, or writing a configuration file.
#[derive(Debug)]
pub enum ConfigError {
    /// The requested path could not be read.
    Read {
        /// Configuration path.
        path: PathBuf,
        /// Underlying filesystem error.
        source: std::io::Error,
    },
    /// TOML was invalid or violated the schema.
    Parse {
        /// Configuration path.
        path: PathBuf,
        /// TOML parser error.
        source: toml::de::Error,
    },
    /// A configured path could not be expanded.
    Resolve {
        /// Configuration path.
        path: PathBuf,
        /// Resolution failure message.
        message: String,
    },
    /// The existing file is not editable TOML.
    TomlEdit {
        /// Configuration path.
        path: PathBuf,
        /// Why the document could not be parsed.
        message: String,
    },
    /// TOML serialization failed.
    Serialize {
        /// Configuration path.
        path: PathBuf,
        /// TOML serializer error.
        source: toml::ser::Error,
    },
    /// The configuration could not be written.
    Write {
        /// Configuration path.
        path: PathBuf,
        /// Underlying filesystem error.
        source: std::io::Error,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(formatter, "failed to read config {}: {source}", path.display()),
            Self::Parse { path, source } => write!(formatter, "failed to parse config {}: {source}", path.display()),
            Self::Resolve { path, message } => write!(formatter, "invalid dictionary directory in {}: {message}", path.display()),
            Self::TomlEdit { path, message } => write!(formatter, "failed to read config {} for editing: {message}", path.display()),
            Self::Serialize { path, source } => write!(formatter, "failed to serialize config {}: {source}", path.display()),
            Self::Write { path, source } => write!(formatter, "failed to write config {}: {source}", path.display()),
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } | Self::Write { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Serialize { source, .. } => Some(source),
            Self::Resolve { .. } | Self::TomlEdit { .. } => None,
        }
    }
}

/// Saves a dictionary configuration as TOML.
///
/// Parent directories are created as needed. Existing files are parsed before
/// replacement so an invalid configuration is never silently discarded. The
/// replacement is written beside the destination and renamed into place.
pub fn save_dictionary_config(path: &Path, config: &DictionaryConfig) -> Result<(), ConfigError> {
    edit_dictionary_config(path, config, |document| {
        let directories = config.dictionary_dirs.iter()
            .map(|path| path.display().to_string())
            .collect::<toml_edit::Array>();
        document["dictionary_dirs"] = toml_edit::value(directories);
        Ok(())
    })
}

/// Saves the selection preference without editing existing directory or model settings.
pub fn save_selection_dictionary(path: &Path, config: &DictionaryConfig) -> Result<(), ConfigError> {
    edit_dictionary_config(path, config, |document| {
        if config.selection_dictionary.uses_source() {
            document.remove("selection_dictionary");
        } else {
            let value = config.selection_dictionary
                .serialize(toml_edit::ser::ValueSerializer::new())
                .map_err(|source| ConfigError::TomlEdit { path: path.to_path_buf(), message: source.to_string() })?;
            document["selection_dictionary"] = toml_edit::value(value);
        }
        Ok(())
    })
}

fn edit_dictionary_config(
    path: &Path,
    config: &DictionaryConfig,
    edit: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(existing) => {
            let mut document = existing
                .parse::<toml_edit::DocumentMut>()
                .map_err(|source| ConfigError::TomlEdit { path: path.to_path_buf(), message: source.to_string() })?;
            edit(&mut document)?;
            document.to_string()
        }
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            toml::to_string(config).map_err(|source| ConfigError::Serialize { path: path.to_path_buf(), source })?
        }
        Err(source) => return Err(ConfigError::Read { path: path.to_path_buf(), source }),
    };
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| ConfigError::Write { path: path.to_path_buf(), source })?;
    let nonce = format!("{}.{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let temporary = parent.join(format!(".{}.tmp-{nonce}", path.file_name().and_then(|name| name.to_str()).unwrap_or("config")));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    if let Err(source) = options.open(&temporary).and_then(|mut file| file.write_all(text.as_bytes())) {
        let _ = fs::remove_file(&temporary);
        return Err(ConfigError::Write { path: path.to_path_buf(), source });
    }
    if let Err(source) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(ConfigError::Write { path: path.to_path_buf(), source });
    }
    Ok(())
}

/// Selects and loads the configured TOML file.
///
/// An explicit path (including `X_DICT_CONFIG`) is required to exist. Default
/// locations are optional: if neither exists, `path` is `None` and callers
/// should retain the existing default discovery behavior.
pub fn load_dictionary_config(explicit: Option<&Path>) -> Result<LoadedDictionaryConfig, ConfigError> {
    let (candidate, required) = if let Some(path) = explicit {
        (Some(path.to_path_buf()), true)
    } else if let Some(path) = env::var_os("X_DICT_CONFIG").filter(|value| !value.is_empty()).map(PathBuf::from) {
        (Some(path), true)
    } else {
        (default_config_candidates().into_iter().find(|path| path.is_file()), false)
    };

    let Some(path) = candidate else {
        return Ok(LoadedDictionaryConfig {
            path: None,
            config: DictionaryConfig::empty(),
            present: false,
        });
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(source) if !required && source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedDictionaryConfig {
                path: None,
                config: DictionaryConfig::empty(),
                present: false,
            });
        }
        Err(source) => return Err(ConfigError::Read { path, source }),
    };
    let mut config: DictionaryConfig = toml::from_str(&text).map_err(|source| ConfigError::Parse { path: path.clone(), source })?;
    config.resolve_paths(&path)?;
    Ok(LoadedDictionaryConfig { path: Some(path), config, present: true })
}

/// Returns the default config candidates in precedence order.
pub fn default_config_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        paths.push(PathBuf::from(xdg).join("x-dict/config.toml"));
    }
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        paths.push(PathBuf::from(home).join(".config/x-dict/config.toml"));
    }
    paths
}

fn resolve_directory(path: &Path, parent: &Path) -> Result<PathBuf, String> {
    let text = path.to_string_lossy();
    let expanded = if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
        let home = env::var_os("HOME").ok_or_else(|| "HOME is unset; cannot expand '~'".to_owned())?;
        let suffix = text.strip_prefix('~').unwrap_or_default();
        PathBuf::from(home).join(suffix.trim_start_matches(['/', '\\']))
    } else {
        path.to_path_buf()
    };
    let joined = if expanded.is_absolute() { expanded } else { parent.join(expanded) };
    Ok(normalize_path(&joined))
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        env::temp_dir().join(format!("x-dict-config-{timestamp}-{counter}"))
    }

    #[test]
    fn parses_and_resolves_tilde_and_relative_paths() {
        let dir = temp_dir();
        fs::create_dir_all(dir.join("nested")).unwrap();
        let path = dir.join("nested/config.toml");
        fs::write(&path, "dictionary_dirs = [\"~/dict\", \"../other\"]\n").unwrap();
        let home = env::var_os("HOME");
        let loaded = load_dictionary_config(Some(&path)).unwrap();
        let expected_tilde = home.map(PathBuf::from).map(|home| home.join("dict"));
        if let Some(expected) = expected_tilde {
            assert_eq!(loaded.config.dictionary_dirs[0], expected);
        }
        assert_eq!(loaded.config.dictionary_dirs[1], dir.join("other"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_section_the_app_owns_is_ignored_not_rejected() {
        let dir = temp_dir(); fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "dictionary_dirs = []\n\n[llm]\napi_key = \"xg_x\"\n").unwrap();
        let loaded = load_dictionary_config(Some(&path)).expect("the app's section does not break loading");
        assert!(loaded.dictionary_dirs().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saves_exact_schema_and_creates_parent_directories() {
        let dir = temp_dir();
        let path = dir.join("nested/config.toml");
        let config = DictionaryConfig {
            dictionary_dirs: vec![PathBuf::from("/one"), PathBuf::from("two")],
            ..DictionaryConfig::default()
        };
        save_dictionary_config(&path, &config).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "dictionary_dirs = [\"/one\", \"two\"]\n");
        assert_eq!(load_dictionary_config(Some(&path)).unwrap().config.dictionary_dirs, vec![PathBuf::from("/one"), dir.join("nested/two")]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_keeps_the_sections_the_app_owns() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "dictionary_dirs = [\"/old\"]\n\n[llm]\napi_key = \"xg_x\"\nmodel = \"m\"\n").unwrap();
        save_dictionary_config(&path, &DictionaryConfig {
            dictionary_dirs: vec![PathBuf::from("/new")],
            ..DictionaryConfig::default()
        }).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("/new"), "the directories are written: {text}");
        assert!(!text.contains("/old"), "the old list is replaced: {text}");
        assert!(text.contains("api_key = \"xg_x\""), "the app's section stays: {text}");
        assert!(text.contains("model = \"m\""), "every key of it stays: {text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn selection_dictionary_persists_without_editing_other_settings() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let existing = "dictionary_dirs = [\"relative\"] # dictionary location\n\n[llm]\nmodel = \"example\"\n";
        fs::write(&path, existing).unwrap();
        let mut config = load_dictionary_config(Some(&path)).unwrap().config;
        assert_eq!(config.selection_dictionary, SelectionDictionary::Source);
        for preference in [
            SelectionDictionary::All,
            SelectionDictionary::Dictionary(DictionaryId::new("test/中文.mdx").unwrap()),
            SelectionDictionary::Source,
        ] {
            config.selection_dictionary = preference;
            save_selection_dictionary(&path, &config).unwrap();
            assert_eq!(load_dictionary_config(Some(&path)).unwrap().config, config);
            let saved = fs::read_to_string(&path).unwrap();
            assert!(saved.contains("dictionary_dirs = [\"relative\"] # dictionary location"));
            assert!(saved.contains("[llm]\nmodel = \"example\""));
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_is_not_toml_is_left_alone() {
        let dir = temp_dir();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "this is not toml [\n").unwrap();
        let result = save_dictionary_config(&path, &DictionaryConfig::empty());
        assert!(result.is_err(), "a broken file is reported, not overwritten");
        assert_eq!(fs::read_to_string(&path).unwrap(), "this is not toml [\n");
        let _ = fs::remove_dir_all(dir);
    }
}
