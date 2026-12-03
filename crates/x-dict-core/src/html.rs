//! Tolerant, dependency-free-at-the-API HTML normalization for dictionary records.
//!
//! The parser uses `html5ever` only as an HTML tokenizer/tree builder. It never
//! evaluates scripts, resolves links, fetches resources, or interprets CSS.


use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use crate::document::{
    DefinitionBlock, DefinitionDocument, Example, Headword, Inline, ListItem, Sense, Table,
    TableCell, TableRow,
};
use x_dict_domain::{
    DictionaryId, DictionaryMetadata, DictionaryStyleProfile, EntryHeader, EntryPresentation,
    HtmlArticle, HtmlSemanticRole, PresentationEntry, PresentedExample, PresentedPhrase,
    PresentedSense, ResourceRef, SecondarySection,
};

/// Converts raw dictionary HTML into a renderer-ready, platform-independent article.
///
/// The resulting HTML contains only the subset used by the native `TextView`
/// reader. Scripts, CSS, active content, event attributes, and unsupported
/// attributes are omitted. Local image references are validated as
/// [`ResourceRef`] values and rewritten to `xdict://resource` URIs. Local entry
/// links are rewritten to `xdict://entry` URIs; all other links are flattened to
/// their readable contents.
pub fn sanitize_html_article(
    html: &str,
    dictionary_id: &DictionaryId,
    entry_id: impl Into<String>,
) -> HtmlArticle {
    sanitize_html_article_with_profile(html, dictionary_id, entry_id, DictionaryStyleProfile::GENERIC)
}

/// Sanitizes an article using the built-in profile selected for its catalog dictionary.
pub fn sanitize_html_article_for_dictionary(
    html: &str,
    dictionary: &DictionaryMetadata,
    entry_id: impl Into<String>,
) -> HtmlArticle {
    sanitize_html_article_with_profile(
        html,
        &dictionary.id,
        entry_id,
        DictionaryStyleProfile::for_dictionary(dictionary),
    )
}

/// Sanitizes an article with a fixed, declarative built-in profile.
///
/// The profile only classifies trusted built-in tag, id, and class tokens. It
/// never permits source attributes, CSS, selectors, or additional resources.
pub fn sanitize_html_article_with_profile(
    html: &str,
    dictionary_id: &DictionaryId,
    entry_id: impl Into<String>,
    profile: DictionaryStyleProfile,
) -> HtmlArticle {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    sanitize_article_document(&dom.document, dictionary_id, entry_id.into(), profile)
}

fn sanitize_article_document(
    document: &Handle,
    dictionary_id: &DictionaryId,
    entry_id: String,
    profile: DictionaryStyleProfile,
) -> HtmlArticle {
    let mut sections = ArticleSections {
        expected_headword: entry_id.clone(),
        profile,
        has_primary_entry_heading: contains_primary_entry_heading(document, &entry_id, profile),
        ..ArticleSections::default()
    };
    sanitize_article_children(document, dictionary_id, &mut sections);
    HtmlArticle { body_html: sections.finish(), entry_id }
}

/// Semantic buckets used to put dictionary metadata behind the first definition
/// while keeping a compact, readable lexical header.
#[derive(Default)]
struct ArticleSections {
    headword: String,
    header_metadata: String,
    body: String,
    deferred: String,
    seen_definition: bool,
    star_group: String,
    has_primary_entry_heading: bool,
    expected_headword: String,
    profile: DictionaryStyleProfile,
}

impl ArticleSections {
    fn finish(self) -> String {
        let mut output = String::new();
        let headword = if self.headword.is_empty() && self.has_primary_entry_heading { self.expected_headword } else { self.headword };
        if !headword.is_empty() {
            output.push_str("<h1>");
            escape_html(&headword, &mut output);
            output.push_str("</h1>");
            if !self.header_metadata.is_empty() || !self.star_group.is_empty() {
                output.push_str("<p><small>");
                escape_html(&self.header_metadata, &mut output);
                if !self.header_metadata.is_empty() && !self.star_group.is_empty() {
                    output.push(' ');
                }
                escape_html(&self.star_group, &mut output);
                output.push_str("</small></p>");
            }
        }
        output.push_str(&self.body);
        output.push_str(&self.deferred);
        output
    }

    fn append_header_metadata(&mut self, value: &str) {
        let value = normalize_text(value);
        if value.is_empty() || self.header_metadata.split_whitespace().any(|item| item == value) {
            return;
        }
        if !self.header_metadata.is_empty() {
            self.header_metadata.push(' ');
        }
        self.header_metadata.push_str(&value);
    }

    fn append_stars(&mut self, value: &str) {
        let stars: String = value.chars().filter(|character| matches!(character, '★' | '☆' | '✩' | '✪' | '*')).collect();
        if stars.is_empty() || self.star_group.contains(&stars) {
            return;
        }
        self.star_group.push_str(&stars);
    }
}

fn profile_discards_tag(profile: DictionaryStyleProfile, tag: &str) -> bool {
    profile == DictionaryStyleProfile::ODECN
        && matches!(tag, "rank" | "ranks" | "ri" | "ra" | "frq" | "dp" | "cpt" | "itb" | "ib")
}

fn is_odecn_role(
    profile: DictionaryStyleProfile,
    role: HtmlSemanticRole,
    tag: &str,
    handle: &Handle,
    classes: &[String],
) -> bool {
    profile == DictionaryStyleProfile::ODECN
        && matches_profile_role(profile, role, tag, handle, classes)
}

fn odecn_sense_list_type(handle: &Handle) -> Option<&'static str> {
    handle.children.borrow().iter().find_map(|child| {
        let (tag, classes) = element_info(child)?;
        is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::SenseLabel, &tag, child, &classes)
            .then(|| text_content(child))
            .filter(|label| label.chars().next().is_some_and(char::is_alphabetic))
            .map(|_| "a")
    })
}

/// ODECN uses source-only custom elements and CSS classes to lay out sense
/// numbers, bilingual definitions, and examples. Render those semantics into
/// the small HTML subset understood by `TextView` rather than preserving its
/// layout wrappers.
fn sanitize_odecn_sense_list(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    output.push_str("<ol");
    if let Some(list_type) = odecn_sense_list_type(handle) {
        output.push_str(" type=\"");
        output.push_str(list_type);
        output.push('\"');
    }
    output.push('>');

    let mut item_open = false;
    for child in handle.children.borrow().iter() {
        let Some((tag, classes)) = element_info(child) else {
            continue;
        };
        if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::SenseLabel, &tag, child, &classes) {
            if item_open {
                output.push_str("</li>");
            }
            output.push_str("<li>");
            item_open = true;
            continue;
        }
        if !item_open {
            output.push_str("<li>");
            item_open = true;
        }
        sanitize_odecn_sense_content(child, dictionary_id, output);
    }
    if item_open {
        output.push_str("</li>");
    }
    output.push_str("</ol>");
}

fn sanitize_odecn_definition(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    output.push_str("<section>");
    if find_first_class(handle, "en").is_some() || find_first_class(handle, "cn").is_some() {
        sanitize_odecn_definition_children(handle, dictionary_id, output);
    } else {
        output.push_str("<p>");
        sanitize_odecn_inline_children(handle, dictionary_id, output);
        output.push_str("</p>");
    }
    output.push_str("</section>");
}

fn sanitize_odecn_definition_children(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    for child in handle.children.borrow().iter() {
        let Some((tag, classes)) = element_info(child) else {
            continue;
        };
        if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::EnglishDefinition, &tag, child, &classes)
            || is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::ChineseDefinition, &tag, child, &classes)
        {
            output.push_str("<p>");
            sanitize_odecn_inline_children(child, dictionary_id, output);
            output.push_str("</p>");
        } else {
            sanitize_odecn_definition_children(child, dictionary_id, output);
        }
    }
}

fn sanitize_odecn_example(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    output.push_str("<blockquote>");
    output.push_str("<p>");
    sanitize_odecn_example_english(handle, dictionary_id, output);
    output.push_str("</p>");
    for child in handle.children.borrow().iter() {
        sanitize_odecn_example_chinese(child, dictionary_id, output);
    }
    output.push_str("</blockquote>");
}

fn sanitize_odecn_example_english(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    for child in handle.children.borrow().iter() {
        let Some((tag, classes)) = element_info(child) else {
            if let NodeData::Text { contents } = &child.data {
                escape_html(contents.borrow().as_ref(), output);
            }
            continue;
        };
        if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::ChineseDefinition, &tag, child, &classes) {
            continue;
        }
        if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::EnglishDefinition, &tag, child, &classes) {
            sanitize_odecn_inline_children(child, dictionary_id, output);
        } else {
            sanitize_odecn_inline(child, dictionary_id, output);
        }
    }
}

fn sanitize_odecn_example_chinese(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    let Some((tag, classes)) = element_info(handle) else {
        return;
    };
    if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::ChineseDefinition, &tag, handle, &classes) {
        output.push_str("<p>");
        sanitize_odecn_inline_children(handle, dictionary_id, output);
        output.push_str("</p>");
    } else {
        for child in handle.children.borrow().iter() {
            sanitize_odecn_example_chinese(child, dictionary_id, output);
        }
    }
}

fn sanitize_odecn_sense_content(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    let Some((tag, classes)) = element_info(handle) else {
        return;
    };
    if profile_discards_tag(DictionaryStyleProfile::ODECN, &tag)
        || is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::Discard, &tag, handle, &classes)
        || is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::SenseLabel, &tag, handle, &classes)
    {
        return;
    }
    if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::Definition, &tag, handle, &classes) {
        sanitize_odecn_definition(handle, dictionary_id, output);
    } else if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::Example, &tag, handle, &classes) {
        sanitize_odecn_example(handle, dictionary_id, output);
    } else if is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::Sense, &tag, handle, &classes) {
        sanitize_odecn_sense_list(handle, dictionary_id, output);
    } else {
        for child in handle.children.borrow().iter() {
            sanitize_odecn_sense_content(child, dictionary_id, output);
        }
    }
}

fn sanitize_odecn_inline_children(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    for child in handle.children.borrow().iter() {
        sanitize_odecn_inline(child, dictionary_id, output);
    }
}

fn sanitize_odecn_inline(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => escape_html(contents.borrow().as_ref(), output),
        NodeData::Element { .. } => {
            let Some((tag, _)) = element_info(handle) else {
                return;
            };
            if DISCARDED_SUBTREES.contains(&tag.as_str()) || tag == "head" || tag == "title" {
                return;
            }
            if tag == "a" || tag == "img" {
                sanitize_element(handle, dictionary_id, output);
            } else if matches!(tag.as_str(), "b" | "code" | "em" | "i" | "s" | "small" | "span" | "strong" | "sub" | "sup" | "u") {
                write_article_tag(handle, &tag, output);
                sanitize_odecn_inline_children(handle, dictionary_id, output);
                output.push_str("</");
                output.push_str(&tag);
                output.push('>');
            } else {
                sanitize_odecn_inline_children(handle, dictionary_id, output);
            }
        }
        _ => sanitize_odecn_inline_children(handle, dictionary_id, output),
    }
}
fn semantic_output_tag(profile: DictionaryStyleProfile, tag: &str, handle: &Handle, classes: &[String]) -> String {
    if profile == DictionaryStyleProfile::ODECN
        && tag == "span"
        && (matches_profile_role(profile, HtmlSemanticRole::EnglishDefinition, tag, handle, classes)
            || matches_profile_role(profile, HtmlSemanticRole::ChineseDefinition, tag, handle, classes))
    {
        "p".to_owned()
    } else {
        tag.to_owned()
    }
}

fn contains_primary_entry_heading(handle: &Handle, expected_headword: &str, profile: DictionaryStyleProfile) -> bool {
    element_info(handle).is_some_and(|(tag, classes)| {
        is_primary_entry_heading(&tag, &classes, handle, &headword_text(handle), expected_headword, profile)
    }) || handle.children.borrow().iter().any(|child| contains_primary_entry_heading(child, expected_headword, profile))
}

fn contains_image(handle: &Handle) -> bool {
    element_info(handle).is_some_and(|(tag, _)| tag == "img") || handle.children.borrow().iter().any(contains_image)
}

fn contains_anchor(handle: &Handle) -> bool {
    element_info(handle).is_some_and(|(tag, _)| tag == "a") || handle.children.borrow().iter().any(contains_anchor)
}

fn sanitize_article_children(handle: &Handle, dictionary_id: &DictionaryId, sections: &mut ArticleSections) {
    for child in handle.children.borrow().iter() {
        sanitize_article_node(child, dictionary_id, sections);
    }
}

fn sanitize_article_node(handle: &Handle, dictionary_id: &DictionaryId, sections: &mut ArticleSections) {
    match &handle.data {
        NodeData::Text { contents } => escape_html(contents.borrow().as_ref(), &mut sections.body),
        NodeData::Element { .. } => sanitize_article_element(handle, dictionary_id, sections),
        _ => sanitize_article_children(handle, dictionary_id, sections),
    }
}

fn sanitize_article_element(handle: &Handle, dictionary_id: &DictionaryId, sections: &mut ArticleSections) {
    let Some((tag, classes)) = element_info(handle) else {
        return;
    };
    if DISCARDED_SUBTREES.contains(&tag.as_str()) || tag == "head" || tag == "title" {
        return;
    }
    if tag == "p" && handle.children.borrow().iter().all(|child| {
        matches!(&child.data, NodeData::Text { contents } if contents.borrow().trim().is_empty())
            || matches!(&child.data, NodeData::Comment { .. })
    }) {
        return;
    }
    if profile_discards_tag(sections.profile, &tag)
        || is_discarded_article_section(handle, &classes)
        || matches_profile_role(sections.profile, HtmlSemanticRole::Discard, &tag, handle, &classes)
    {
        return;
    }
    if is_deferred_article_section(handle, &tag, &classes) {
        sanitize_deferred_node(handle, dictionary_id, &mut sections.deferred);
        return;
    }
    let text = if sections.profile == DictionaryStyleProfile::ODECN {
        odecn_headword_text(handle)
    } else {
        headword_text(handle)
    };
    if sections.headword.is_empty()
        && is_primary_entry_heading(&tag, &classes, handle, &text, &sections.expected_headword, sections.profile)
    {
        sections.headword = text;
        collect_header_metadata(handle, sections);
        return;
    }
    if sections.headword.is_empty() && sections.has_primary_entry_heading && (is_heading(&tag) || classes.iter().any(|class| is_headword_class(class))) { return; }
    if sections.has_primary_entry_heading && !sections.seen_definition {
        if classes.iter().any(|class| is_star_class(class)) {
            sections.append_stars(&text_content(handle));
            return;
        }
        if !sections.headword.is_empty()
            && (matches_profile_role(sections.profile, HtmlSemanticRole::HeaderMetadata, &tag, handle, &classes)
                || classes.iter().any(|class| is_header_metadata_class(class)))
        {
            sections.append_header_metadata(&text_content(handle));
            return;
        }
    }
    if sections.profile == DictionaryStyleProfile::ODECN
        && (is_odecn_role(sections.profile, HtmlSemanticRole::Sense, &tag, handle, &classes)
            || is_odecn_role(sections.profile, HtmlSemanticRole::Definition, &tag, handle, &classes)
            || is_odecn_role(sections.profile, HtmlSemanticRole::Example, &tag, handle, &classes))
    {
        sections.seen_definition = true;
        if is_odecn_role(sections.profile, HtmlSemanticRole::Sense, &tag, handle, &classes) {
            sanitize_odecn_sense_list(handle, dictionary_id, &mut sections.body);
        } else if is_odecn_role(sections.profile, HtmlSemanticRole::Definition, &tag, handle, &classes) {
            sanitize_odecn_definition(handle, dictionary_id, &mut sections.body);
        } else {
            sanitize_odecn_example(handle, dictionary_id, &mut sections.body);
        }
        return;
    }
    if tag == "a" {
        if contains_image(handle) {
            sanitize_deferred_node(handle, dictionary_id, &mut sections.deferred);
        } else {
            // Inline links belong with their surrounding text, even in entries
            // that consist entirely of cross-references and have no definition.
            sanitize_element(handle, dictionary_id, &mut sections.body);
        }
        return;
    }

    if matches_profile_role(sections.profile, HtmlSemanticRole::SenseLabel, &tag, handle, &classes)
        || classes.iter().any(|class| is_sense_label_class(class))
    {
        return;
    }
    if tag == "img" {
        if !sections.has_primary_entry_heading || sections.seen_definition {
            if !is_decorative_audio_image(handle, &classes) { sanitize_element(handle, dictionary_id, &mut sections.body); }
        } else if !is_decorative_audio_image(handle, &classes) {
            sanitize_deferred_node(handle, dictionary_id, &mut sections.deferred);
        }
        return;
    }
    if sections.has_primary_entry_heading && !sections.seen_definition && !is_sense_class(&classes) && matches!(tag.as_str(), "ul" | "ol" | "table") {
        sanitize_deferred_node(handle, dictionary_id, &mut sections.deferred);
        return;
    }

    // Dictionary files frequently use otherwise unstyled div/span wrappers.
    if !sections.seen_definition && tag == "li" && contains_anchor(handle) {
        sanitize_deferred_node(handle, dictionary_id, &mut sections.deferred);
        return;
    }
    if matches_profile_role(sections.profile, HtmlSemanticRole::Sense, &tag, handle, &classes)
        || matches_profile_role(sections.profile, HtmlSemanticRole::Definition, &tag, handle, &classes)
        || matches_profile_role(sections.profile, HtmlSemanticRole::EnglishDefinition, &tag, handle, &classes)
        || matches_profile_role(sections.profile, HtmlSemanticRole::ChineseDefinition, &tag, handle, &classes)
        || is_sense_class(&classes)
        || matches!(tag.as_str(), "p" | "dd" | "li")
    {
        sections.seen_definition = true;
    }
    let output_tag = semantic_output_tag(sections.profile, &tag, handle, &classes);
    if !ARTICLE_TAGS.contains(&output_tag.as_str()) {
        sanitize_article_children(handle, dictionary_id, sections);
        return;
    }
    write_article_tag(handle, &output_tag, &mut sections.body);
    if !VOID_TAGS.contains(&output_tag.as_str()) {
        sanitize_article_children(handle, dictionary_id, sections);
        sections.body.push_str("</");
        sections.body.push_str(&output_tag);
        sections.body.push('>');
    }
}

fn write_article_tag(handle: &Handle, tag: &str, output: &mut String) {
    output.push('<');
    output.push_str(tag);
    if matches!(tag, "td" | "th") {
        write_positive_integer_attribute(handle, "colspan", output);
        write_positive_integer_attribute(handle, "rowspan", output);
    }
    output.push('>');
}

fn collect_header_metadata(handle: &Handle, sections: &mut ArticleSections) {
    let Some((tag, classes)) = element_info(handle) else {
        return;
    };
    if classes.iter().any(|class| is_star_class(class)) {
        sections.append_stars(&text_content(handle));
        return;
    }
    if matches_profile_role(sections.profile, HtmlSemanticRole::HeaderMetadata, &tag, handle, &classes)
        || classes.iter().any(|class| is_header_metadata_class(class))
    {
        sections.append_header_metadata(&text_content(handle));
        return;
    }
    for child in handle.children.borrow().iter() {
        collect_header_metadata(child, sections);
    }
}

fn is_discarded_article_section(handle: &Handle, classes: &[String]) -> bool {
    has_id(handle, &["menu", "head-info", "headinfo"])
        || classes.iter().any(|class| matches!(class.as_str(), "menu" | "head-info" | "headinfo"))
        || is_dictionary_audio_icon(classes)
}

fn is_dictionary_audio_icon(classes: &[String]) -> bool {
    crate::entry::COBUILD_AUDIO_ICONS.iter().any(|class| has_class(classes, class))
}

fn is_deferred_article_section(handle: &Handle, tag: &str, classes: &[String]) -> bool {
    has_id(handle, &["relatedentries", "related-entries", "related_entries", "browselist", "phrases-container", "phrases_container", "phrases", "phrasal-verbs-container", "phrasal_verbs_container"])
        || classes.iter().any(|class| is_source_class(class) || is_related_words_class(class) || is_word_form_class(class) || is_phrase_section_class(class))
        || (tag == "table" && classes.iter().any(|class| is_word_form_class(class)))
}
fn is_decorative_audio_image(handle: &Handle, classes: &[String]) -> bool {
    if attribute(handle, "alt").is_some_and(|value| !value.trim().is_empty()) {
        return false;
    }
    let source = attribute(handle, "src").unwrap_or_default().to_ascii_lowercase();
    classes.iter().any(|class| class.contains("audio") || class.contains("sound") || class.contains("speaker"))
        || source.contains("speaker") || source.contains("sound") || source.contains("audio")
}

fn sanitize_deferred_children(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    for child in handle.children.borrow().iter() {
        sanitize_deferred_node(child, dictionary_id, output);
    }
}

/// Deferred source and related-word regions cannot introduce a second primary
/// heading after the definition. They retain their readable content but any
/// source heading becomes a secondary heading.
fn sanitize_deferred_node(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => escape_html(contents.borrow().as_ref(), output),
        NodeData::Element { .. } => {
            let Some((tag, classes)) = element_info(handle) else {
                return;
            };
            if DISCARDED_SUBTREES.contains(&tag.as_str()) || tag == "head" || tag == "title" || is_dictionary_audio_icon(&classes) {
                return;
            }
            if tag == "img" || tag == "a" {
                sanitize_element(handle, dictionary_id, output);
                return;
            }
            if tag == "html" || tag == "body" || !ARTICLE_TAGS.contains(&tag.as_str()) {
                sanitize_deferred_children(handle, dictionary_id, output);
                return;
            }
            let tag = if is_heading(&tag) { "h2" } else { tag.as_str() };
            write_article_tag(handle, tag, output);
            if !VOID_TAGS.contains(&tag) {
                sanitize_deferred_children(handle, dictionary_id, output);
                output.push_str("</");
                output.push_str(tag);
                output.push('>');
            }
        }
        _ => sanitize_deferred_children(handle, dictionary_id, output),
    }
}

pub(crate) const DISCARDED_SUBTREES: &[&str] = &[
    "applet", "audio", "base", "canvas", "embed", "form", "frame", "frameset", "iframe", "link",
    "meta", "noscript", "object", "script", "source", "style", "svg", "template", "track", "video",
];

const ARTICLE_TAGS: &[&str] = &[
    "article", "b", "blockquote", "br", "code", "dd", "div", "dl", "dt", "em", "figcaption", "figure",
    "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "li", "ol", "p", "pre", "s", "section",
    "small", "span", "strong", "sub", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr",
    "u", "ul",
];

const VOID_TAGS: &[&str] = &["br", "hr", "img"];

fn sanitize_children(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    for child in handle.children.borrow().iter() {
        sanitize_node(child, dictionary_id, output);
    }
}

fn sanitize_node(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => escape_html(contents.borrow().as_ref(), output),
        NodeData::Element { .. } => sanitize_element(handle, dictionary_id, output),
        _ => sanitize_children(handle, dictionary_id, output),
    }
}

fn sanitize_element(handle: &Handle, dictionary_id: &DictionaryId, output: &mut String) {
    let Some((tag, classes)) = element_info(handle) else {
        return;
    };
    if DISCARDED_SUBTREES.contains(&tag.as_str()) || tag == "head" || tag == "title" || is_dictionary_audio_icon(&classes) {
        return;
    }
    if tag == "img" {
        if let Some(resource) = attribute(handle, "src").and_then(|source| ResourceRef::new(source).ok()) {
            output.push_str("<img src=\"");
            write_resource_uri(dictionary_id, &resource, output);
            output.push('\"');
            write_text_attribute(handle, "alt", output);
            write_text_attribute(handle, "title", output);
            output.push('>');
        }
        return;
    }
    if tag == "a" {
        if let Some(target) = attribute(handle, "href").and_then(|href| parse_entry_href(&href)) {
            output.push_str("<a href=\"xdict://entry?query=");
            percent_encode(&target, output, false);
            output.push('\"');
            write_text_attribute(handle, "title", output);
            output.push('>');
            sanitize_children(handle, dictionary_id, output);
            output.push_str("</a>");
        } else {
            sanitize_children(handle, dictionary_id, output);
        }
        return;
    }
    if tag == "html" || tag == "body" {
        sanitize_children(handle, dictionary_id, output);
        return;
    }
    if !ARTICLE_TAGS.contains(&tag.as_str()) {
        sanitize_children(handle, dictionary_id, output);
        return;
    }

    output.push('<');
    output.push_str(&tag);
    if matches!(tag.as_str(), "td" | "th") {
        write_positive_integer_attribute(handle, "colspan", output);
        write_positive_integer_attribute(handle, "rowspan", output);
    }
    output.push('>');
    if !VOID_TAGS.contains(&tag.as_str()) {
        sanitize_children(handle, dictionary_id, output);
        output.push_str("</");
        output.push_str(&tag);
        output.push('>');
    }
}

fn write_text_attribute(handle: &Handle, name: &str, output: &mut String) {
    if let Some(value) = attribute(handle, name) {
        output.push(' ');
        output.push_str(name);
        output.push_str("=\"");
        escape_html(&value, output);
        output.push('\"');
    }
}

fn write_positive_integer_attribute(handle: &Handle, name: &str, output: &mut String) {
    let Some(value) = attribute(handle, name) else {
        return;
    };
    if value.parse::<u32>().is_ok_and(|number| number > 0) {
        output.push(' ');
        output.push_str(name);
        output.push_str("=\"");
        output.push_str(&value);
        output.push('\"');
    }
}

fn write_resource_uri(dictionary_id: &DictionaryId, resource: &ResourceRef, output: &mut String) {
    output.push_str("xdict://resource/");
    percent_encode(dictionary_id.as_str(), output, false);
    output.push('/');
    percent_encode(resource.as_str(), output, true);
}

fn percent_encode(value: &str, output: &mut String, preserve_slashes: bool) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') || (preserve_slashes && byte == b'/') {
            output.push(char::from(byte));
        } else {
            output.push('%');
            output.push(char::from(HEX[usize::from(byte >> 4)]));
            output.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
}

fn escape_html(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
}
/// Converts an ODECN raw HTML record into its native entry presentation.
///
/// The parser recognizes only ODECN's fixed structural classes. It does not
/// interpret CSS, event attributes, rankings, or custom source-only elements.
pub fn parse_odecn_presentation(html: &str) -> EntryPresentation {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    parse_odecn_document(&dom.document)
}

fn parse_odecn_document(document: &Handle) -> EntryPresentation {
    let header_handle = find_odecn_header(document);
    let mut senses = Vec::new();
    collect_odecn_senses(document, &mut senses);
    let grouped = senses.iter().any(|sense| sense.part_of_speech().is_some());
    let header = header_handle.as_ref().map_or_else(EntryHeader::default, |handle| {
        let headword = odecn_direct_text(handle);
        EntryHeader::new(
            (!headword.is_empty()).then_some(headword).unwrap_or_else(|| odecn_headword_text(handle)),
            find_first_odecn_metadata(document, "pron").map(|value| strip_odecn_pronunciation(&odecn_text(&value))),
            if grouped { None } else { find_first_odecn_metadata(document, "pos").map(|value| odecn_text(&value)) },
            collect_odecn_inflections(document),
        )
    });
    EntryPresentation::new(header, senses, collect_odecn_secondary_sections(document))
}

fn collect_odecn_senses(handle: &Handle, senses: &mut Vec<PresentedSense>) {
    if let Some((tag, classes)) = element_info(handle) {
        if DISCARDED_SUBTREES.contains(&tag.as_str())
            || ["sub_defs", "phrase_exam", "phrases", "phrase"].iter().any(|class| has_class(&classes, class))
        {
            return;
        }
        if has_class(&classes, "item_with_num") {
            senses.extend(parse_odecn_primary_sense(handle));
            return;
        }
        if has_class(&classes, "cont-list") {
            let children = handle.children.borrow();
            let mut part = children.iter().find_map(|node| {
                let (_, classes) = element_info(node)?;
                has_class(&classes, "pos").then(|| odecn_text(node))
            }).filter(|part| !part.is_empty());
            if part.is_some() {
                for child in children.iter() {
                    let start = senses.len();
                    if element_info(child).is_some_and(|(tag, _)| tag == "dl") {
                        senses.extend(parse_odecn_primary_sense(child));
                    } else {
                        collect_odecn_senses(child, senses);
                    }
                    if let Some(first) = senses.get_mut(start)
                        && let Some(part) = part.take()
                    {
                        *first = std::mem::take(first).with_part_of_speech(part);
                    }
                }
                return;
            }
        }
    }
    for child in handle.children.borrow().iter() {
        collect_odecn_senses(child, senses);
    }
}

/// Selects the renderer-ready entry representation for a dictionary record.
///
/// Recognized entries with readable semantic content use the native model.
/// Other entries fall back to sanitized HTML.
pub fn presentation_entry_for_dictionary(
    html: &str,
    dictionary: &DictionaryMetadata,
    entry_id: impl Into<String>,
) -> PresentationEntry {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let entry_id = entry_id.into();
    let profile = article_profile(&dom.document, dictionary);
    typed_entry(&dom.document, dictionary, &entry_id, profile)
        .map(PresentationEntry::Native)
        .unwrap_or_else(|| PresentationEntry::Html(sanitize_article_document(
            &dom.document, &dictionary.id, entry_id, profile,
        )))
}

/// Returns both readings of a record from one repaired HTML document.
pub(crate) fn article_readings(
    html: &str,
    dictionary: &DictionaryMetadata,
    entry_id: &str,
) -> (HtmlArticle, Option<EntryPresentation>) {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let profile = article_profile(&dom.document, dictionary);
    let native = typed_entry(&dom.document, dictionary, entry_id, profile);
    let article = sanitize_article_document(&dom.document, &dictionary.id, entry_id.to_owned(), profile);
    (article, native)
}

fn article_profile(document: &Handle, dictionary: &DictionaryMetadata) -> DictionaryStyleProfile {
    if find_first_class(document, "odecn").is_some() {
        return DictionaryStyleProfile::ODECN;
    }
    DictionaryStyleProfile::for_dictionary(dictionary)
}

fn typed_entry(
    document: &Handle,
    dictionary: &DictionaryMetadata,
    entry_id: &str,
    profile: DictionaryStyleProfile,
) -> Option<EntryPresentation> {
    let (presentation, prose) = if profile == DictionaryStyleProfile::ODECN {
        (parse_odecn_document(document), false)
    } else if crate::entry::is_collins_thesaurus(dictionary) {
        (crate::entry::parse_collins_thesaurus(document, entry_id)?, false)
    } else {
        let recipe = crate::entry::recipe_for_dictionary(dictionary)?;
        (crate::entry::parse_entry_document(document, recipe), recipe.prose)
    };
    let has_body = if prose {
        !presentation.secondary_sections().is_empty()
    } else {
        !presentation.senses().is_empty()
            || presentation.secondary_sections().iter().any(|section| !section.phrases().is_empty())
    };
    has_body.then(|| presentation.with_headword_fallback(entry_id))
}

fn find_odecn_header(handle: &Handle) -> Option<Handle> {
    find_first_tag(handle, "h2").or_else(|| find_first_class(handle, "headword"))
}

fn find_first_odecn_metadata(handle: &Handle, wanted: &str) -> Option<Handle> {
    let Some((_, classes)) = element_info(handle) else {
        return handle.children.borrow().iter().find_map(|child| find_first_odecn_metadata(child, wanted));
    };
    if has_class(&classes, "spanel") || has_class(&classes, "ranks") {
        return None;
    }
    if has_class(&classes, wanted) {
        return Some(handle.clone());
    }
    handle.children.borrow().iter().find_map(|child| find_first_odecn_metadata(child, wanted))
}

fn strip_odecn_pronunciation(value: &str) -> String {
    value.trim().trim_matches('/').trim().to_owned()
}

fn odecn_direct_text(handle: &Handle) -> String {
    let mut text = String::new();
    for child in handle.children.borrow().iter() {
        if let NodeData::Text { contents } = &child.data {
            text.push_str(contents.borrow().as_ref());
        }
    }
    normalize_text(&text)
}

#[derive(Default)]
struct OdecnSenseParts {
    marker: Option<String>,
    english_definition: String,
    chinese_definition: String,
    examples: Vec<PresentedExample>,
}

fn parse_odecn_primary_sense(handle: &Handle) -> Option<PresentedSense> {
    let mut parts = OdecnSenseParts::default();
    collect_odecn_sense_parts(handle, "snum", &mut parts, None);
    if !odecn_sense_has_definition(&parts)
        && let Some(definition) = find_first_tag(handle, "dt")
    {
        // Some phrases use a plain definition term for a cross-reference.
        parts.english_definition = odecn_text(&definition);
    }
    if !odecn_sense_has_definition(&parts) {
        return None;
    }
    let marker = parts.marker.take().unwrap_or_default();
    let children = find_odecn_direct_sub_defs(handle)
        .into_iter()
        .flat_map(|child| parse_odecn_sub_senses(&child))
        .collect();
    Some(PresentedSense::new(marker, parts.english_definition, parts.chinese_definition, parts.examples, children))
}

fn parse_odecn_sub_senses(handle: &Handle) -> Vec<PresentedSense> {
    let mut senses = Vec::new();
    let mut parts = OdecnSenseParts::default();
    collect_odecn_sense_parts(handle, "ssnum", &mut parts, Some(&mut senses));
    push_odecn_sub_sense(&mut parts, &mut senses);
    senses
}

fn collect_odecn_sense_parts(
    handle: &Handle,
    marker_class: &str,
    parts: &mut OdecnSenseParts,
    mut senses: Option<&mut Vec<PresentedSense>>,
) {
    for child in handle.children.borrow().iter() {
        let Some((_, classes)) = element_info(child) else {
            collect_odecn_sense_parts(child, marker_class, parts, senses.as_deref_mut());
            continue;
        };
        if has_class(&classes, "sub_defs") {
            continue;
        }
        if has_class(&classes, marker_class) {
            if let Some(senses) = senses.as_deref_mut() {
                push_odecn_sub_sense(parts, senses);
            }
            parts.marker = Some(odecn_text(child));
        } else if has_class(&classes, "odef") {
            collect_odecn_definition_component(child, true, parts);
        } else if has_class(&classes, "def") {
            collect_odecn_definition_component(child, find_first_class(child, "en").is_some(), parts);
        } else if has_class(&classes, "example") {
            parts.examples.push(odecn_example_text(child));
        } else {
            collect_odecn_sense_parts(child, marker_class, parts, senses.as_deref_mut());
        }
    }
}

fn collect_odecn_definition_component(handle: &Handle, english: bool, parts: &mut OdecnSenseParts) {
    if english {
        let value = find_first_class(handle, "en")
            .map(|value| odecn_text(&value))
            .unwrap_or_else(|| odecn_text_excluding(handle, &["cn"]));
        if !value.is_empty() {
            parts.english_definition = value;
        }
        if parts.chinese_definition.is_empty() {
            if let Some(value) = find_first_class(handle, "cn").map(|value| odecn_text(&value)).filter(|value| !value.is_empty()) {
                parts.chinese_definition = value;
            }
        }
    } else {
        let value = find_first_class(handle, "cn")
            .map(|value| odecn_text(&value))
            .unwrap_or_else(|| odecn_text_excluding(handle, &["en"]));
        if !value.is_empty() {
            parts.chinese_definition = value;
        }
    }
}

fn odecn_sense_has_definition(parts: &OdecnSenseParts) -> bool {
    !parts.english_definition.is_empty() || !parts.chinese_definition.is_empty()
}

fn push_odecn_sub_sense(parts: &mut OdecnSenseParts, senses: &mut Vec<PresentedSense>) {
    let Some(marker) = parts.marker.take().filter(|value| !value.is_empty()) else {
        return;
    };
    if odecn_sense_has_definition(parts) {
        senses.push(PresentedSense::new(
            marker,
            std::mem::take(&mut parts.english_definition),
            std::mem::take(&mut parts.chinese_definition),
            std::mem::take(&mut parts.examples),
            Vec::new(),
        ));
    } else {
        parts.examples.clear();
    }
}

fn find_odecn_direct_sub_defs(handle: &Handle) -> Vec<Handle> {
    let mut values = Vec::new();
    collect_odecn_direct_sub_defs(handle, &mut values);
    values
}

fn collect_odecn_direct_sub_defs(handle: &Handle, values: &mut Vec<Handle>) {
    for child in handle.children.borrow().iter() {
        if element_info(child).is_some_and(|(_, classes)| has_class(&classes, "sub_defs")) {
            values.push(child.clone());
        } else {
            collect_odecn_direct_sub_defs(child, values);
        }
    }
}

fn odecn_example_text(handle: &Handle) -> PresentedExample {
    let chinese = find_first_class(handle, "cn").map(|value| odecn_text(&value)).unwrap_or_default();
    let english = find_first_class(handle, "en")
        .map(|value| odecn_text(&value))
        .unwrap_or_else(|| odecn_text_excluding(handle, &["cn"]));
    PresentedExample::new(english, chinese)
}

fn collect_odecn_inflections(handle: &Handle) -> Vec<String> {
    let mut inflections = Vec::new();
    for class in ["inflection", "inflections", "word_forms"] {
        for value in find_all_class(handle, class) {
            let value = odecn_text(&value);
            if !value.is_empty() && !inflections.contains(&value) {
                inflections.push(value);
            }
        }
    }
    inflections
}

fn collect_odecn_secondary_sections(handle: &Handle) -> Vec<SecondarySection> {
    let mut handles = Vec::new();
    collect_odecn_secondary_section_handles(handle, None, &mut handles);
    let mut sections = Vec::new();
    let mut group = None::<(&str, Vec<PresentedPhrase>)>;
    for (heading, handle) in handles {
        let phrases = match heading {
            "Phrases" | "短语" | "短语动词" => find_all_class(&handle, "phrase")
                .iter()
                .map(parse_odecn_phrase)
                .collect::<Option<Vec<_>>>()
                .filter(|phrases| !phrases.is_empty()),
            _ => None,
        };
        match (&mut group, phrases) {
            (Some((previous, items)), Some(phrases)) if *previous == heading => {
                items.extend(phrases);
            }
            (_, phrases) => {
                sections.extend(group.take().map(|(title, items)| SecondarySection::from_phrases(title, items)));
                if let Some(phrases) = phrases {
                    group = Some((heading, phrases));
                } else {
                    let content = odecn_text(&handle);
                    if !content.is_empty() {
                        sections.push(SecondarySection::new(heading, content));
                    }
                }
            }
        }
    }
    sections.extend(group.map(|(title, items)| SecondarySection::from_phrases(title, items)));
    sections
}

fn collect_odecn_secondary_section_handles(
    handle: &Handle,
    previous_label: Option<&str>,
    sections: &mut Vec<(&'static str, Handle)>,
) {
    if let Some((tag, classes)) = element_info(handle) {
        if DISCARDED_SUBTREES.contains(&tag.as_str()) {
            return;
        }
        let heading = if has_class(&classes, "phrase_exam") {
            Some(match previous_label {
                Some("短语动词") => "短语动词",
                _ => "短语",
            })
        } else if has_class(&classes, "phrases") || has_class(&classes, "phrase") {
            Some("Phrases")
        } else if has_class(&classes, "usage") {
            Some("Usage")
        } else if has_class(&classes, "derivative") || has_class(&classes, "derivatives") {
            Some("Derivatives")
        } else if has_class(&classes, "addition") || has_class(&classes, "additions") {
            Some("Additional information")
        } else {
            None
        };
        if let Some(heading) = heading {
            sections.push((heading, handle.clone()));
            return;
        }
    }
    let mut label = None;
    for child in handle.children.borrow().iter() {
        let Some((_, classes)) = element_info(child) else {
            continue;
        };
        collect_odecn_secondary_section_handles(child, label.as_deref(), sections);
        label = has_class(&classes, "label").then(|| odecn_text(child));
    }
}

fn parse_odecn_phrase(handle: &Handle) -> Option<PresentedPhrase> {
    let title = odecn_text(&find_first_tag(handle, "h3")?);
    let mut senses = Vec::new();
    collect_odecn_phrase_senses(handle, &mut senses);
    (!title.is_empty() && !senses.is_empty()).then(|| PresentedPhrase::new(title, senses))
}

fn collect_odecn_phrase_senses(handle: &Handle, senses: &mut Vec<PresentedSense>) {
    if let Some((tag, classes)) = element_info(handle) {
        if DISCARDED_SUBTREES.contains(&tag.as_str()) || tag == "h3" {
            return;
        }
        if has_class(&classes, "sub_defs") {
            let children = parse_odecn_sub_senses(handle);
            if let Some(parent) = senses.last_mut() {
                parent.extend_children(children);
            } else {
                senses.extend(children);
            }
            return;
        }
        if has_class(&classes, "item_with_num") || tag == "dl" {
            senses.extend(parse_odecn_primary_sense(handle));
            return;
        }
    }
    for child in handle.children.borrow().iter() {
        collect_odecn_phrase_senses(child, senses);
    }
}

fn find_first_tag(handle: &Handle, wanted: &str) -> Option<Handle> {
    if element_info(handle).is_some_and(|(tag, _)| tag == wanted) {
        return Some(handle.clone());
    }
    handle.children.borrow().iter().find_map(|child| find_first_tag(child, wanted))
}

fn find_first_class(handle: &Handle, wanted: &str) -> Option<Handle> {
    if let Some((_, classes)) = element_info(handle) {
        if has_class(&classes, wanted) {
            return Some(handle.clone());
        }
    }
    handle.children.borrow().iter().find_map(|child| find_first_class(child, wanted))
}

fn find_all_class(handle: &Handle, wanted: &str) -> Vec<Handle> {
    let mut values = Vec::new();
    collect_all_class(handle, wanted, &mut values);
    values
}

fn collect_all_class(handle: &Handle, wanted: &str, values: &mut Vec<Handle>) {
    if let Some((_, classes)) = element_info(handle) {
        if has_class(&classes, wanted) {
            values.push(handle.clone());
            return;
        }
    }
    for child in handle.children.borrow().iter() {
        collect_all_class(child, wanted, values);
    }
}

fn has_class(classes: &[String], wanted: &str) -> bool {
    classes.iter().any(|class| class == wanted)
}

fn odecn_text(handle: &Handle) -> String {
    odecn_text_excluding(handle, &[])
}

fn odecn_text_excluding(handle: &Handle, excluded_classes: &[&str]) -> String {
    let mut output = String::new();
    collect_odecn_text_excluding(handle, excluded_classes, &mut output);
    normalize_text(&output)
}

fn collect_odecn_text_excluding(handle: &Handle, excluded_classes: &[&str], output: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => output.push_str(contents.borrow().as_ref()),
        _ => {
            if let Some((tag, classes)) = element_info(handle) {
                if DISCARDED_SUBTREES.contains(&tag.as_str())
                    || profile_discards_tag(DictionaryStyleProfile::ODECN, &tag)
                    || has_class(&classes, "ranks")
                    || has_class(&classes, "source")
                    || has_class(&classes, "copyright")
                    || excluded_classes.iter().any(|class| has_class(&classes, class))
                {
                    return;
                }
            }
            for child in handle.children.borrow().iter() {
                collect_odecn_text_excluding(child, excluded_classes, output);
            }
        }
    }
}

/// Parses one raw dictionary HTML record into the shared domain document.
///
/// HTML parsing is deliberately tolerant: malformed markup is repaired by the
/// HTML tree builder, and unknown elements are represented by their text and
/// children. `script` and `style` subtrees are discarded. Image sources are
/// retained only when they are valid relative [`ResourceRef`] keys; remote,
/// absolute, and traversal paths are ignored. No external resources are read.
///
/// This normalizer handles common MDict headings, paragraphs, emphasis,
/// pronunciation and grammar classes, senses, examples, lists, images, and
/// simple tables. It does not attempt to reproduce arbitrary dictionary CSS.
pub fn parse_definition_html(html: &str) -> DefinitionDocument {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let blocks = render_children_blocks(&dom.document);
    DefinitionDocument::new(blocks)
}

/// Alias for [`parse_definition_html`] using the terminology used by MDict
/// adapters.
pub fn normalize_mdict_html(html: &str) -> DefinitionDocument {
    parse_definition_html(html)
}

fn render_children_blocks(handle: &Handle) -> Vec<DefinitionBlock> {
    let mut blocks = Vec::new();
    for child in handle.children.borrow().iter() {
        blocks.extend(render_block(child));
    }
    blocks
}

fn render_block(handle: &Handle) -> Vec<DefinitionBlock> {
    let (tag, classes) = match element_info(handle) {
        Some(value) => value,
        None => {
            if let NodeData::Text { contents } = &handle.data {
                let text = contents.borrow();
                return paragraph_from_text(text.as_ref());
            }
            return render_children_blocks(handle);
        }
    };

    if tag == "script" || tag == "style" {
        return Vec::new();
    }
    if is_heading(&tag) || classes.iter().any(|class| is_headword_class(class)) {
        let text = headword_text(handle);
        if text.is_empty() {
            return Vec::new();
        }
        return vec![DefinitionBlock::Headword(Headword {
            text,
            phonetic: find_class_text(handle, is_phonetic_class),
            part_of_speech: find_class_text(handle, is_pos_class),
        })];
    }
    if tag == "img" {
        return image_block(handle);
    }
    if tag == "table" {
        return table_block(handle);
    }
    if tag == "ul" || tag == "ol" {
        return list_block(handle);
    }
    if is_example_class(&classes) || tag == "example" {
        return example_block(handle);
    }
    if is_sense_class(&classes) || tag == "sense" {
        let content = render_children_blocks(handle);
        if content.is_empty() {
            return Vec::new();
        }
        return vec![DefinitionBlock::Sense(Sense {
            label: find_class_text(handle, is_sense_label_class),
            blocks: content,
        })];
    }

    // A paragraph is always a block. Containers only become a paragraph when
    // they do not contain nested block elements, avoiding duplicate text for
    // common <div><p>...</p></div> layouts.
    if tag == "p" || tag == "li" || tag == "dt" || tag == "dd" {
        return paragraph_from_inlines(render_inlines(handle));
    }
    if tag == "div" || tag == "section" || tag == "article" || tag == "body" || tag == "html" {
        let nested = render_children_blocks(handle);
        if nested.len() == 1 && matches!(nested[0], DefinitionBlock::Paragraph(_)) {
            return nested;
        }
        if nested.iter().any(is_structured_block) {
            return nested;
        }
        return paragraph_from_inlines(render_inlines(handle));
    }

    // Unknown tags, including links and custom MDict tags, degrade to their
    // children rather than dropping readable content.
    let nested = render_children_blocks(handle);
    if !nested.is_empty() {
        nested
    } else {
        paragraph_from_inlines(render_inlines(handle))
    }
}

fn is_structured_block(block: &DefinitionBlock) -> bool {
    !matches!(block, DefinitionBlock::Paragraph(_))
}

fn paragraph_from_text(text: &str) -> Vec<DefinitionBlock> {
    paragraph_from_inlines(vec![Inline::Text(normalize_text(text))])
}

fn paragraph_from_inlines(inlines: Vec<Inline>) -> Vec<DefinitionBlock> {
    let inlines = clean_inlines(inlines);
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![DefinitionBlock::Paragraph(inlines)]
    }
}

fn render_inlines(handle: &Handle) -> Vec<Inline> {
    if let NodeData::Text { contents } = &handle.data {
        return vec![Inline::Text(normalize_text(contents.borrow().as_ref()))];
    }
    let (tag, classes) = match element_info(handle) {
        Some(value) => value,
        None => return Vec::new(),
    };
    if tag == "script" || tag == "style" || tag == "img" {
        return Vec::new();
    }
    if classes.iter().any(|class| is_phonetic_class(class)) {
        let text = text_content(handle);
        return if text.is_empty() { Vec::new() } else { vec![Inline::Phonetic(text)] };
    }
    if classes.iter().any(|class| is_pos_class(class)) {
        let text = text_content(handle);
        return if text.is_empty() { Vec::new() } else { vec![Inline::PartOfSpeech(text)] };
    }
    if tag == "a" {
        let nested = clean_inlines(render_inlines_children(handle));
        let label = text_content(handle);
        if let Some(target) = attribute(handle, "href").and_then(|href| parse_entry_href(&href)) {
            return if label.is_empty() { Vec::new() } else { vec![Inline::CrossReference { label, target }] };
        }
        return nested;
    }
    if tag == "br" {
        return vec![Inline::Text("\n".to_owned())];
    }
    let nested = render_inlines_children(handle);
    if tag == "b" || tag == "strong" || tag == "i" || tag == "em" {
        let nested = clean_inlines(nested);
        if nested.is_empty() { Vec::new() } else { vec![Inline::Emphasis(nested)] }
    } else {
        nested
    }
}

pub(crate) fn parse_entry_href(href: &str) -> Option<String> {
    let reference = href.strip_prefix("entry://").or_else(|| href.strip_prefix("entry:"))?;
    let key = reference.split_once('#').map_or(reference, |(key, _)| key);
    let target = percent_decode(key);
    let target = target.trim();
    if target.is_empty() || target.chars().any(|character| character.is_control()) {
        return None;
    }
    Some(target.to_owned())
}

/// Decodes percent escapes without treating a literal plus as a space.
pub(crate) fn percent_decode(value: &str) -> String {
    let digits = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(escape) = bytes.get(index + 1..index + 3)
            && let (Some(high), Some(low)) = (digits(escape[0]), digits(escape[1]))
        {
            output.push((high << 4) | low);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn render_inlines_children(handle: &Handle) -> Vec<Inline> {
    let mut result = Vec::new();
    for child in handle.children.borrow().iter() {
        append_inlines(&mut result, render_inlines(child));
    }
    result
}

fn append_inlines(target: &mut Vec<Inline>, values: Vec<Inline>) {
    for inline in values {
        match (target.last_mut(), inline) {
            (Some(Inline::Text(existing)), Inline::Text(value)) => existing.push_str(&value),
            (_, value) => target.push(value),
        }
    }
}
fn clean_inlines(mut inlines: Vec<Inline>) -> Vec<Inline> {
    while matches!(inlines.first(), Some(Inline::Text(value)) if value.trim().is_empty()) {
        inlines.remove(0);
    }
    while matches!(inlines.last(), Some(Inline::Text(value)) if value.trim().is_empty()) {
        inlines.pop();
    }
    if let Some(Inline::Text(text)) = inlines.first_mut() { *text = text.trim_start().to_owned(); }
    if let Some(Inline::Text(text)) = inlines.last_mut() { *text = text.trim_end().to_owned(); }
    inlines.retain(|inline| !matches!(inline, Inline::Text(value) if value.is_empty()));
    inlines
}
fn list_block(handle: &Handle) -> Vec<DefinitionBlock> {
    let mut items = Vec::new();
    for child in handle.children.borrow().iter() {
        if let Some((tag, _)) = element_info(child) {
            if tag == "li" {
                let blocks = render_children_blocks(child);
                if !blocks.is_empty() {
                    items.push(ListItem { blocks });
                }
            }
        }
    }
    if items.is_empty() { Vec::new() } else { vec![DefinitionBlock::List(items)] }
}

fn example_block(handle: &Handle) -> Vec<DefinitionBlock> {
    let mut content = Vec::new();
    let mut translation = None;
    for child in handle.children.borrow().iter() {
        if let Some((_, classes)) = element_info(child) {
            if classes.iter().any(|class| is_translation_class(class)) {
                let value = clean_inlines(render_inlines(child));
                if !value.is_empty() { translation = Some(value); }
                continue;
            }
        }
        append_inlines(&mut content, render_inlines(child));
    }
    let content = clean_inlines(content);
    if content.is_empty() { Vec::new() } else {
        vec![DefinitionBlock::Example(Example { content, translation })]
    }
}

fn image_block(handle: &Handle) -> Vec<DefinitionBlock> {
    let source = attribute(handle, "src").or_else(|| attribute(handle, "data-src"));
    match source.and_then(|value| ResourceRef::new(value).ok()) {
        Some(resource) => vec![DefinitionBlock::Image(resource)],
        None => Vec::new(),
    }
}

fn table_block(handle: &Handle) -> Vec<DefinitionBlock> {
    let mut rows = Vec::new();
    collect_rows(handle, &mut rows);
    if rows.is_empty() { Vec::new() } else { vec![DefinitionBlock::Table(Table { rows })] }
}
fn odecn_headword_text(handle: &Handle) -> String {
    let mut text = String::new();
    collect_odecn_headword_text(handle, &mut text);
    normalize_text(&text).trim().to_owned()
}

fn collect_odecn_headword_text(handle: &Handle, output: &mut String) {
    if let NodeData::Text { contents } = &handle.data {
        output.push_str(contents.borrow().as_ref());
        return;
    }
    if let Some((tag, classes)) = element_info(handle) {
        if profile_discards_tag(DictionaryStyleProfile::ODECN, &tag)
            || is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::Discard, &tag, handle, &classes)
            || is_odecn_role(DictionaryStyleProfile::ODECN, HtmlSemanticRole::HeaderMetadata, &tag, handle, &classes)
            || has_class(&classes, "inflection")
            || has_class(&classes, "inflections")
            || has_class(&classes, "word_forms")
        {
            return;
        }
    }
    for child in handle.children.borrow().iter() {
        collect_odecn_headword_text(child, output);
    }
}


fn collect_rows(handle: &Handle, rows: &mut Vec<TableRow>) {
    if let Some((tag, _)) = element_info(handle) {
        if tag == "tr" {
            let mut cells = Vec::new();
            for child in handle.children.borrow().iter() {
                if let Some((cell_tag, _)) = element_info(child) {
                    if cell_tag == "td" || cell_tag == "th" {
                        let blocks = render_children_blocks(child);
                        if !blocks.is_empty() {
                            cells.push(TableCell { is_header: cell_tag == "th", blocks });
                        }
                    }
                }
            }
            if !cells.is_empty() { rows.push(TableRow { cells }); }
            return;
        }
    }
    for child in handle.children.borrow().iter() { collect_rows(child, rows); }
}

fn headword_text(handle: &Handle) -> String {
    let mut text = String::new();
    collect_headword_text(handle, &mut text);
    let value = normalize_text(&text).trim().to_owned();
    if value.is_empty() { text_content(handle) } else { value }
}

fn collect_headword_text(handle: &Handle, output: &mut String) {
    if let NodeData::Text { contents } = &handle.data {
        output.push_str(contents.borrow().as_ref());
        return;
    }
    if let Some((_, classes)) = element_info(handle) {
        if classes.iter().any(|class| is_phonetic_class(class) || is_pos_class(class)) { return; }
    }
    for child in handle.children.borrow().iter() { collect_headword_text(child, output); }
}

fn text_content(handle: &Handle) -> String {
    let mut text = String::new();
    collect_text(handle, &mut text);
    normalize_text(&text).trim().to_owned()
}

fn collect_text(handle: &Handle, output: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => output.push_str(contents.borrow().as_ref()),
        NodeData::Element { .. } => {
            if let Some((tag, classes)) = element_info(handle) {
                if tag == "script" || tag == "style" || is_dictionary_audio_icon(&classes) { return; }
            }
            for child in handle.children.borrow().iter() { collect_text(child, output); }
        }
        _ => {}
    }
}

fn normalize_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn element_info(handle: &Handle) -> Option<(String, Vec<String>)> {
    match &handle.data {
        NodeData::Element { name, attrs, .. } => {
            let tag = name.local.as_ref().to_ascii_lowercase();
            let classes = attrs.borrow().iter().find_map(|attr| {
                (attr.name.local.as_ref().eq_ignore_ascii_case("class"))
                    .then(|| attr.value.split_whitespace().map(str::to_ascii_lowercase).collect())
            }).unwrap_or_default();
            Some((tag, classes))
        }
        _ => None,
    }
}

fn attribute(handle: &Handle, wanted: &str) -> Option<String> {
    match &handle.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter()
            .find(|attr| attr.name.local.as_ref().eq_ignore_ascii_case(wanted))
            .map(|attr| attr.value.to_string()),
        _ => None,
    }
}

fn has_id(handle: &Handle, wanted: &[&str]) -> bool {
    match &handle.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().any(|attr| {
            attr.name.local.as_ref().eq_ignore_ascii_case("id")
                && wanted.iter().any(|id| attr.value.as_ref().eq_ignore_ascii_case(id))
        }),
        _ => false,
    }
}

fn find_class_text<F>(handle: &Handle, predicate: F) -> Option<String>
where F: Fn(&str) -> bool + Copy {
    if let Some((_, classes)) = element_info(handle) {
        if classes.iter().any(|class| predicate(class)) {
            let value = text_content(handle);
            if !value.is_empty() { return Some(value); }
        }
    }
    for child in handle.children.borrow().iter() {
        if let Some(value) = find_class_text(child, predicate) { return Some(value); }
    }
    None
}

fn matches_profile_role(profile: DictionaryStyleProfile, role: HtmlSemanticRole, tag: &str, handle: &Handle, classes: &[String]) -> bool {
    profile.matches(role, tag, attribute(handle, "id").as_deref(), classes)
}

fn is_primary_entry_heading(tag: &str, classes: &[String], handle: &Handle, text: &str, expected_headword: &str, profile: DictionaryStyleProfile) -> bool {
    let headword = if profile == DictionaryStyleProfile::ODECN {
        text.split_whitespace().next().is_some_and(|first| first.eq_ignore_ascii_case(expected_headword))
    } else {
        text.eq_ignore_ascii_case(expected_headword)
    };
    headword && (profile.matches(HtmlSemanticRole::Headword, tag, attribute(handle, "id").as_deref(), classes)
        || is_heading(tag)
        || has_id(handle, &["headword"])
        || classes.iter().any(|class| is_headword_class(class) || matches!(class.as_str(), "base" | "entry" | "entry-body")))
}

fn is_heading(tag: &str) -> bool { matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") }
fn is_phonetic_class(class: &str) -> bool {
    class.contains("phonetic") || class.contains("pronunciation") || class.starts_with("pron") || class == "ipa"
}
fn is_pos_class(class: &str) -> bool {
    class.contains("part-of-speech") || class.contains("partofspeech") || class == "pos" || class.contains("grammar")
}
fn is_example_class(classes: &[String]) -> bool { classes.iter().any(|class| class == "example" || class == "eg" || class == "ex" || class.contains("example")) }
fn is_sense_class(classes: &[String]) -> bool {
    classes.iter().any(|class| class == "sense" || class == "senses" || class.starts_with("sense-") || class.starts_with("sense_") || class.contains("definition") || class.contains("meaning"))
}
fn is_sense_label_class(class: &str) -> bool { let class = class.to_ascii_lowercase(); class == "sense-number" || class == "sense-label" || class == "sense-numbering" || class.contains("sense-num") }
fn is_translation_class(class: &str) -> bool { class == "translation" || class == "gloss" || class == "trans" }
fn is_headword_class(class: &str) -> bool { class == "headword" || class == "entry-headword" || class == "head-word" }

fn is_header_metadata_class(class: &str) -> bool {
    is_phonetic_class(class)
        || is_pos_class(class)
        || matches!(class, "wordclass" | "word-class" | "part-of-speech" | "pronunciation")
}

fn is_star_class(class: &str) -> bool {
    class.contains("star") || class.contains("rating") || class.contains("frequency")
}

fn is_source_class(class: &str) -> bool {
    class == "source" || class.contains("dictionary-source") || class.contains("source-title") || class.contains("source_name")
}

fn is_related_words_class(class: &str) -> bool {
    class.contains("related-words") || class.contains("related_words") || class.contains("relatedwords") || class == "related" || class == "entrylist"
}

fn is_word_form_class(class: &str) -> bool {
    class.contains("word-form") || class.contains("wordform") || class.contains("inflection") || class.contains("conjugation") || class.contains("forms")
}

fn is_phrase_section_class(class: &str) -> bool {
    matches!(class, "phrases" | "phrases-container" | "phrasal-verbs-container" | "phrasalverb" | "pv-head" | "pv-homograph")
}
#[cfg(test)]
mod tests {
    use super::{parse_definition_html, parse_odecn_presentation, presentation_entry_for_dictionary,
        sanitize_html_article, sanitize_html_article_for_dictionary};
    use crate::document::{DefinitionBlock, Inline};
    use x_dict_domain::{DictionaryId, DictionaryMetadata, PresentationEntry};

    #[test]
    fn parses_common_blocks_and_classes() {
        let document = parse_definition_html(r#"<h1>run <span class='phonetic'>/rʌn/</span><span class='pos'>verb</span></h1><p><b>move</b> quickly</p><div class='example'>Run fast <span class='translation'>快跑</span></div><ul><li>one</li><li>two</li></ul>"#);
        assert!(matches!(&document.blocks[0], DefinitionBlock::Headword(head) if head.text == "run" && head.phonetic.as_deref() == Some("/rʌn/") && head.part_of_speech.as_deref() == Some("verb")));
        assert!(matches!(&document.blocks[1], DefinitionBlock::Paragraph(items) if matches!(&items[0], Inline::Emphasis(_))));
        assert!(matches!(&document.blocks[2], DefinitionBlock::Example(example) if example.translation.is_some()));
        assert!(matches!(&document.blocks[3], DefinitionBlock::List(items) if items.len() == 2));
    }

    #[test]
    fn drops_dangerous_content_and_resources() {
        let document = parse_definition_html(r#"<p>safe<script>alert(1)</script><style>.x{}</style><x-unknown> text</x-unknown></p><img src='https://evil.test/a.png'><img src='../secret'><img src='images/a.png'>"#);
        assert!(document.blocks.iter().any(|block| matches!(block, DefinitionBlock::Paragraph(_))));
        assert_eq!(document.blocks.iter().filter(|block| matches!(block, DefinitionBlock::Image(_))).count(), 1);
    }

    #[test]
    fn parses_tables_and_malformed_markup() {
        let document = parse_definition_html("<table><tr><th>A<td>B<tr><td>C</table><p>after");
        assert!(document.blocks.iter().any(|block| matches!(block, DefinitionBlock::Table(table) if table.rows.len() == 2)));
        assert!(document.blocks.iter().any(|block| matches!(block, DefinitionBlock::Paragraph(_))));
    }

    #[test]
    fn parses_local_entry_links_and_rejects_external_links() {
        let document = parse_definition_html(r#"<p><a href="entry://target">Target</a> <a href="entry:short"><b>Short</b></a> <a href="https://evil.test">Remote</a> <a href="javascript:alert(1)">Script</a></p>"#);
        let DefinitionBlock::Paragraph(inlines) = &document.blocks[0] else { panic!("expected paragraph") };
        assert!(inlines.iter().any(|inline| matches!(inline, Inline::CrossReference { label, target } if label == "Target" && target == "target")));
        assert!(inlines.iter().any(|inline| matches!(inline, Inline::CrossReference { label, target } if label == "Short" && target == "short")));
        assert!(!inlines.iter().any(|inline| matches!(inline, Inline::CrossReference { target, .. } if target.contains("evil"))));
        assert!(inlines.iter().any(|inline| matches!(inline, Inline::Text(text) if text.contains("Remote"))));
    }

    #[test]
    fn sanitizes_active_content_and_unsupported_attributes() {
        let dictionary = DictionaryId::new("Oxford & Sons").expect("valid dictionary id");
        let article = sanitize_html_article(
            r#"<style>@import 'https://evil.test/x.css'</style><script>alert(1)</script><p class="meaning" style="color:red" onclick="steal()">Fish &amp; chips <iframe src="https://evil.test"></iframe><custom>safe</custom></p><form action="https://evil.test">submit</form>"#,
            &dictionary,
            "entry-1",
        );

        assert_eq!(article.entry_id, "entry-1");
        assert_eq!(article.body_html, "<p>Fish &amp; chips safe</p>");
    }

    #[test]
    fn rewrites_only_valid_dictionary_images_and_entry_links() {
        let dictionary = DictionaryId::new("Oxford / EN").expect("valid dictionary id");
        let article = sanitize_html_article(
            r#"<p><a href="entry://ice cream?x=1&amp;y=2" onclick="bad()">Ice cream</a> <a href="entry:naïve">naïve</a> <a href="https://evil.test">remote</a></p><img src="images/a &amp; b.png" alt="A &amp; B" onerror="bad()"><img src="../secret.png"><img src="data:image/png;base64,x"><img src="file:///etc/passwd">"#,
            &dictionary,
            "entry-2",
        );

        assert_eq!(
            article.body_html,
            "<p><a href=\"xdict://entry?query=ice%20cream%3Fx%3D1%26y%3D2\">Ice cream</a> <a href=\"xdict://entry?query=na%C3%AFve\">naïve</a> remote</p><img src=\"xdict://resource/Oxford%20%2F%20EN/images/a%20%26%20b.png\" alt=\"A &amp; B\">"
        );
    }

    #[test]
    fn preserves_textview_semantics_and_repairs_malformed_html() {
        let dictionary = DictionaryId::new("dict").expect("valid dictionary id");
        let article = sanitize_html_article(
            "<h1>word</h1><table class=layout><tr><th colspan=2 onclick=x>form<td>forms</table><ul><li><strong>one</strong><li>two</ul><p>after",
            &dictionary,
            "entry-3",
        );

        assert_eq!(
            article.body_html,
            "<h1>word</h1><table><tbody><tr><th colspan=\"2\">form</th><td>forms</td></tr></tbody></table><ul><li><strong>one</strong></li><li>two</li></ul><p>after</p>"
        );
    }

    #[test]
    fn normalizes_macmillan_article_header_and_defers_metadata() {
        let dictionary = DictionaryId::new("dict").expect("valid dictionary id");
        let article = sanitize_html_article(
            r#"<div class="source">Macmillan Dictionary</div><div class="entry"><span class="headword">close</span><span class="pron">/kləʊs/</span><span class="part-of-speech">adjective</span><span class="star">★★★</span><span class="star">★★★</span><table class="word-forms"><tr><th>close</th><td>closes</td></tr></table><div class="related-words"><h1>Related words</h1><p>shut</p></div><div class="sense"><p>not open</p></div></div>"#,
            &dictionary,
            "close",
        );

        assert!(article.body_html.starts_with("<h1>close</h1><p><small>/kləʊs/ adjective ★★★</small></p>"));
        let definition = article.body_html.find("not open").expect("definition retained");
        let forms = article.body_html.find("closes").expect("forms retained");
        let related = article.body_html.find("Related words").expect("related words retained");
        assert!(definition < forms && forms < related);
        assert!(article.body_html.contains("<h2>Related words</h2>"));
        assert_eq!(article.body_html.matches("★★★").count(), 1);
    }

    #[test]
    fn reader_digest_reference_only_entry_keeps_its_inline_links_and_groups() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("right-word.mdx").unwrap(),
            name: "Reader's Digest Use the Right Word".into(),
        };
        let record = concat!(
            r#"<div id="userightword"><div class="hw">close</div>"#,
            r#"<div class="ref"><span class="ae">≈</span> <a href="entry://finish" onclick="bad()">finish</a>; <a href="entry://humid">humid</a>; <a href="entry://taciturn">taciturn</a></div>"#,
            r#"<div class="ref"><span class="ne">≠</span> <a href="entry://distant">distant</a></div></div>"#,
        );

        let (article, reading) = super::article_readings(record, &dictionary, "close");

        assert!(reading.is_none());
        assert_eq!(
            article.body_html,
            concat!(
                "<h1>close</h1><div>",
                r#"<div><span>≈</span> <a href="xdict://entry?query=finish">finish</a>; <a href="xdict://entry?query=humid">humid</a>; <a href="xdict://entry?query=taciturn">taciturn</a></div>"#,
                r#"<div><span>≠</span> <a href="xdict://entry?query=distant">distant</a></div></div>"#,
            ),
        );
    }

    #[test]
    fn renders_odecn_profile_with_safe_nested_senses_and_cross_references() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("ODECN-v2.4").expect("valid dictionary id"),
            name: "新牛津 Beta V2.4".to_owned(),
        };
        let article = sanitize_html_article_for_dictionary(
            r#"<div class="headword">run <span class="pron">/rʌn/</span><span class="pos">verb</span><ranks><ri>V202203041</ri><ra>Spoken.42236</ra></ranks></div><div class="item_with_num"><span class="snum">1</span><div class="odef"><span class="en">move quickly</span><span class="cn">快速移动</span></div><div class="example" onclick="steal()"><a href="entry:dash" style="display:none">Run for it</a><span class="cn">快跑</span></div><div class="sub_defs"><span class="ssnum">a</span><div class="def"><span class="en">operate</span><span class="cn">运转</span></div></div></div><script>alert(1)</script><style>.odef { color: red }</style>"#,
            &dictionary,
            "run",
        );

        assert_eq!(
            article.body_html,
            "<h1>run</h1><p><small>/rʌn/ verb</small></p><ol><li><section><p>move quickly</p><p>快速移动</p></section><blockquote><p><a href=\"xdict://entry?query=dash\">Run for it</a></p><p>快跑</p></blockquote><ol type=\"a\"><li><section><p>operate</p><p>运转</p></section></li></ol></li></ol>"
        );
        assert!(!article.body_html.contains("V202203041"));
        assert!(!article.body_html.contains("Spoken.42236"));
        assert!(!article.body_html.contains("onclick"));
        assert!(!article.body_html.contains("style="));
        assert!(!article.body_html.contains("alert"));
    }
    #[test]
    fn parses_odecn_run_as_native_bilingual_presentation() {
        let presentation = parse_odecn_presentation(
            r#"<div class="headword">run <span class="pron">/rʌn/</span><span class="pos">verb</span><ranks><ri>V202203041</ri><ra>Spoken.42236</ra></ranks></div><div class="item_with_num"><span class="snum">1</span><div class="odef"><span class="en">move quickly</span><span class="cn">快速移动</span></div><div class="example"><a onclick="steal()">Run for it</a><span class="cn">快跑</span></div><div class="sub_defs"><span class="ssnum">a</span><div class="def"><span class="en">operate</span><span class="cn">运转</span></div></div></div>"#,
        );

        assert_eq!(presentation.header().headword(), "run");
        assert_eq!(presentation.header().phonetic(), Some("rʌn"));
        assert_eq!(presentation.header().part_of_speech(), Some("verb"));
        let sense = presentation.senses().first().expect("primary sense");
        assert_eq!(sense.marker(), "1");
        assert_eq!(sense.english_definition(), "move quickly");
        assert_eq!(sense.chinese_definition(), "快速移动");
        assert_eq!(sense.examples().len(), 1);
        assert_eq!(sense.examples()[0].english(), "Run for it");
        assert_eq!(sense.examples()[0].chinese(), "快跑");
        let child = sense.children().first().expect("sub-sense");
        assert_eq!(child.marker(), "a");
        assert_eq!(child.english_definition(), "operate");
        assert_eq!(child.chinese_definition(), "运转");
        assert!(!format!("{presentation:?}").contains("V202203041"));
        assert!(!format!("{presentation:?}").contains("Spoken.42236"));
    }

    #[test]
    fn parses_realistic_odecn_h2_nested_senses_and_secondary_sections() {
        let presentation = parse_odecn_presentation(
            r#"<h2>run <span class="pron">rʌn</span><span class="pos">verb</span><span class="inflections">runs, ran, running</span><ranks>ranked</ranks></h2><div class="item_with_num"><span class="snum">1</span><div><div class="odef"><span class="en">move at speed</span><span class="cn">快速移动</span></div></div><div class="example"><span class="en">She ran home.</span><span class="cn">她跑回家。</span></div><div class="sub_defs"><div><span class="ssnum">a</span><div class="def"><span class="en">take part in a race</span><span class="cn">参加赛跑</span></div></div><div><span class="ssnum">b</span><div class="def"><span class="en">flow</span><span class="cn">流动</span></div></div></div></div><section class="usage">usually followed by an adverb <span class="source">Oxford</span></section><div class="phrases">run out: have none left</div><script>ignored()</script>"#,
        );

        assert_eq!(presentation.header().headword(), "run");
        assert_eq!(presentation.header().phonetic(), Some("rʌn"));
        assert_eq!(presentation.header().part_of_speech(), Some("verb"));
        assert_eq!(presentation.header().inflections(), ["runs, ran, running"]);
        let sense = presentation.senses().first().expect("primary sense");
        assert_eq!(sense.marker(), "1");
        assert_eq!(sense.english_definition(), "move at speed");
        assert_eq!(sense.chinese_definition(), "快速移动");
        assert_eq!(sense.examples().len(), 1);
        assert_eq!(sense.examples()[0].english(), "She ran home.");
        assert_eq!(sense.examples()[0].chinese(), "她跑回家。");
        assert_eq!(sense.children().len(), 2);
        assert_eq!(sense.children()[0].marker(), "a");
        assert_eq!(sense.children()[1].marker(), "b");
        assert_eq!(presentation.secondary_sections().len(), 2);
        assert_eq!(presentation.secondary_sections()[0].heading(), "Usage");
        assert_eq!(presentation.secondary_sections()[0].content(), "usually followed by an adverb");
        assert_eq!(presentation.secondary_sections()[1].heading(), "Phrases");
        assert_eq!(presentation.secondary_sections()[1].content(), "run out: have none left");
    }

    #[test]
    fn keeps_odecn_phrases_and_phrasal_verbs_in_structured_groups() {
        let presentation = parse_odecn_presentation(
            r#"
            <h2>turn</h2>
            <div class="label">短语</div>
            <div class="phrase_exam"><div class="word-explain">
              <div class="phrase"><h3>in turn</h3><div class="cont-list"><dl>
                <dt><div class="odef">one after another</div><div class="def">依次</div></dt>
                <dd><div class="example"><p class="en">Each one spoke in turn.</p><p class="cn">大家依次发言。</p></div></dd>
              </dl></div></div>
            </div></div>
            <div class="label">短语</div>
            <div class="phrase_exam"><div class="phrase"><h3>take a turn</h3><div class="cont-list"><dl>
              <dt><div>见<a href="entry://TURN">TURN</a>。</div></dt><dd></dd>
            </dl></div></div></div>
            <div class="label">短语动词</div>
            <div class="phrase_exam"><div class="phrase"><h3>turn in</h3><div class="cont-list">
              <div class="item_with_num"><strong class="snum">1</strong><dl>
                <dt><div class="odef">go to bed</div><div class="def">上床睡觉</div></dt>
              </dl></div>
              <div class="sub_defs"><strong class="ssnum">1.1</strong><dl>
                <dt><div class="odef">go home for the night</div><div class="def">回家过夜</div></dt>
              </dl></div>
              <div class="item_with_num"><strong class="snum">2</strong><dl>
                <dt><div class="odef">hand something over</div><div class="def">交上</div></dt>
              </dl></div>
            </div></div></div>
            "#,
        );

        assert!(presentation.senses().is_empty());
        let [phrases, verbs] = presentation.secondary_sections() else { panic!("expected two phrase groups"); };
        assert_eq!(phrases.heading(), "短语");
        assert_eq!(phrases.phrases().len(), 2);
        assert_eq!(phrases.phrases()[0].title(), "in turn");
        let sense = &phrases.phrases()[0].senses()[0];
        assert_eq!(sense.english_definition(), "one after another");
        assert_eq!(sense.chinese_definition(), "依次");
        assert_eq!(sense.examples().len(), 1);
        assert_eq!(sense.examples()[0].english(), "Each one spoke in turn.");
        assert_eq!(sense.examples()[0].chinese(), "大家依次发言。");
        assert_eq!(phrases.phrases()[1].senses()[0].english_definition(), "见TURN。");
        assert!(phrases.content().contains("in turn\n  one after another\n  依次\n    Each one spoke in turn.\n    大家依次发言。"));

        assert_eq!(verbs.heading(), "短语动词");
        let senses = verbs.phrases()[0].senses();
        assert_eq!(senses.iter().map(|sense| sense.marker()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(senses[0].children()[0].marker(), "1.1");
        assert_eq!(senses[0].children()[0].english_definition(), "go home for the night");
        assert!(senses[1].children().is_empty());
    }

    #[test]
    fn selects_html_fallback_for_non_odecn_presentation() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("generic").expect("valid dictionary id"),
            name: "Generic dictionary".to_owned(),
        };

        let entry = presentation_entry_for_dictionary("<p>meaning</p>", &dictionary, "word");

        assert!(matches!(entry, PresentationEntry::Html(article) if article.body_html == "<p>meaning</p>"));
    }

    #[test]
    fn recognizes_new_oxford_markup_before_the_generic_oxford_recipe() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("新牛津_2.4/Oxford.mdx").unwrap(),
            name: "Oxford".to_owned(),
        };
        let html = r#"<div class="ODECN"><h2>close<sup>1</sup></h2>
          <div class="cont-list"><div class="pos">adjective</div>
            <div class="item_with_num"><b class="snum">1</b><div class="odef">near</div></div>
          </div>
          <div class="cont-list"><div class="pos">adverb</div>
            <dl><dt><div class="odef">in a position nearby</div></dt>
            <dd><div class="example"><p class="en">She stood close.</p><p class="cn">她站在近旁。</p></div></dd></dl>
          </div></div>"#;

        let (article, reading) = super::article_readings(html, &dictionary, "close");
        assert!(article.body_html.contains("in a position nearby"));
        let reading = reading.expect("ODECN reading");
        assert_eq!(reading.header().headword(), "close");
        assert_eq!(reading.senses()[0].part_of_speech(), Some("adjective"));
        let adverb = &reading.senses()[1];
        assert_eq!(adverb.part_of_speech(), Some("adverb"));
        assert!(adverb.marker().is_empty());
        assert_eq!(adverb.examples()[0].chinese(), "她站在近旁。");
    }

    #[test]
    fn a_known_family_with_unrecognized_markup_keeps_its_html_article() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("oxford/edition.mdx").unwrap(),
            name: "Oxford".to_owned(),
        };
        let html = r#"<p></p><h2 class="headword">sample</h2>
            <p>Definition in a new format.</p><p><a href="entry://example">Example</a></p>
            <div class="xrefs">Related material alone isn't a definition.</div>"#;
        let (article, reading) = super::article_readings(html, &dictionary, "sample");
        assert!(reading.is_none());
        assert!(article.body_html.contains("Definition in a new format."));
        assert!(article.body_html.contains("xdict://entry?query=example"));
        assert!(!article.body_html.contains("<p></p>"));
    }

    #[test]
    fn entry_links_decode_source_keys_before_encoding_the_lookup_url() {
        let dictionary = DictionaryId::new("dict").unwrap();
        let html = r#"<p><a href="entry://close%20call#phrase">close call</a>
            <a href="entry://C%2B%2B">C++</a></p>"#;
        let article = sanitize_html_article(html, &dictionary, "close");
        assert!(article.body_html.contains("xdict://entry?query=close%20call"));
        assert!(article.body_html.contains("xdict://entry?query=C%2B%2B"));
        assert!(!article.body_html.contains("#phrase"));
    }

    #[test]
    fn collins_thesaurus_keeps_pos_groups_and_phrase_continuations() {
        let dictionary = DictionaryMetadata {
            id: DictionaryId::new("collins.mdx").unwrap(),
            name: "Collins Thesaurus".to_owned(),
        };
        let html = r#"<font><b>light</b></font><p>[adjective]</p><p><b>1</b> = <b>airy, faint</b></p>
            <p></p><p>[verb]</p><p><b>2</b> light on</p><p>= come across</p>"#;
        let (_, reading) = super::article_readings(html, &dictionary, "light");
        let reading = reading.expect("thesaurus reading");
        assert_eq!(reading.senses()[0].part_of_speech(), Some("adjective"));
        assert_eq!(reading.senses()[0].english_definition(), "airy, faint");
        assert_eq!(reading.senses()[1].part_of_speech(), Some("verb"));
        assert_eq!(reading.senses()[1].english_definition(), "light on = come across");
    }
}
