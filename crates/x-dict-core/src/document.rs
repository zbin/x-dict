//! The block model the generic HTML normalizer produces.
//!
//! Dictionaries with a typed parser answer an `EntryPresentation` instead, and
//! that is what the app renders. This model is what remains for a dictionary
//! with no parser: `normalize_mdict_html` reads its HTML into blocks, and a
//! reader that shows text rather than senses consumes it.
//!
//! It is crate-private: nothing outside `x-dict-core` builds or reads it.

use serde::{Deserialize, Serialize};
use x_dict_domain::ResourceRef;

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
