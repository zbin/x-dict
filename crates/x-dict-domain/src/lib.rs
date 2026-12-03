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

/// Identifies one of the built-in dictionary HTML style profiles.
///
/// Profiles only recognize exact element tags, classes, and ids. They are not
/// CSS and cannot execute selectors or alter the HTML security boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileId {
    /// Conservative semantic mapping for unknown dictionaries.
    Generic,
    /// Profile for Macmillan English Dictionary Online markup.
    Macmillan,
    /// Profile for New Oxford Beta V2.4 (ODECN) markup.
    Odecn,
    /// Profile for Reader's Digest Use the Right Word markup.
    ReadersDigest,
}

impl ProfileId {
    /// Returns the stable identifier used for diagnostics and configuration.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Macmillan => "macmillan",
            Self::Odecn => "odecn",
            Self::ReadersDigest => "readers_digest",
        }
    }
}

/// A semantic role that a built-in HTML profile may assign to an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HtmlSemanticRole {
    /// The primary lexical entry heading.
    Headword,
    /// Pronunciation, part-of-speech, or other compact entry metadata.
    HeaderMetadata,
    /// A primary or nested definition container.
    Sense,
    /// A source-provided sense number that the renderer replaces structurally.
    SenseLabel,
    /// A definition text block.
    Definition,
    /// An example block.
    Example,
    /// English definition or example text.
    EnglishDefinition,
    /// Chinese definition or example translation text.
    ChineseDefinition,
    /// Navigation or active-content region to remove from the article.
    Discard,
}

/// An allowed HTML tag in an exact profile matcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HtmlTag {
    /// HTML h1.
    H1,
    /// HTML h2.
    H2,
    /// HTML h3.
    H3,
    /// HTML h4.
    H4,
    /// HTML h5.
    H5,
    /// HTML h6.
    H6,
}

impl HtmlTag {
    /// Returns whether this fixed tag matches an HTML tag name.
    pub fn matches(self, tag: &str) -> bool {
        matches!(
            (self, tag),
            (Self::H1, "h1")
                | (Self::H2, "h2")
                | (Self::H3, "h3")
                | (Self::H4, "h4")
                | (Self::H5, "h5")
                | (Self::H6, "h6")
        )
    }
}

/// One exact, declarative mapping from an element identity to a semantic role.
///
/// Every specified field is required to match. `class` matches one complete
/// class token; no substring or CSS selector matching is performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HtmlRoleMatcher {
    /// Role applied when every specified element identity component matches.
    pub role: HtmlSemanticRole,
    /// Optional exact heading tag requirement.
    pub tag: Option<HtmlTag>,
    /// Optional exact element id requirement.
    pub id: Option<&'static str>,
    /// Optional exact class token requirement.
    pub class: Option<&'static str>,
}

impl HtmlRoleMatcher {
    /// Tests this fixed matcher against already tokenized element attributes.
    pub fn matches(self, tag: &str, id: Option<&str>, classes: &[String]) -> bool {
        self.tag.is_none_or(|expected| expected.matches(tag))
            && self.id.is_none_or(|expected| id.is_some_and(|actual| actual.eq_ignore_ascii_case(expected)))
            && self.class.is_none_or(|expected| classes.iter().any(|actual| actual.eq_ignore_ascii_case(expected)))
    }
}

/// A fixed, safe HTML semantic profile for a dictionary family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DictionaryStyleProfile {
    id: ProfileId,
    matchers: &'static [HtmlRoleMatcher],
}

impl DictionaryStyleProfile {
    /// The conservative fallback profile.
    pub const GENERIC: Self = Self { id: ProfileId::Generic, matchers: GENERIC_MATCHERS };
    /// The built-in Macmillan profile.
    pub const MACMILLAN: Self = Self { id: ProfileId::Macmillan, matchers: MACMILLAN_MATCHERS };
    /// The built-in New Oxford Beta V2.4 (ODECN) profile.
    pub const ODECN: Self = Self { id: ProfileId::Odecn, matchers: ODECN_MATCHERS };
    /// The built-in Reader's Digest Use the Right Word profile.
    pub const READERS_DIGEST: Self = Self {
        id: ProfileId::ReadersDigest,
        matchers: READERS_DIGEST_MATCHERS,
    };

    /// Selects a built-in profile from a catalog dictionary id and display name.
    pub fn for_dictionary(dictionary: &DictionaryMetadata) -> Self {
        let id = dictionary.id.as_str();
        let name = dictionary.name.as_str();
        if contains_case_insensitive(id, "odecn")
            || contains_case_insensitive(name, "odecn")
            || contains_case_insensitive(id, "新牛津")
            || contains_case_insensitive(name, "新牛津")
        {
            Self::ODECN
        } else if contains_case_insensitive(id, "macmillan") || contains_case_insensitive(name, "macmillan") {
            Self::MACMILLAN
        } else if [id, name].into_iter().any(|value| {
            contains_case_insensitive(value, "reader") && contains_case_insensitive(value, "digest")
        }) {
            Self::READERS_DIGEST
        } else {
            Self::GENERIC
        }
    }

    /// Returns this profile's stable id.
    pub const fn id(self) -> ProfileId {
        self.id
    }

    /// Returns whether the element has the requested semantic role.
    pub fn matches(self, role: HtmlSemanticRole, tag: &str, id: Option<&str>, classes: &[String]) -> bool {
        self.matchers.iter().any(|matcher| matcher.role == role && matcher.matches(tag, id, classes))
    }
}

impl Default for DictionaryStyleProfile {
    fn default() -> Self {
        Self::GENERIC
    }
}

const fn matcher(role: HtmlSemanticRole, tag: Option<HtmlTag>, id: Option<&'static str>, class: Option<&'static str>) -> HtmlRoleMatcher {
    HtmlRoleMatcher { role, tag, id, class }
}

const GENERIC_MATCHERS: &[HtmlRoleMatcher] = &[
    matcher(HtmlSemanticRole::Headword, Some(HtmlTag::H1), None, None),
    matcher(HtmlSemanticRole::Headword, None, Some("headword"), None),
    matcher(HtmlSemanticRole::Headword, None, None, Some("headword")),
    matcher(HtmlSemanticRole::Headword, None, None, Some("entry-headword")),
    matcher(HtmlSemanticRole::Headword, None, None, Some("head-word")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("phonetic")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("pronunciation")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("pron")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("ipa")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("pos")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("part-of-speech")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("sense")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("senses")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("definition")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("meaning")),
    matcher(HtmlSemanticRole::SenseLabel, None, None, Some("sense-number")),
    matcher(HtmlSemanticRole::SenseLabel, None, None, Some("sense-label")),
    matcher(HtmlSemanticRole::SenseLabel, None, None, Some("sense-numbering")),
    matcher(HtmlSemanticRole::Example, None, None, Some("example")),
    matcher(HtmlSemanticRole::Example, None, None, Some("eg")),
    matcher(HtmlSemanticRole::Example, None, None, Some("ex")),
];

const MACMILLAN_MATCHERS: &[HtmlRoleMatcher] = GENERIC_MATCHERS;

const READERS_DIGEST_MATCHERS: &[HtmlRoleMatcher] = &[
    matcher(HtmlSemanticRole::Headword, None, None, Some("hw")),
];

const ODECN_MATCHERS: &[HtmlRoleMatcher] = &[
    matcher(HtmlSemanticRole::Headword, None, None, Some("headword")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("pron")),
    matcher(HtmlSemanticRole::HeaderMetadata, None, None, Some("pos")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("item_with_num")),
    matcher(HtmlSemanticRole::Sense, None, None, Some("sub_defs")),
    matcher(HtmlSemanticRole::SenseLabel, None, None, Some("snum")),
    matcher(HtmlSemanticRole::SenseLabel, None, None, Some("ssnum")),
    matcher(HtmlSemanticRole::Definition, None, None, Some("odef")),
    matcher(HtmlSemanticRole::Definition, None, None, Some("def")),
    matcher(HtmlSemanticRole::Example, None, None, Some("example")),
    matcher(HtmlSemanticRole::EnglishDefinition, None, None, Some("en")),
    matcher(HtmlSemanticRole::ChineseDefinition, None, None, Some("cn")),
    matcher(HtmlSemanticRole::Discard, None, None, Some("ranks")),
];

fn contains_case_insensitive(value: &str, needle: &str) -> bool {
    value.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

/// A renderer-independent, native presentation for a structured dictionary entry.
///
/// This preserves the semantic structure of dictionary families such as ODECN
/// without exposing their source HTML to a renderer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EntryPresentation {
    header: EntryHeader,
    senses: Vec<PresentedSense>,
    secondary_sections: Vec<SecondarySection>,
}

impl EntryPresentation {
    /// Creates a native entry presentation from its lexical header and sections.
    pub fn new(
        header: EntryHeader,
        senses: Vec<PresentedSense>,
        secondary_sections: Vec<SecondarySection>,
    ) -> Self {
        Self { header, senses, secondary_sections }
    }

    /// Returns the entry's lexical header.
    pub fn header(&self) -> &EntryHeader {
        &self.header
    }

    /// Returns primary senses in source order.
    pub fn senses(&self) -> &[PresentedSense] {
        &self.senses
    }

    /// Returns secondary sections in source order.
    pub fn secondary_sections(&self) -> &[SecondarySection] {
        &self.secondary_sections
    }

    /// Uses the resolved index key when the source omits a displayed headword.
    pub fn with_headword_fallback(mut self, headword: &str) -> Self {
        if self.header.headword.trim().is_empty() {
            self.header.headword = headword.to_owned();
        }
        self
    }
}

/// The lexical header of a native entry presentation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EntryHeader {
    headword: String,
    phonetic: Option<String>,
    part_of_speech: Option<String>,
    inflections: Vec<String>,
}

impl EntryHeader {
    /// Creates a lexical header.
    pub fn new(
        headword: impl Into<String>,
        phonetic: Option<String>,
        part_of_speech: Option<String>,
        inflections: Vec<String>,
    ) -> Self {
        Self { headword: headword.into(), phonetic, part_of_speech, inflections }
    }

    /// Returns the displayed headword.
    pub fn headword(&self) -> &str {
        &self.headword
    }

    /// Returns the phonetic transcription when supplied by the source.
    pub fn phonetic(&self) -> Option<&str> {
        self.phonetic.as_deref()
    }

    /// Returns the part-of-speech label when supplied by the source.
    pub fn part_of_speech(&self) -> Option<&str> {
        self.part_of_speech.as_deref()
    }

    /// Returns inflections in source order.
    pub fn inflections(&self) -> &[String] {
        &self.inflections
    }
}

/// One primary or nested dictionary sense in a native entry presentation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PresentedSense {
    marker: String,
    english_definition: String,
    chinese_definition: String,
    examples: Vec<PresentedExample>,
    children: Vec<PresentedSense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part_of_speech: Option<String>,
}

impl PresentedSense {
    /// Creates a presented sense with its source marker and bilingual content.
    pub fn new(
        marker: impl Into<String>,
        english_definition: impl Into<String>,
        chinese_definition: impl Into<String>,
        examples: Vec<PresentedExample>,
        children: Vec<PresentedSense>,
    ) -> Self {
        Self {
            marker: marker.into(),
            english_definition: english_definition.into(),
            chinese_definition: chinese_definition.into(),
            examples,
            children,
            part_of_speech: None,
        }
    }

    /// Returns the source-provided sense marker.
    pub fn marker(&self) -> &str {
        &self.marker
    }

    /// Sets a marker supplied by an enclosing source group.
    pub fn with_marker(mut self, marker: String) -> Self {
        self.marker = marker;
        self
    }

    /// Marks the first sense under a source-provided part-of-speech heading.
    pub fn with_part_of_speech(mut self, part: String) -> Self {
        self.part_of_speech = Some(part);
        self
    }

    /// Returns the part of speech when this sense begins a new group.
    pub fn part_of_speech(&self) -> Option<&str> {
        self.part_of_speech.as_deref()
    }

    /// Returns the English definition text.
    pub fn english_definition(&self) -> &str {
        &self.english_definition
    }

    /// Returns the Chinese definition text.
    pub fn chinese_definition(&self) -> &str {
        &self.chinese_definition
    }

    /// Returns examples in source order.
    pub fn examples(&self) -> &[PresentedExample] {
        &self.examples
    }

    /// Returns nested senses in source order.
    pub fn children(&self) -> &[PresentedSense] {
        &self.children
    }

    /// Adds source siblings belonging to this sense's hierarchy.
    pub fn extend_children(&mut self, children: impl IntoIterator<Item = PresentedSense>) {
        self.children.extend(children);
    }
}

/// One bilingual example belonging to a presented sense.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PresentedExample {
    english: String,
    chinese: String,
}

impl PresentedExample {
    /// Creates a bilingual example.
    pub fn new(english: impl Into<String>, chinese: impl Into<String>) -> Self {
        Self { english: english.into(), chinese: chinese.into() }
    }

    /// Returns the English example text.
    pub fn english(&self) -> &str {
        &self.english
    }

    /// Returns the Chinese example text.
    pub fn chinese(&self) -> &str {
        &self.chinese
    }
}

/// A phrase heading and its senses, outside the primary sense hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentedPhrase {
    title: String,
    senses: Vec<PresentedSense>,
}

impl PresentedPhrase {
    /// Creates a phrase in a secondary section.
    pub fn new(title: String, senses: Vec<PresentedSense>) -> Self {
        Self { title, senses }
    }

    /// Returns the phrase as the dictionary prints it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the phrase's senses in source order.
    pub fn senses(&self) -> &[PresentedSense] {
        &self.senses
    }
}

/// A displayed reference to another local dictionary lookup key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTerm {
    /// Wording shown in the source.
    pub label: String,
    /// The decoded dictionary lookup key.
    pub target: String,
}

/// A source-order section outside the primary sense hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SecondarySection {
    heading: String,
    content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    phrases: Vec<PresentedPhrase>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<RelatedTerm>,
}

impl SecondarySection {
    /// Creates a secondary section.
    pub fn new(heading: impl Into<String>, content: impl Into<String>) -> Self {
        Self { heading: heading.into(), content: content.into(), ..Self::default() }
    }

    /// Creates a phrase group with a plain-text representation for text readers.
    pub fn from_phrases(heading: impl Into<String>, phrases: Vec<PresentedPhrase>) -> Self {
        let mut content = String::new();
        for (index, phrase) in phrases.iter().enumerate() {
            if index > 0 {
                content.push_str("\n\n");
            }
            content.push_str(phrase.title());
            for sense in phrase.senses() {
                append_phrase_sense(&mut content, sense, 1);
            }
        }
        Self { heading: heading.into(), content, phrases, ..Self::default() }
    }

    /// Creates a group of individual references for native and text readers.
    pub fn from_links(heading: impl Into<String>, links: Vec<RelatedTerm>) -> Self {
        let content = links.iter().map(|link| link.label.as_str()).collect::<Vec<_>>().join(", ");
        Self { heading: heading.into(), content, links, ..Self::default() }
    }

    /// Returns the section heading.
    pub fn heading(&self) -> &str {
        &self.heading
    }

    /// Returns the section text.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Returns the structured phrases when the parser recognizes a phrase group.
    pub fn phrases(&self) -> &[PresentedPhrase] {
        &self.phrases
    }

    /// Returns explicit entry links in source order.
    pub fn links(&self) -> &[RelatedTerm] {
        &self.links
    }
}

fn append_phrase_sense(output: &mut String, sense: &PresentedSense, depth: usize) {
    let indent = "  ".repeat(depth);
    let mut lines = [sense.english_definition(), sense.chinese_definition()]
        .into_iter()
        .filter(|line| !line.is_empty());
    if let Some(first) = lines.next() {
        output.push('\n');
        output.push_str(&indent);
        if !sense.marker().is_empty() {
            output.push_str(sense.marker());
            output.push(' ');
        }
        output.push_str(first);
    }
    for line in lines {
        output.push('\n');
        output.push_str(&indent);
        output.push_str(line);
    }
    for example in sense.examples() {
        for line in [example.english(), example.chinese()].into_iter().filter(|line| !line.is_empty()) {
            output.push('\n');
            output.push_str(&indent);
            output.push_str("  ");
            output.push_str(line);
        }
    }
    for child in sense.children() {
        append_phrase_sense(output, child, depth + 1);
    }
}

/// The renderer-ready representation selected for a dictionary entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresentationEntry {
    /// Native, structured content for a dictionary family with a typed parser.
    Native(EntryPresentation),
    /// Sanitized HTML for dictionary families that use the generic text reader.
    Html(HtmlArticle),
}

/// Renderer-ready HTML for one dictionary entry.
///
/// `body_html` is sanitized by the core before it reaches a renderer. The
/// domain model intentionally does not parse HTML or perform resource I/O.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HtmlArticle {
    /// Sanitized article body containing only the supported HTML subset.
    pub body_html: String,
    /// Stable identity of the source entry instance.
    pub entry_id: String,
}

impl HtmlArticle {
    /// Creates a renderer-ready article with a validated entry identity.
    pub fn new(
        body_html: impl Into<String>,
        entry_id: impl Into<String>,
    ) -> Result<Self, ValidationError> {
        let entry_id = entry_id.into();
        validate_text(&entry_id)?;
        Ok(Self { body_html: body_html.into(), entry_id })
    }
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
    use super::{DictionaryId, DictionaryMetadata, DictionaryStyleProfile, EntryHeader, EntryPresentation,
        HtmlArticle, PresentationEntry, PresentedExample, PresentedSense, ProfileId, ResourceRef,
        SecondarySection, ValidationError};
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

    #[test]
    fn html_article_validates_entry_identity() {
        let article = HtmlArticle::new("<p>meaning</p>", "entry-42").expect("valid article");

        assert_eq!(article.body_html, "<p>meaning</p>");
        assert_eq!(article.entry_id, "entry-42");
        assert_eq!(HtmlArticle::new("", "\n"), Err(ValidationError::Empty));
    }

    #[test]
    fn selects_only_known_builtin_profiles() {
        let odecn = DictionaryMetadata {
            id: DictionaryId::new("ODECN-2.4").expect("valid id"),
            name: "新牛津 Beta V2.4".to_owned(),
        };
        let macmillan = DictionaryMetadata {
            id: DictionaryId::new("dictionary-1").expect("valid id"),
            name: "Macmillan Dictionary".to_owned(),
        };
        let generic = DictionaryMetadata {
            id: DictionaryId::new("dictionary-2").expect("valid id"),
            name: "Other Dictionary".to_owned(),
        };

        assert_eq!(DictionaryStyleProfile::for_dictionary(&odecn).id(), ProfileId::Odecn);
        assert_eq!(DictionaryStyleProfile::for_dictionary(&macmillan).id(), ProfileId::Macmillan);
        assert_eq!(DictionaryStyleProfile::for_dictionary(&generic).id(), ProfileId::Generic);
    }

    #[test]
    fn native_presentation_serializes_without_losing_semantic_structure() {
        let presentation = EntryPresentation::new(
            EntryHeader::new("run", Some("rʌn".to_owned()), Some("verb".to_owned()), vec!["runs".to_owned()]),
            vec![PresentedSense::new(
                "1",
                "move quickly",
                "快速移动",
                vec![PresentedExample::new("Run for it", "快跑")],
                vec![PresentedSense::new("a", "operate", "运转", Vec::new(), Vec::new())],
            )],
            vec![SecondarySection::new("Usage", "often with an adverb")],
        );

        let encoded = serde_json::to_string(&PresentationEntry::Native(presentation.clone()))
            .expect("presentation is serializable");
        let decoded: PresentationEntry = serde_json::from_str(&encoded)
            .expect("presentation is deserializable");

        assert_eq!(decoded, PresentationEntry::Native(presentation));
    }
}
