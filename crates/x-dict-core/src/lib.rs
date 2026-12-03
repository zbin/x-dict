//! Narrow MDict reader, lookup service, and HTML normalization API for the Rust core.
//!
//! This crate opens `.mdx` records, provides [`DictionaryService`] for exact
//! lookup and bounded normalized-document caching, and provides
//! [`parse_definition_html`] to convert local dictionary HTML into the
//! renderer-independent domain model. [`sanitize_html_article`] produces a
//! safe native-reader HTML article with rewritten dictionary resource and entry
//! URIs. Neither HTML path runs scripts, loads CSS, follows links, or fetches
//! remote resources.
//!
//! [`MdxDictionary::lookup`] remains available as a raw HTML operation for
//! lower-level adapters; normal application queries should use
//! [`DictionaryService`].

use std::{collections::BTreeMap, error::Error, fmt, path::{Path, PathBuf}};

use rust_mdict::Mdx;
mod catalog;
mod document;
mod config;
mod entry;
mod html;
mod mdd;
mod service;

pub use service::{
    DictionaryService, HtmlEntry, HtmlLookupReport, LookupDiagnostic, RenderedEntry,
    RenderedLookupReport, Suggestion, SuggestionReport, DEFAULT_ENTRY_CACHE_CAPACITY,
    DEFAULT_SUGGESTIONS_CACHE_CAPACITY,
};
pub use document::DefinitionDocument;

pub use catalog::{default_dictionary_root, DictionaryCatalog, DictionaryCatalogEntry, DiscoveryDiagnostic, OpenedDictionaries};
pub use config::{
    ConfigError, DictionaryConfig, LoadedDictionaryConfig, SelectionDictionary,
    default_config_candidates, load_dictionary_config, save_dictionary_config, save_selection_dictionary,
};
pub use mdd::{MddDictionary, MddResourceError, MddResourceInfo, MddVolumeInfo};
pub use html::{normalize_mdict_html, parse_definition_html, parse_odecn_presentation,
    presentation_entry_for_dictionary, sanitize_html_article, sanitize_html_article_for_dictionary,
    sanitize_html_article_with_profile};
pub use entry::{
    parse_entry, recipe_for_dictionary, Recipe, COLLINS_COBUILD, ENGLISH_USAGE, MACMILLAN,
    MERRIAM_WEBSTER, OXFORD, READERS_DIGEST,
};
/// An opened MDX dictionary and its bounded reader state.
///
/// Opening parses the header and key index. Record blocks are read only by
/// [`Self::lookup`]. The underlying parser owns a file handle and performs
/// positioned reads; this type does not read the source file into one buffer.
pub struct MdxDictionary {
    path: PathBuf,
    header: MdxHeader,
    parser: Mdx,
}

impl fmt::Debug for MdxDictionary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MdxDictionary")
            .field("path", &self.path)
            .field("header", &self.header)
            .field("key_count", &self.key_count())
            .finish()
    }
}

impl MdxDictionary {
    /// Opens an `.mdx` dictionary and inspects its header.
    ///
    /// Use [`parse_definition_html`] on the `html` field returned by [`Self::lookup`]
    /// when a renderer-independent definition document is needed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, OpenError> {
        let path = path.as_ref();
        if path.extension().and_then(|extension| extension.to_str()) != Some("mdx") {
            return Err(OpenError::NotMdx {
                path: path.to_path_buf(),
            });
        }

        let parser = Mdx::new(path).map_err(|source| OpenError::Parse {
            path: path.to_path_buf(),
            message: source.to_string(),
        })?;
        let header = MdxHeader::from_parser(parser.header());
        Ok(Self {
            path: path.to_path_buf(),
            header,
            parser,
        })
    }

    /// Returns the path used to open this dictionary.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns parsed header metadata without exposing the dependency's types.
    pub fn header(&self) -> &MdxHeader {
        &self.header
    }

    /// Returns the number of indexed keys discovered while opening the file.
    pub fn key_count(&self) -> usize {
        self.parser.keyword_count()
    }

    /// Looks up one key and reads only its record block.
    ///
    /// `None` means either no exact key matched or the dependency parser could
    /// not decode the requested record. The dependency currently collapses
    /// those cases; this API intentionally does not claim to distinguish them.
    /// The returned definition remains raw dictionary HTML. Callers that need
    /// the shared domain form can pass [`MdxEntry::html`] to
    /// [`parse_definition_html`].
    pub fn lookup(&mut self, key: &str) -> Option<MdxEntry> {
        self.parser.lookup(key).map(|entry| MdxEntry {
            headword: entry.key_text,
            html: entry.definition,
        })
    }

    /// Returns indexed keys beginning with `prefix` without reading definitions.
    ///
    /// The returned order is the order supplied by `rs-mdict`; callers that
    /// combine dictionaries should preserve their selected dictionary order.
    pub fn prefix_keys(&self, prefix: &str) -> Vec<String> {
        self.parser.prefix_keys(prefix)
    }
}

/// Parsed metadata from an MDict header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdxHeader {
    attributes: BTreeMap<String, String>,
    /// MDict engine version declared by `GeneratedByEngineVersion`.
    pub engine_version: Option<String>,
    /// Text encoding declared by `Encoding`.
    pub encoding: Option<String>,
    /// Content format declared by `Format` (normally `Html`).
    pub format: Option<String>,
    /// Interpreted value of the `Encrypted` attribute.
    pub encryption: EncryptionMode,
}

impl MdxHeader {
    fn from_parser(attributes: &std::collections::HashMap<String, String>) -> Self {
        let attributes = attributes
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<BTreeMap<_, _>>();
        let encryption = match attributes.get("Encrypted").map(String::as_str) {
            None | Some("") | Some("0") | Some("No") => EncryptionMode::None,
            Some("1") | Some("Yes") => EncryptionMode::RecordBlock,
            Some("2") => EncryptionMode::KeyInfoBlock,
            Some(value) => value
                .parse::<u8>()
                .map(EncryptionMode::Unknown)
                .unwrap_or(EncryptionMode::Unknown(255)),
        };
        Self {
            engine_version: attributes.get("GeneratedByEngineVersion").cloned(),
            encoding: attributes.get("Encoding").cloned(),
            format: attributes.get("Format").cloned(),
            encryption,
            attributes,
        }
    }

    /// Returns all header attributes in stable key order.
    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.attributes
    }
}

/// MDict encryption flag interpreted from the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncryptionMode {
    /// No encryption is declared.
    None,
    /// Record blocks are encrypted (`Encrypted="1"` or `Yes`).
    RecordBlock,
    /// Keyword index information is encrypted (`Encrypted="2"`).
    KeyInfoBlock,
    /// A flag not understood by this API.
    Unknown(u8),
}

/// One raw MDict entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdxEntry {
    /// Key as stored in the dictionary.
    pub headword: String,
    /// Unescaped, decoded record content, normally HTML.
    pub html: String,
}

/// Failure while opening an MDX file.
#[derive(Debug)]
pub enum OpenError {
    /// The path does not have a lowercase `.mdx` extension.
    NotMdx {
        /// The rejected path.
        path: PathBuf,
    },
    /// The parser rejected the file or could not read it.
    Parse {
        /// The path that could not be opened.
        path: PathBuf,
        /// The parser or IO diagnostic.
        message: String,
    },
}

impl fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMdx { path } => write!(formatter, "not an .mdx file: {}", path.display()),
            Self::Parse { path, message } => {
                write!(formatter, "failed to open {}: {message}", path.display())
            }
        }
    }
}

impl Error for OpenError {}


#[cfg(test)]
mod tests {
    use super::{EncryptionMode, MdxHeader};
    use std::collections::HashMap;

    #[test]
    fn interprets_encrypted_two_without_dictionary_fixture() {
        let mut attributes = HashMap::new();
        attributes.insert("Encrypted".to_owned(), "2".to_owned());
        attributes.insert("Format".to_owned(), "Html".to_owned());
        let header = MdxHeader::from_parser(&attributes);
        assert_eq!(header.encryption, EncryptionMode::KeyInfoBlock);
        assert_eq!(header.format.as_deref(), Some("Html"));
    }
}
