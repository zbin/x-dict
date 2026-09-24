//! Platform-independent dictionary domain types.
//!
//! This crate deliberately models dictionary content without performing I/O,
//! scheduling asynchronous work, or depending on a presentation framework.

use std::{error::Error, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize};

/// Error returned when externally supplied domain text is not safe to model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// A value was empty or contained only whitespace.
    Empty,
    /// A value contains a control character.
    ControlCharacter,
    /// A resource key was absolute or otherwise escaped its dictionary.
    AbsoluteResourcePath,
    /// A resource key contains an empty, `.` or `..` path component.
    ResourcePathTraversal,
    /// A resource key contains a URI scheme or drive prefix.
    ResourceScheme,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("value must not be empty"),
            Self::ControlCharacter => formatter.write_str("value must not contain control characters"),
            Self::AbsoluteResourcePath => formatter.write_str("resource key must be a relative path"),
            Self::ResourcePathTraversal => {
                formatter.write_str("resource key must not contain dot path components")
            }
            Self::ResourceScheme => formatter.write_str("resource key must not contain a URI scheme"),
        }
    }
}

impl Error for ValidationError {}

/// A stable identifier for a dictionary in a catalog.
///
/// The identifier is opaque to domain consumers. Catalog adapters determine its
/// value from their persistent dictionary identity rather than from a display name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct DictionaryId(String);

impl DictionaryId {
    /// Creates an identifier after rejecting empty and control-character values.
    pub fn new(value: impl Into<String>) -> Result<Self, ValidationError> {
        let value = value.into();
        validate_text(&value)?;
        Ok(Self(value))
    }

    /// Returns the opaque identifier text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the identifier and returns its text.
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Display for DictionaryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for DictionaryId {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for DictionaryId {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl<'de> Deserialize<'de> for DictionaryId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)
            .and_then(|value| Self::new(value).map_err(serde::de::Error::custom))
    }
}

/// Catalog information that identifies a dictionary for consumers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryMetadata {
    /// Stable catalog identifier.
    pub id: DictionaryId,
    /// Human-readable dictionary name.
    pub name: String,
}

/// A request to look up one query in an ordered set of dictionaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupRequest {
    /// Dictionaries to search, in caller-selected order.
    pub dictionary_ids: Vec<DictionaryId>,
    /// The user query as supplied to the lookup adapter.
    pub query: String,
}

/// The entries returned for a lookup request.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LookupResponse {
    /// Matching entries in dictionary and adapter-defined order.
    pub entries: Vec<DictionaryEntry>,
}

/// A single dictionary entry and its renderer-independent definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    /// The dictionary from which this entry was read.
    pub dictionary: DictionaryMetadata,
    /// The entry key shown to the user.
    pub headword: String,
    /// The normalized definition content.
    pub document: DefinitionDocument,
}

/// A normalized, renderer-independent definition document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DefinitionDocument {
    /// Top-level definition blocks in source order.
    pub blocks: Vec<DefinitionBlock>,
}

impl DefinitionDocument {
    /// Creates a document from its top-level blocks.
    pub fn new(blocks: Vec<DefinitionBlock>) -> Self {
        Self { blocks }
    }
}

/// A block-level element in a definition document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefinitionBlock {
    /// A prominent entry heading.
    Headword(Headword),
    /// A paragraph of inline content.
    Paragraph(Vec<Inline>),
    /// A numbered or nested sense.
    Sense(Sense),
    /// An example sentence or phrase.
    Example(Example),
    /// An ordered or unordered list.
    List(Vec<ListItem>),
    /// An image resolved from the dictionary's local resources.
    Image(ResourceRef),
    /// A tabular portion of a definition.
    Table(Table),
}

/// Inline content within text-oriented definition blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Inline {
    /// Plain text.
    Text(String),
    /// Semantically emphasized nested inline content.
    Emphasis(Vec<Inline>),
    /// Pronunciation or phonetic transcription.
    Phonetic(String),
    /// A grammar or part-of-speech label.
    PartOfSpeech(String),
    /// A link to another local dictionary entry.
    CrossReference {
        /// Text presented to the user.
        label: String,
        /// Adapter-resolved target entry key.
        target: String,
    },
}

/// A displayed headword and optional lexical labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headword {
    /// The headword text.
    pub text: String,
    /// An optional pronunciation.
    pub phonetic: Option<String>,
    /// An optional part-of-speech label.
    pub part_of_speech: Option<String>,
}

/// A dictionary sense, which may contain nested blocks and sub-senses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sense {
    /// Optional source-provided sense marker, such as `1` or `a`.
    pub label: Option<String>,
    /// Content in this sense, preserving source order.
    pub blocks: Vec<DefinitionBlock>,
}

/// An example and its optional explanatory translation or gloss.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
    /// Main example content.
    pub content: Vec<Inline>,
    /// Optional translated or explanatory content.
    pub translation: Option<Vec<Inline>>,
}

/// An item in a definition list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    /// Block content belonging to this item.
    pub blocks: Vec<DefinitionBlock>,
}

/// A reference to a local resource bundled with a dictionary.
///
/// Resource keys are canonical relative paths with `/` separators. URI schemes,
/// absolute paths, and dot path components are rejected so adapters can resolve
/// them beneath a dictionary resource root without path traversal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ResourceRef(String);

impl ResourceRef {
    /// Validates and canonicalizes a local dictionary resource key.
    pub fn new(value: impl Into<String>) -> Result<Self, ValidationError> {
        let mut value = value.into();
        validate_text(&value)?;
        if value.starts_with('/') || value.starts_with('\\') {
            return Err(ValidationError::AbsoluteResourcePath);
        }

        if value.contains('\\') {
            value = value.replace('\\', "/");
        }
        if value.contains(':') {
            return Err(ValidationError::ResourceScheme);
        }
        if value.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
            return Err(ValidationError::ResourcePathTraversal);
        }

        Ok(Self(value))
    }

    /// Returns the validated relative resource key.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the reference and returns its canonical key.
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Display for ResourceRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for ResourceRef {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl<'de> Deserialize<'de> for ResourceRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)
            .and_then(|value| Self::new(value).map_err(serde::de::Error::custom))
    }
}

/// A table represented as ordered rows and cells.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Table {
    /// Rows in display order.
    pub rows: Vec<TableRow>,
}

/// A row in a definition table.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableRow {
    /// Cells in display order.
    pub cells: Vec<TableCell>,
}

/// A cell in a definition table.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableCell {
    /// Whether this cell is a header cell.
    pub is_header: bool,
    /// Block content contained by the cell.
    pub blocks: Vec<DefinitionBlock>,
}

fn validate_text(value: &str) -> Result<(), ValidationError> {
    if value.trim().is_empty() {
        return Err(ValidationError::Empty);
    }
    if value.chars().any(char::is_control) {
        return Err(ValidationError::ControlCharacter);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DictionaryId, ResourceRef, ValidationError};
    use serde::de::value::{Error as DeserializeError, StrDeserializer};

    #[test]
    fn dictionary_id_rejects_empty_and_control_input() {
        assert_eq!(DictionaryId::new("   "), Err(ValidationError::Empty));
        assert_eq!(DictionaryId::new("oxford\0"), Err(ValidationError::ControlCharacter));
    }

    #[test]
    fn identifier_deserialization_applies_validation() {
        let deserializer = StrDeserializer::<DeserializeError>::new("\n");

        assert!(<DictionaryId as serde::Deserialize>::deserialize(deserializer).is_err());
    }

    #[test]
    fn resource_ref_canonicalizes_windows_separators() {
        let resource = ResourceRef::new("images\\entry.png").expect("valid local resource");

        assert_eq!(resource.as_str(), "images/entry.png");
    }

    #[test]
    fn resource_ref_rejects_escape_and_remote_forms() {
        assert_eq!(
            ResourceRef::new("../private.png"),
            Err(ValidationError::ResourcePathTraversal)
        );
        assert_eq!(
            ResourceRef::new("https://example.test/image.png"),
            Err(ValidationError::ResourceScheme)
        );
        assert_eq!(
            ResourceRef::new("/etc/passwd"),
            Err(ValidationError::AbsoluteResourcePath)
        );
    }
}
