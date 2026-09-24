//! Tolerant, dependency-free-at-the-API HTML normalization for dictionary records.
//!
//! The parser uses `html5ever` only as an HTML tokenizer/tree builder. It never
//! evaluates scripts, resolves links, fetches resources, or interprets CSS.

use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use x_dict_domain::{DefinitionBlock, DefinitionDocument, Example, Headword, Inline, ListItem,
    ResourceRef, Sense, Table, TableCell, TableRow};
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

fn render_inlines_children(handle: &Handle) -> Vec<Inline> {
    let mut result = Vec::new();
    for child in handle.children.borrow().iter() {
        append_inlines(&mut result, render_inlines(child));
    }
    result
}

fn append_inlines(target: &mut Vec<Inline>, values: Vec<Inline>) {
    for value in values {
        if let (Some(Inline::Text(previous)), Inline::Text(current)) = (target.last_mut(), &value) {
            previous.push_str(current);
        } else {
            target.push(value);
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
            if let Some((tag, _)) = element_info(handle) {
                if tag == "script" || tag == "style" { return; }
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

fn is_heading(tag: &str) -> bool { matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") }
fn is_phonetic_class(class: &str) -> bool {
    class.contains("phonetic") || class.contains("pronunciation") || class == "ipa" || class == "pron"
}
fn is_pos_class(class: &str) -> bool {
    class.contains("part-of-speech") || class.contains("partofspeech") || class == "pos" || class.contains("grammar")
}
fn is_example_class(classes: &[String]) -> bool { classes.iter().any(|class| class == "example" || class == "eg" || class == "ex" || class.contains("example")) }
fn is_sense_class(classes: &[String]) -> bool { classes.iter().any(|class| class == "sense" || class.contains("definition") || class.contains("meaning")) }
fn is_sense_label_class(class: &str) -> bool { class == "sense-number" || class == "sense-label" || class == "sense-numbering" }
fn is_translation_class(class: &str) -> bool { class == "translation" || class == "gloss" || class == "trans" }

fn is_headword_class(class: &str) -> bool { class == "headword" || class == "entry-headword" || class == "head-word" }
#[cfg(test)]
mod tests {
    use super::parse_definition_html;
    use x_dict_domain::{DefinitionBlock, Inline};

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
}
