//! Typed entry parsing from a declarative shape recipe.
//!
//! Dictionary families mark the same things — a headword, a sense number, a
//! definition, a translation, an example — with different class names: Macmillan
//! writes `SENSE` and `CN-TRANS`, Oxford `sense` and `chn`, Merriam-Webster
//! `sblock` and `mw_zh`. What they share is the *shape*: senses nest under a
//! container, each holding a marker, a definition, translations and examples.
//!
//! A [`Recipe`] names the parts of one family. Parsing is written once against
//! the recipe, so a new dictionary is a table, not a parser.
//!
//! A part is named by its class **or** its tag: Collins COBUILD and English
//! Usage Guide write plain markup with semantic elements (`<en>`, `<zh>`), while
//! Macmillan and Merriam-Webster use classes. Only those exact names are read.
//! No CSS, selector, script or URL is interpreted, so a recipe cannot widen the
//! security boundary.

use markup5ever_rcdom::{Handle, NodeData, RcDom};
use html5ever::{parse_document, tendril::TendrilSink};
use x_dict_domain::{
    EntryHeader, EntryPresentation, PresentedExample, PresentedPhrase, PresentedSense,
    RelatedTerm, SecondarySection,
};

/// The names one dictionary family uses for the parts of an entry.
///
/// Each name is a class or a tag, compared lower case and whole. A recipe lists
/// what the source writes, in lower case.
#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    /// The headword element, usually a `span` or `h2` around the word.
    pub headword: &'static str,
    /// The pronunciation block; its text keeps the slashes the source adds.
    pub pronunciation: &'static str,
    /// The part-of-speech block.
    pub part_of_speech: &'static str,
    /// The inflection block, its forms separated by `|` or whitespace.
    pub inflections: &'static str,
    /// The outermost element of one sense. Its descendants are searched for
    /// the parts below.
    pub sense: &'static str,
    /// The sense number or letter.
    pub sense_marker: &'static str,
    /// The definition in the entry's own language.
    pub definition: &'static str,
    /// Elements, inside the definition, that hold anything but the definition
    /// itself (a caption's number, part of speech and gloss).
    pub definition_strip: &'static [&'static str],
    /// A translation of the definition, inside the definition or beside it.
    pub definition_translation: &'static str,
    /// The container of one example sentence.
    pub example: &'static str,
    /// The translation of an example, inside the example.
    pub example_translation: &'static str,
    /// Elements whose text never reaches a definition or an example.
    pub discard: &'static [&'static str],
    /// Sections after the senses: their class and the heading to show.
    pub sections: &'static [(&'static str, &'static str)],
    /// Whether the entry has no senses: its text is prose under a headword,
    /// with examples inline (a usage guide).
    pub prose: bool,
}

/// The Macmillan English Dictionary Online recipe.
pub const MACMILLAN: Recipe = Recipe {
    headword: "base",
    pronunciation: "pron",
    part_of_speech: "part-of-speech",
    inflections: "inflections",
    sense: "sense",
    sense_marker: "sense-num",
    definition: "definition",
    definition_translation: "cn-trans",
    // One paragraph per sentence; the `EXAMPLES` blocks only group them.
    example: "example",
    example_translation: "cn-trans",
    discard: &["synonyms", "thesaurus"],
    sections: &[
        ("entrylist", "Related words"),
        ("thessnippet", "Synonyms"),
        ("phr-xref", "Phrases"),
        ("pv-xref", "Phrasal verbs"),
        ("thesaurus", "Thesaurus"),
        ("collocations", "Collocations"),
        ("phrases", "Phrases"),
        ("phrasal-verbs", "Phrasal verbs"),
        ("word-family", "Word family"),
        ("usage", "Usage"),
    ],
    prose: false,
    definition_strip: &["cn-trans"],
};

/// The Oxford Advanced Learner's Dictionary (10th edition) recipe.
pub const OXFORD: Recipe = Recipe {
    headword: "headword",
    pronunciation: "phon",
    part_of_speech: "pos",
    inflections: "inflections",
    sense: "sense",
    // Oxford puts the number on the `li`, which the sense element sits in.
    sense_marker: "sensenum",
    definition: "def",
    definition_translation: "chn",
    example: "x",
    // The `li` around the sentence holds the translation, outside the `<span class="x">`.
    example_translation: "chn",
    discard: &["symbols", "sound", "audio_play_button", "xrefs", "chn"],
    sections: &[
        ("xrefs", "Related"),
        ("collocs", "Collocations"),
        ("idioms", "Idioms"),
        ("phrases", "Phrases"),
        ("phrasal_verbs", "Phrasal verbs"),
        ("phrasal_verb_links", "Phrasal verbs"),
    ],
    prose: false,
    definition_strip: &[],
};

/// The Merriam-Webster Advanced Learner's English-Chinese recipe.
pub const MERRIAM_WEBSTER: Recipe = Recipe {
    headword: "hw_txt",
    pronunciation: "hpron_word",
    part_of_speech: "fl",
    inflections: "inflections",
    sense: "sense",
    sense_marker: "sn_block_num",
    definition: "def_text",
    definition_translation: "mw_zh",
    example: "vi_content",
    example_translation: "mw_zh",
    discard: &["vis_w", "vis", "sblock_labels", "def_labels", "isyns", "syns", "mw_zh"],
    sections: &[
        ("otherwords", "Related words"),
        ("isyns", "Synonyms"),
        ("syns", "Synonyms"),
        ("dro", "Related"),
    ],
    prose: false,
    definition_strip: &["mw_zh"],
};

/// The recipe a dictionary family answers, if one is known.
///
/// Matching is on the catalog id and display name, case-insensitively: the
/// order matters, because one name can contain another.
pub fn recipe_for_dictionary(dictionary: &x_dict_domain::DictionaryMetadata) -> Option<&'static Recipe> {
    let id = dictionary.id.as_str().to_ascii_lowercase();
    let name = dictionary.name.to_ascii_lowercase();
    let has = |needle: &str| id.contains(needle) || name.contains(needle);
    if has("macmillan") {
        Some(&MACMILLAN)
    } else if has("牛津") || has("oxford") {
        Some(&OXFORD)
    } else if has("韦氏") || has("merriam") || has("webster") {
        Some(&MERRIAM_WEBSTER)
    } else if has("cobuild") {
        Some(&COLLINS_COBUILD)
    } else if has("reader") && has("digest") {
        Some(&READERS_DIGEST)
    } else if has("英文字用法指南") {
        Some(&ENGLISH_USAGE)
    } else {
        None
    }
}

pub(crate) fn is_collins_thesaurus(dictionary: &x_dict_domain::DictionaryMetadata) -> bool {
    dictionary.name.eq_ignore_ascii_case("Collins Thesaurus")
        || dictionary.id.as_str().contains("柯林斯同义词词典")
}

/// This edition writes a part-of-speech paragraph, then numbered synonym
/// groups. Phrases may carry their list on the next line, after an equals sign.
pub(crate) fn parse_collins_thesaurus(document: &Handle, headword: &str) -> Option<EntryPresentation> {
    let mut senses = Vec::new();
    let mut part = None;
    let mut phrase = None;
    for paragraph in find_all(document, "p") {
        let line = text_of(&paragraph, &[]);
        if line.is_empty() {
            continue;
        }
        if let Some(label) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            if let Some((marker, content)) = phrase.take() {
                push_thesaurus_sense(&mut senses, &mut part, marker, content);
            }
            part = non_empty(label.to_owned());
            continue;
        }
        if let Some((marker, content)) = line.split_once(' ')
            && marker.bytes().all(|byte| byte.is_ascii_digit())
        {
            if let Some((marker, content)) = phrase.take() {
                push_thesaurus_sense(&mut senses, &mut part, marker, content);
            }
            if let Some(synonyms) = content.strip_prefix('=') {
                push_thesaurus_sense(&mut senses, &mut part, marker.to_owned(), synonyms.trim().to_owned());
            } else {
                phrase = Some((marker.to_owned(), content.to_owned()));
            }
        } else if let Some((marker, content)) = phrase.take() {
            push_thesaurus_sense(&mut senses, &mut part, marker, format!("{content} {line}"));
        } else {
            // An unfamiliar record can still be read as HTML.
            return None;
        }
    }
    if let Some((marker, content)) = phrase {
        push_thesaurus_sense(&mut senses, &mut part, marker, content);
    }
    (!senses.is_empty()).then(|| EntryPresentation::new(
        EntryHeader::new(headword, None, None, Vec::new()),
        senses,
        Vec::new(),
    ))
}

fn push_thesaurus_sense(senses: &mut Vec<PresentedSense>, part: &mut Option<String>, marker: String, content: String) {
    let sense = PresentedSense::new(marker, content, "", Vec::new(), Vec::new());
    senses.push(match part.take() {
        Some(label) => sense.with_part_of_speech(label),
        None => sense,
    });
}

/// The Collins COBUILD English-Chinese recipe.
///
/// Each sense is a `div.collins_en_cn`; its caption holds the number, the part
/// of speech and the Chinese gloss, and its list holds the examples, whose
/// Chinese sits in a `span.chinese-text` in the paragraph below.
pub const COLLINS_COBUILD: Recipe = Recipe {
    headword: "word_key",
    pronunciation: "pron",
    part_of_speech: "st",
    inflections: "form",
    sense: "collins_en_cn",
    sense_marker: "num",
    // The caption holds the number, the part of speech, the gloss and then the
    // sentence, so the definition is the caption without the others.
    definition: "caption",
    definition_translation: "chinese-text",
    example: "p",
    example_translation: "chinese-text",
    discard: &[
        "chinese-text",
        "tts_button",
        "tips_sentence",
        "sound",
        "caption",
        "def_cn",
        "collins_content",
        "synonym",
        "note",
    ],
    sections: &[("synonym", "Synonyms")],
    prose: false,
    definition_strip: &["num", "st", "def_cn", "chinese-text", "tips_sentence"],
};

/// The Reader's Digest Use the Right Word recipe.
///
/// A usage guide: no numbered senses, one paragraph per word discussed, with
/// its examples inline and no translation.
pub const READERS_DIGEST: Recipe = Recipe {
    headword: "hw",
    pronunciation: "pron",
    part_of_speech: "pos",
    inflections: "inflections",
    sense: "paragraph",
    sense_marker: "bold",
    definition: "paragraph",
    definition_translation: "",
    example: "example",
    example_translation: "",
    discard: &["keys", "key"],
    sections: &[("keys", "Related words")],
    prose: true,
    definition_strip: &[],
};

/// The English Usage Guide (`英文字用法指南`) recipe.
///
/// Plain markup with semantic elements rather than classes: `<hd>` is the
/// headword, `<x>` a paragraph and `<en>`/`<cn>` an example and its
/// translation.
pub const ENGLISH_USAGE: Recipe = Recipe {
    headword: "hd",
    pronunciation: "pron",
    part_of_speech: "pos",
    inflections: "",
    sense: "x",
    sense_marker: "",
    definition: "x",
    definition_translation: "zh",
    example: "en",
    example_translation: "zh",
    discard: &["xgc", "hf", "hj", "zk", "fk", "lz", "zdk", "yd", "kcn", "l_ken"],
    sections: &[("xgc", "Related words")],
    prose: true,
    definition_strip: &[],
};

/// Reads one record into its typed presentation using `recipe`.
pub fn parse_entry(html: &str, recipe: &Recipe) -> EntryPresentation {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    parse_entry_document(&dom.document, recipe)
}

pub(crate) fn parse_entry_document(document: &Handle, recipe: &Recipe) -> EntryPresentation {
    let header = parse_header(document, recipe);
    if recipe.prose {
        return EntryPresentation::new(header, Vec::new(), parse_prose(document, recipe));
    }
    let mut groups = SenseGroups {
        active: header.part_of_speech().map(str::to_owned),
        ..SenseGroups::default()
    };
    let mut senses = Vec::new();
    collect_primary_senses(document, None, recipe, &mut groups, &mut senses);
    let sections = parse_sections(document, recipe, header.headword());
    EntryPresentation::new(header, senses, sections)
}

#[derive(Default)]
struct SenseGroups {
    active: Option<String>,
    next: Option<String>,
}

fn collect_primary_senses(
    handle: &Handle,
    container: Option<&Handle>,
    recipe: &Recipe,
    groups: &mut SenseGroups,
    senses: &mut Vec<PresentedSense>,
) {
    if is_active_content(handle) {
        return;
    }
    if (recipe.headword == OXFORD.headword && is_part(handle, "idioms"))
        || (recipe.headword == MERRIAM_WEBSTER.headword && is_part(handle, "dro"))
    {
        return;
    }
    if is_part(handle, recipe.sense) {
        if let Some(mut sense) = parse_sense(handle, container, recipe) {
            // COBUILD labels each sense. The other families put the label
            // in the headword block just before its first sense.
            let next = if recipe.sense == COLLINS_COBUILD.sense {
                find_in_sense(handle, recipe.part_of_speech, recipe)
                    .and_then(|part| non_empty(text_of(&part, recipe.discard)))
            } else {
                groups.next.take()
            };
            if let Some(part) = next.filter(|part| groups.active.as_ref() != Some(part)) {
                groups.active = Some(part.clone());
                sense = sense.with_part_of_speech(part);
            }
            senses.push(sense);
        }
        return;
    }
    if let Some(part) = lexical_group_label(handle, recipe) {
        groups.next = Some(part);
    }
    for child in handle.children.borrow().iter() {
        collect_primary_senses(child, Some(handle), recipe, groups, senses);
    }
}

fn lexical_group_label(handle: &Handle, recipe: &Recipe) -> Option<String> {
    let is_header = match recipe.headword {
        "base" => attribute(handle, "id").as_deref() == Some("headbar"),
        "headword" => has_class(handle, "webtop") && find_first(handle, recipe.headword).is_some(),
        "hw_txt" => has_class(handle, "hw_d") || has_class(handle, "hw_m"),
        _ => false,
    };
    is_header.then(|| find_first(handle, recipe.part_of_speech)).flatten()
        .and_then(|part| non_empty(text_of(&part, recipe.discard)))
}

/// The sections of a prose entry: its paragraphs, each keeping the examples in
/// it. A usage guide has no numbered senses, so the text is the section.
fn parse_prose(document: &Handle, recipe: &Recipe) -> Vec<SecondarySection> {
    // Each paragraph is one section, with the examples that belong to it. They
    // may be siblings of the paragraph rather than inside it, so the walk runs
    // over the container of a paragraph, not the paragraph alone.
    let mut paragraphs = Vec::new();
    for (container, handle) in outermost_with_container(document, recipe.definition) {
        let text = text_of(&handle, &[recipe.example]);
        let mut examples = read_examples(&handle, recipe);
        if let Some(container) = container
            && examples.is_empty()
        {
            examples = read_examples(&container, recipe);
        }
        let text = examples.iter().fold(text, |text, example| {
            let line = if example.chinese().is_empty() {
                example.english().to_owned()
            } else {
                format!("{} {}", example.english(), example.chinese())
            };
            let line = line.trim();
            if line.is_empty() || text.contains(line) { text } else { format!("{text} {line}") }
        });
        let text = text.trim().to_owned();
        if !text.is_empty() {
            paragraphs.push(SecondarySection::new("", text));
        }
    }
    paragraphs
}

/// The headword, its pronunciation, part of speech and inflections.
fn parse_header(document: &Handle, recipe: &Recipe) -> EntryHeader {
    let headword = find_all(document, recipe.headword)
        .into_iter()
        .find_map(|handle| non_empty(text_of(&handle, recipe.discard)))
        .unwrap_or_default();
    let mut pronunciation = find_first(document, recipe.pronunciation)
        .and_then(|handle| non_empty(text_of(&handle, recipe.discard).trim().trim_matches('/').to_owned()));
    let part_of_speech = find_first(document, recipe.part_of_speech)
        .and_then(|handle| non_empty(text_of(&handle, recipe.discard)));
    let mut inflections = find_first(document, recipe.inflections)
        .map(|handle| {
            text_of(&handle, recipe.discard)
                .split(['|', ','])
                .flat_map(|part| part.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
                .filter(|part| !part.is_empty() && part.chars().any(char::is_alphabetic))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if recipe.headword == COLLINS_COBUILD.headword {
        (pronunciation, inflections) = cobuild_header(document);
    }
    if inflections.is_empty()
        && recipe.headword == MACMILLAN.headword
        && let Some(forms) = find_first(document, "wordforms")
    {
        for form in find_all(&forms, "inflection-entry") {
            if let Some(value) = non_empty(text_of(&form, recipe.discard))
                && !value.eq_ignore_ascii_case(&headword)
                && !inflections.contains(&value)
            {
                inflections.push(value);
            }
        }
    }
    EntryHeader::new(headword, pronunciation, part_of_speech, inflections)
}

pub(crate) const COBUILD_AUDIO_ICONS: &[&str] = &["icon-speak-uk", "icon-speak-us", "icon-speak-form"];

fn cobuild_header(document: &Handle) -> (Option<String>, Vec<String>) {
    let pronunciations = find_first(document, "pron").map_or_else(Vec::new, |root| {
        let variants = find_all(&root, "pron");
        let mut readings = Vec::new();
        for node in variants.iter().filter(|node| !std::rc::Rc::ptr_eq(node, &root)) {
            let value = text_of(node, COBUILD_AUDIO_ICONS);
            if !value.is_empty() && !readings.contains(&value) {
                readings.push(value);
            }
        }
        if readings.is_empty() {
            readings.extend(non_empty(text_of(&root, COBUILD_AUDIO_ICONS)));
        }
        // An unmarked display form can duplicate the stress-marked IPA.
        let stressed: Vec<_> = readings.iter()
            .filter(|value| value.contains(['ˈ', 'ˌ']))
            .map(|value| value.replace(['ˈ', 'ˌ'], ""))
            .collect();
        readings.retain(|value| !stressed.contains(value));
        readings
    });
    let mut inflections = Vec::new();
    if let Some(forms) = find_first(document, "inflected_forms") {
        for node in find_all(&forms, "orth") {
            let form = text_of(&node, COBUILD_AUDIO_ICONS);
            if !form.is_empty() && !inflections.contains(&form) {
                inflections.push(form);
            }
        }
    }
    (non_empty(pronunciations.join(" · ")), inflections)
}

/// One sense: its marker, its definition, its translation and its examples.
fn parse_sense(sense: &Handle, container: Option<&Handle>, recipe: &Recipe) -> Option<PresentedSense> {
    let marker = sense_marker(sense, container, recipe);
    let definition_node = find_in_sense(sense, recipe.definition, recipe);
    let mut definition = definition_node.as_ref()
        .map(|handle| {
            let mut discard = recipe.definition_strip.to_vec();
            discard.push(recipe.definition_translation);
            text_of(handle, &discard)
        })
        .unwrap_or_default();
    let translation = definition_node.as_ref()
        .and_then(|node| definition_translation(sense, node, recipe))
        .map(|handle| text_of(&handle, &[]))
        .unwrap_or_default();
    // Some families split one gloss over several elements of the same class.
    // It is joined inside the definition or its container only, never across
    // the examples below them.
    let mut translation = if translation.is_empty() {
        String::new()
    } else if let Some(definition) = definition_node {
        join_parts(&definition, recipe.definition_translation, &translation)
    } else {
        translation
    };

    if !definition.is_empty() && recipe.headword == OXFORD.headword
        && let Some(context) = find_in_sense(sense, "dis-g", recipe)
    {
        if let Some(qualifier) = non_empty(text_of(&context, &["chn", "wrap"])) {
            definition = format!("({qualifier}) {definition}").trim_end().to_owned();
        }
        if let Some(gloss) = find_first(&context, "chn").and_then(|node| non_empty(text_of(&node, &[]))) {
            translation = format!("（{gloss}）{translation}");
        }
    }

    let examples = read_examples(sense, recipe);
    let children = nested_senses(sense, recipe);

    if definition.is_empty() && translation.is_empty() && examples.is_empty() && children.is_empty() {
        return None;
    }
    Some(PresentedSense::new(marker, definition, translation, examples, children))
}

/// The translation that belongs to the sense's definition.
///
/// It is inside the definition when the source nests it there (Macmillan), or
/// the first one after the definition (Oxford, Merriam-Webster). Searching from
/// the definition keeps a section heading's own translation out of it.
fn definition_translation(sense: &Handle, definition: &Handle, recipe: &Recipe) -> Option<Handle> {
    if let Some(inside) = find_first(definition, recipe.definition_translation) {
        return Some(inside);
    }
    // Oxford puts `<chn>` beside the `<span class="def">`, outside the sense's
    // own subtree, so the search runs over the whole containing element.
    let mut order = Vec::new();
    for child in sense.children.borrow().iter() {
        collect_in_order(child, recipe, &mut order);
    }
    let at = order.iter().position(|handle| std::rc::Rc::ptr_eq(handle, definition))?;
    order[at + 1..]
        .iter()
        .take_while(|handle| !is_part(handle, recipe.example))
        .find(|handle| is_part(handle, recipe.definition_translation))
        .cloned()
}

/// Elements owned by this sense, with examples kept as boundaries.
fn collect_in_order(handle: &Handle, recipe: &Recipe, order: &mut Vec<Handle>) {
    if is_part(handle, recipe.sense) || is_active_content(handle) {
        return;
    }
    if matches!(handle.data, NodeData::Element { .. }) {
        order.push(handle.clone());
    }
    if is_part(handle, recipe.example) {
        return;
    }
    for child in handle.children.borrow().iter() {
        collect_in_order(child, recipe, order);
    }
}

fn find_in_sense(sense: &Handle, part: &str, recipe: &Recipe) -> Option<Handle> {
    let mut elements = Vec::new();
    for child in sense.children.borrow().iter() {
        collect_in_order(child, recipe, &mut elements);
    }
    elements.into_iter().find(|handle| is_part(handle, part))
}

/// The number or letter a sense carries.
///
/// It is the marker element's own text, or — as in Oxford, where the `li`
/// around a sense holds `sensenum="1"` — the attribute on the sense element.
fn sense_marker(sense: &Handle, container: Option<&Handle>, recipe: &Recipe) -> String {
    if let Some(handle) = find_in_sense(sense, recipe.sense_marker, recipe) {
        let text = text_of(&handle, recipe.discard);
        if !text.is_empty() {
            return text;
        }
    }
    if let Some(container) = container
        && let Some(handle) = container.children.borrow().iter()
            .find(|handle| is_part(handle, recipe.sense_marker))
    {
        let text = text_of(&handle, recipe.discard);
        if !text.is_empty() {
            return text;
        }
    }
    // Oxford puts it on the sense element (`sensenum="1"`).
    let from_attribute = attribute(sense, recipe.sense_marker).unwrap_or_default();
    if !from_attribute.trim().is_empty() {
        return from_attribute.trim().to_owned();
    }
    String::new()
}

fn attribute(handle: &Handle, wanted: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &handle.data else { return None };
    attrs.borrow().iter()
        .find(|attr| attr.name.local.as_ref().eq_ignore_ascii_case(wanted))
        .map(|attr| attr.value.to_string())
}

/// The senses inside a sense: the outermost ones below it.
fn nested_senses(sense: &Handle, recipe: &Recipe) -> Vec<PresentedSense> {
    // Start below the sense: a match on the sense itself would be this one again.
    let mut found = Vec::new();
    for child in sense.children.borrow().iter() {
        collect_topmost_in(child, recipe.sense, Some(sense), &mut found);
    }
    found
        .into_iter()
        .filter_map(|(container, child)| parse_sense(&child, container.as_ref(), recipe))
        .collect()
}

/// Like [`collect_topmost_with_container`], for a subtree entered from outside.
fn collect_topmost_in(
    handle: &Handle,
    wanted: &str,
    container: Option<&Handle>,
    found: &mut Vec<(Option<Handle>, Handle)>,
) {
    if is_part(handle, wanted) {
        found.push((container.cloned(), handle.clone()));
        return;
    }
    for child in handle.children.borrow().iter() {
        collect_topmost_in(child, wanted, Some(handle), found);
    }
}

/// Every example under `root`, each with the translation that belongs to it.
///
/// An example and its translation are siblings in some families (Oxford's
/// `<li>` holds `<span class="x">` and `<chn>`), so each is read from the
/// container of the example's outermost match.
fn read_examples(root: &Handle, recipe: &Recipe) -> Vec<PresentedExample> {
    let mut found = Vec::new();
    collect_examples(root, recipe, &mut found);
    found
}

fn collect_examples(handle: &Handle, recipe: &Recipe, found: &mut Vec<PresentedExample>) {
    let children = handle.children.borrow();
    for (index, child) in children.iter().enumerate() {
        // A paragraph is itself the root in the usage guide, but any other
        // sense met during this walk owns its own examples.
        if is_part(child, recipe.sense) || is_active_content(child) {
            continue;
        }
        if is_part(child, recipe.example) {
            let english = text_of(child, &[recipe.example_translation]);
            if english.is_empty() {
                continue;
            }
            let translation = find_first(child, recipe.example_translation).or_else(|| {
                children[index + 1..].iter()
                    .take_while(|sibling| {
                        !is_part(sibling, recipe.sense)
                            && (!is_part(sibling, recipe.example)
                                || text_of(sibling, &[recipe.example_translation]).is_empty())
                    })
                    .find_map(|sibling| find_first(sibling, recipe.example_translation))
            });
            let chinese = translation.map_or_else(String::new, |node| text_of(&node, &[]));
            found.push(PresentedExample::new(english, chinese));
        } else {
            collect_examples(child, recipe, found);
        }
    }
}


/// Every part of `wanted` under `root`, joined, when the first part alone is
/// not the whole gloss (`跑` ; `奔跑` in one caption).
///
/// `first` is the part already found; the join happens only when `root` holds
/// more than one, so a single gloss keeps its own punctuation.
fn join_parts(root: &Handle, wanted: &str, first: &str) -> String {
    let mut parts = Vec::new();
    collect_all_limited(root, wanted, &mut parts, 8);
    if parts.len() < 2 {
        return first.to_owned();
    }
    // The source writes its own separator between the parts, which `text_of`
    // keeps only inside a part; joining with the same one reads as the source.
    parts
        .into_iter()
        .map(|handle| text_of(&handle, &[]))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(";")
}

fn collect_all_limited(handle: &Handle, wanted: &str, found: &mut Vec<Handle>, limit: usize) {
    if found.len() >= limit {
        return;
    }
    if is_part(handle, wanted) {
        found.push(handle.clone());
        return;
    }
    for child in handle.children.borrow().iter() {
        collect_all_limited(child, wanted, found, limit);
    }
}

/// Reads sections by their source wrappers, retaining phrase and link boundaries.
fn parse_sections(document: &Handle, recipe: &Recipe, headword: &str) -> Vec<SecondarySection> {
    let mut sections = Vec::new();
    for (class, heading) in recipe.sections {
        let roots = find_all(document, class);
        match *class {
            "xrefs" => {
                for (kind, label) in [
                    ("syn", "Synonyms"), ("opp", "Antonyms"), ("see", "See also"),
                    ("cp", "Compare"), ("", *heading),
                ] {
                    let links = read_related_links(roots.iter().filter(|root| {
                        let relation = attribute(root, "xt").unwrap_or_default();
                        if kind.is_empty() {
                            !matches!(relation.as_str(), "syn" | "opp" | "see" | "cp")
                        } else {
                            relation == kind
                        }
                    }), "");
                    if !links.is_empty() {
                        sections.push(SecondarySection::from_links(label, links));
                    }
                }
                if sections.iter().any(|section| !section.links().is_empty()) {
                    continue;
                }
            }
            "idioms" => {
                let mut phrases = Vec::new();
                for root in &roots {
                    for node in find_all(root, "idm-g") {
                        if let Some(phrase) = read_oxford_idiom(&node)
                            && !phrases.contains(&phrase)
                        {
                            phrases.push(phrase);
                        }
                    }
                }
                if !phrases.is_empty() {
                    sections.push(SecondarySection::from_phrases(*heading, phrases));
                    continue;
                }
            }
            "dro" => {
                let mut verbs = Vec::new();
                let mut idioms = Vec::new();
                for root in &roots {
                    if let Some(phrase) = read_webster_phrase(root) {
                        let kind = find_first(root, "gram_internal")
                            .map(|node| text_of(&node, &[]));
                        let group = if kind.as_deref() == Some("phrasal verb") {
                            &mut verbs
                        } else {
                            &mut idioms
                        };
                        if !group.contains(&phrase) {
                            group.push(phrase);
                        }
                    }
                }
                for (label, phrases) in [("Phrasal verbs", verbs), ("Idioms", idioms)] {
                    if !phrases.is_empty() {
                        sections.push(SecondarySection::from_phrases(label, phrases));
                    }
                }
                if sections.iter().any(|section| !section.phrases().is_empty()) {
                    continue;
                }
            }
            "entrylist" | "thessnippet" | "phr-xref" | "pv-xref" | "phrasal_verb_links"
            | "otherwords" | "isyns" | "syns" | "synonym" => {
                let links = read_related_links(roots.iter(), headword);
                if !links.is_empty() {
                    if let Some(position) = sections.iter().position(|section| {
                        section.heading() == *heading && !section.links().is_empty()
                    }) {
                        let mut combined = sections[position].links().to_vec();
                        for link in links {
                            if !combined.contains(&link) {
                                combined.push(link);
                            }
                        }
                        sections[position] = SecondarySection::from_links(*heading, combined);
                    } else {
                        sections.push(SecondarySection::from_links(*heading, links));
                    }
                    continue;
                }
                if matches!(*class, "entrylist" | "thessnippet" | "isyns") {
                    continue;
                }
            }
            _ => {}
        }
        for handle in roots {
            let content = text_of(&handle, &[]).trim().to_owned();
            if content.is_empty() || sections.iter().any(|section| section.heading() == *heading) {
                continue;
            }
            sections.push(SecondarySection::new(*heading, content));
        }
    }
    sections
}

fn read_related_links<'a>(roots: impl IntoIterator<Item = &'a Handle>, headword: &str) -> Vec<RelatedTerm> {
    let mut links = Vec::new();
    for root in roots {
        for anchor in find_all(root, "a") {
            if is_part(&anchor, "cattitle") {
                continue;
            }
            let Some(target) = attribute(&anchor, "href")
                .and_then(|href| crate::html::parse_entry_href(&href))
            else {
                continue;
            };
            let label = if is_part(&anchor, "otherwords") {
                text_of(&anchor, &["span"])
            } else {
                text_of(&anchor, &["sound", "symbols", "audio_play_button"])
            };
            if label.is_empty() || target.eq_ignore_ascii_case(headword) {
                continue;
            }
            let link = RelatedTerm { label, target };
            if !links.contains(&link) {
                links.push(link);
            }
        }
    }
    links
}

fn read_oxford_idiom(root: &Handle) -> Option<PresentedPhrase> {
    let title = non_empty(text_of(&find_first(root, "idm")?, &[]))?;
    let senses = outermost_with_container(root, OXFORD.sense)
        .into_iter()
        .filter_map(|(container, sense)| parse_sense(&sense, container.as_ref(), &OXFORD))
        .collect();
    Some(phrase_with_fallback(root, title, senses, &["idm", "audio_play_button"]))
}

fn read_webster_phrase(root: &Handle) -> Option<PresentedPhrase> {
    let title = non_empty(text_of(&find_first(root, "dre")?, &[]))?;
    let mut senses = Vec::new();
    for (_, block) in outermost_with_container(root, "sblock") {
        let number = find_first(&block, MERRIAM_WEBSTER.sense_marker)
            .map_or_else(String::new, |node| text_of(&node, &[]));
        for (container, node) in outermost_with_container(&block, MERRIAM_WEBSTER.sense) {
            let recipe = if find_in_sense(&node, MERRIAM_WEBSTER.definition, &MERRIAM_WEBSTER).is_some() {
                MERRIAM_WEBSTER
            } else if find_in_sense(&node, "both_text", &MERRIAM_WEBSTER).is_some() {
                Recipe { definition: "both_text", ..MERRIAM_WEBSTER }
            } else {
                Recipe { definition: "dx", ..MERRIAM_WEBSTER }
            };
            let letter = find_in_sense(&node, "sn_letter", &recipe)
                .map_or_else(String::new, |node| text_of(&node, &[]));
            if let Some(sense) = parse_sense(&node, container.as_ref(), &recipe) {
                senses.push(sense.with_marker(format!("{number}{letter}")));
            }
        }
    }
    Some(phrase_with_fallback(root, title, senses, &["dro_line"]))
}

fn phrase_with_fallback(root: &Handle, title: String, mut senses: Vec<PresentedSense>, discard: &[&str]) -> PresentedPhrase {
    if senses.is_empty()
        && let Some(text) = non_empty(text_of(root, discard))
    {
        senses.push(PresentedSense::new("", text, "", Vec::new(), Vec::new()));
    }
    PresentedPhrase::new(title, senses)
}

fn has_class(handle: &Handle, wanted: &str) -> bool {
    element_classes(handle).is_some_and(|classes| classes.iter().any(|class| class == wanted))
}

/// Whether `handle` is the part `wanted` names: its class, or its tag.
///
/// Families differ in which they use: Macmillan marks a translation with
/// `class="CN-TRANS"`, Oxford with a `<chn>` element.
fn is_part(handle: &Handle, wanted: &str) -> bool {
    if wanted.is_empty() || is_active_content(handle) {
        return false;
    }
    if has_class(handle, wanted) {
        return true;
    }
    match &handle.data {
        NodeData::Element { name, .. } => name.local.as_ref().eq_ignore_ascii_case(wanted),
        _ => false,
    }
}

/// Every outermost match of `wanted`, each with the element it was found in.
///
/// The container is what a number written beside the match (rather than inside
/// it) is read from.
fn outermost_with_container(handle: &Handle, wanted: &str) -> Vec<(Option<Handle>, Handle)> {
    let mut found = Vec::new();
    collect_topmost_with_container(handle, wanted, None, &mut found);
    found
}

fn collect_topmost_with_container(
    handle: &Handle,
    wanted: &str,
    container: Option<&Handle>,
    found: &mut Vec<(Option<Handle>, Handle)>,
) {
    if is_active_content(handle) {
        return;
    }
    if is_part(handle, wanted) {
        found.push((container.cloned(), handle.clone()));
        return;
    }
    for child in handle.children.borrow().iter() {
        collect_topmost_with_container(child, wanted, Some(handle), found);
    }
}


/// Every element with exactly the class `wanted`, in document order.
fn find_all(handle: &Handle, wanted: &str) -> Vec<Handle> {
    let mut found = Vec::new();
    collect_all(handle, wanted, &mut found);
    found
}

fn collect_all(handle: &Handle, wanted: &str, found: &mut Vec<Handle>) {
    if is_active_content(handle) {
        return;
    }
    if is_part(handle, wanted) {
        found.push(handle.clone());
    }
    for child in handle.children.borrow().iter() {
        collect_all(child, wanted, found);
    }
}

/// The first element with exactly the class `wanted`.
fn find_first(handle: &Handle, wanted: &str) -> Option<Handle> {
    if wanted.is_empty() || is_active_content(handle) {
        return None;
    }
    if is_part(handle, wanted) {
        return Some(handle.clone());
    }
    handle.children.borrow().iter().find_map(|child| find_first(child, wanted))
}

fn element_classes(handle: &Handle) -> Option<Vec<String>> {
    let NodeData::Element { attrs, .. } = &handle.data else { return None };
    attrs.borrow().iter().find_map(|attr| {
        attr.name.local.as_ref().eq_ignore_ascii_case("class").then(|| {
            attr.value.split_whitespace().map(str::to_ascii_lowercase).collect()
        })
    })
}

/// Every text node under `handle` except inside an element of one of `discard`.
fn text_of(handle: &Handle, discard: &[&str]) -> String {
    let mut text = String::new();
    collect_text(handle, discard, &mut text);
    normalize(&text)
}


fn collect_text(handle: &Handle, discard: &[&str], text: &mut String) {
    match &handle.data {
        NodeData::Text { contents } => text.push_str(contents.borrow().as_ref()),
        NodeData::Element { .. } => {
            if is_active_content(handle) || discard.iter().any(|part| is_part(handle, part)) {
                return;
            }
            for child in handle.children.borrow().iter() {
                collect_text(child, discard, text);
            }
        }
        _ => {}
    }
}

fn is_active_content(handle: &Handle) -> bool {
    matches!(&handle.data, NodeData::Element { name, .. }
        if crate::html::DISCARDED_SUBTREES.contains(&name.local.as_ref()))
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn non_empty(value: String) -> Option<String> {
    let value = value.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::{parse_entry, recipe_for_dictionary, MACMILLAN, OXFORD, MERRIAM_WEBSTER};
    use x_dict_domain::{DictionaryId, DictionaryMetadata};

    /// Macmillan marks a translation with a class, inside the definition.
    const MACMILLAN_RECORD: &str = r#"
        <span class="BASE">close</span>
        <span class="PART-OF-SPEECH">verb</span>
        <span class="PRON"> /kləʊz/ </span>
        <ol class="senses">
          <li><div class="SENSE"><div class="SENSE-BODY">
            <div class="SENSE-NUM">1</div>
            <span class="DEFINITION">to shut something <span class="CN-TRANS">关；闭</span></span>
            <div class="EXAMPLES"><p class="EXAMPLE">Close the door. <span class="CN-TRANS">关上门。</span></p></div>
          </div></div></li>
        </ol>
    "#;

    /// Oxford marks it with a `<chn>` element, a sibling of the definition.
    const OXFORD_RECORD: &str = r#"
        <h1 class="headword">close1</h1>
        <span class="phon">/kləʊz/</span>
        <span class="pos">verb</span>
        <h2 class="shcut">window/door, etc.<shcutT><chn>窗、门等</chn></shcutT></h2>
        <li class="sense" sensenum="1">
          <span class="def">to put something into a position</span>
          <defT><chn>关；关闭</chn></defT>
          <ul class="examples">
            <li><span class="x">He closed the door.</span><oT><chn>他关上了门。</chn></oT></li>
          </ul>
        </li>
    "#;

    #[test]
    fn oxford_keeps_reference_types_and_idiom_senses_separate() {
        let entry = parse_entry(r#"
            <span class="headword">close</span>
            <li class="sense"><span class="def">to shut</span>
              <span class="xrefs" xt="syn"><span>synonym</span><a href="entry://shut_2">shut</a></span>
              <span class="xrefs" xt="opp"><a href="entry://open">open</a></span>
            </li>
            <div class="idioms"><span class="idioms_heading">Idioms</span>
              <span class="idm-g"><span class="idm">close ranks</span>
                <ol><li class="sense" sensenum="1"><span class="def">work together</span><chn>抱团</chn>
                  <ul><li><span class="x">The leaders closed ranks.</span><chn>领导们抱团了。</chn></li></ul>
                </li></ol>
              </span>
            </div>
            <aside class="phrasal_verb_links"><a href="entry://close-down_1#id">close down</a></aside>
            "#, &OXFORD);
        assert_eq!(entry.senses().len(), 1);
        let [synonyms, antonyms, idioms, verbs] = entry.secondary_sections() else {
            panic!("expected four separate sections");
        };
        assert_eq!(synonyms.heading(), "Synonyms");
        assert_eq!(synonyms.links()[0].label, "shut");
        assert_eq!(synonyms.links()[0].target, "shut_2");
        assert_eq!(antonyms.heading(), "Antonyms");
        assert_eq!(verbs.links()[0].target, "close-down_1");
        let idiom = &idioms.phrases()[0];
        assert_eq!(idiom.title(), "close ranks");
        let sense = &idiom.senses()[0];
        assert_eq!(sense.marker(), "1");
        assert_eq!(sense.chinese_definition(), "抱团");
        assert_eq!(sense.examples()[0].chinese(), "领导们抱团了。");
    }

    #[test]
    fn webster_preserves_phrasal_verb_subsenses_and_related_words() {
        let entry = parse_entry(r#"
            <span class="hw_txt">close</span>
            <a class="otherwords" href="entry://closed">closed<span> (adjective)</span></a>
            <a class="otherwords" href="entry://closed">closed<span> (adjective)</span></a>
            <div class="dro"><div class="dro_line"><h2 class="dre">close down</h2>
              <span class="gram_internal">phrasal verb</span></div>
              <div class="sblock"><strong class="sn_block_num">1</strong><div class="scnt">
                <div class="sense"><strong class="sn_letter">a</strong>
                  <span class="def_text">stop operating</span><span class="mw_zh">停业</span>
                  <div class="vi_content">The store closed down.<span class="mw_zh">店铺停业了。</span></div>
                </div>
              </div></div>
            </div>
            "#, &MERRIAM_WEBSTER);
        assert!(entry.senses().is_empty());
        let [related, verbs] = entry.secondary_sections() else { panic!("expected two sections"); };
        assert_eq!(related.links().len(), 1);
        assert_eq!(related.links()[0].label, "closed");
        let sense = &verbs.phrases()[0].senses()[0];
        assert_eq!(sense.marker(), "1a");
        assert_eq!(sense.english_definition(), "stop operating");
        assert_eq!(sense.examples()[0].chinese(), "店铺停业了。");
    }

    /// Merriam-Webster writes the number in the block that holds the sense.
    const WEBSTER_RECORD: &str = r#"
        <span class="hw_txt">close</span>
        <span class="hpron_word">/kloʊz/</span>
        <span class="fl">verb</span>
        <div class="sblock_c">
          <strong class="sn_block_num">1</strong>
          <div class="sense">
            <span class="def_text">to move a door so that nothing passes</span>
            <span class="mw_zh">关闭</span>
            <div class="vis_w"><ul class="vis"><li class="vi"><div class="vi_content">Please close the door.<span class="mw_zh">请关上门。</span></div></li></ul></div>
          </div>
        </div>
    "#;

    fn metadata(id: &str, name: &str) -> DictionaryMetadata {
        DictionaryMetadata { id: DictionaryId::new(id).expect("id"), name: name.to_owned() }
    }

    #[test]
    fn a_family_is_matched_by_id_or_name() {
        assert!(recipe_for_dictionary(&metadata("Macmillan/a.mdx", "Macmillan")).is_some());
        assert!(recipe_for_dictionary(&metadata("牛津10/a.mdx", "牛津高阶英汉双解第10版")).is_some());
        assert!(recipe_for_dictionary(&metadata("韦氏高阶/a.mdx", "韦氏高阶英汉双解词典")).is_some());
        assert!(recipe_for_dictionary(&metadata("other/a.mdx", "Some Other")).is_none());
    }

    #[test]
    fn a_class_marked_family_keeps_its_senses_and_translations() {
        let entry = parse_entry(MACMILLAN_RECORD, &MACMILLAN);
        assert_eq!(entry.header().headword(), "close");
        assert_eq!(entry.header().phonetic(), Some("kləʊz"));
        let senses = entry.senses();
        assert_eq!(senses.len(), 1);
        assert_eq!(senses[0].marker(), "1");
        assert_eq!(senses[0].english_definition(), "to shut something");
        assert_eq!(senses[0].chinese_definition(), "关；闭");
        assert_eq!(senses[0].examples()[0].english(), "Close the door.");
        assert_eq!(senses[0].examples()[0].chinese(), "关上门。");
    }

    #[test]
    fn sibling_examples_get_their_own_gloss_and_child_examples_stay_with_the_child() {
        let entry = parse_entry(r#"<li class="sense" sensenum="1"><span class="def">primary</span>
          <div><span class="x">First.</span><chn>第一句</chn>
          <span class="x">Second.</span><chn>第二句</chn></div>
          <ul><li class="sense" sensenum="a"><span class="def">secondary</span>
          <div><span class="x">For the child.</span><chn>子义项</chn></div></li></ul></li>"#, &OXFORD);
        let sense = &entry.senses()[0];
        assert_eq!(sense.chinese_definition(), "");
        assert_eq!(sense.examples().iter().map(|example| example.chinese()).collect::<Vec<_>>(), ["第一句", "第二句"]);
        assert_eq!(sense.children()[0].examples()[0].chinese(), "子义项");
    }

    #[test]
    fn a_tag_marked_family_reads_the_translation_beside_the_definition() {
        let entry = parse_entry(OXFORD_RECORD, &OXFORD);
        let senses = entry.senses();
        assert_eq!(senses.len(), 1, "the section heading is not a sense");
        // The number is an attribute on the `li`.
        assert_eq!(senses[0].marker(), "1");
        assert_eq!(senses[0].english_definition(), "to put something into a position");
        assert_eq!(
            senses[0].chinese_definition(),
            "关；关闭",
            "the gloss belongs to the definition, not to the heading above it"
        );
        assert_eq!(senses[0].examples()[0].english(), "He closed the door.");
        assert_eq!(senses[0].examples()[0].chinese(), "他关上了门。");
    }

    #[test]
    fn a_family_whose_number_sits_above_the_sense_still_numbers_it() {
        let entry = parse_entry(WEBSTER_RECORD, &MERRIAM_WEBSTER);
        assert_eq!(entry.header().headword(), "close");
        let senses = entry.senses();
        assert_eq!(senses.len(), 1);
        assert_eq!(senses[0].marker(), "1", "the number precedes the sense");
        assert_eq!(senses[0].english_definition(), "to move a door so that nothing passes");
        assert_eq!(senses[0].chinese_definition(), "关闭");
        assert_eq!(senses[0].examples()[0].chinese(), "请关上门。");
    }

    #[test]
    fn an_example_does_not_keep_its_own_translation_in_the_sentence() {
        let entry = parse_entry(MACMILLAN_RECORD, &MACMILLAN);
        let example = &entry.senses()[0].examples()[0];
        assert!(!example.english().contains("关上门"), "the sentence is English alone");
    }

    #[test]
    fn a_record_without_senses_yields_nothing_rather_than_noise() {
        let entry = parse_entry("<p>unrelated</p>", &MACMILLAN);
        assert!(entry.senses().is_empty());
        assert_eq!(entry.header().headword(), "");
    }
}

#[cfg(test)]
mod family_tests {
    use super::{
        parse_entry, recipe_for_dictionary, COLLINS_COBUILD, ENGLISH_USAGE, READERS_DIGEST,
    };
    use x_dict_domain::{DictionaryId, DictionaryMetadata};

    /// Collins COBUILD: a caption holding the number, part of speech and gloss,
    /// then the sentence; the examples are list items below it.
    const COBUILD_RECORD: &str = r#"
        <span class="word_key">run</span>
        <span class="pron">rʌn</span>
        <div class="collins_en_cn example">
          <div class="caption">
            <span class="num">1</span>
            <span class="st">VERB</span>
            <span class="def_cn"><span class="chinese-text">跑</span>;<span class="chinese-text">奔跑</span></span>
            When you <b>run</b>, you move more quickly than when you walk.
          </div>
          <ul>
            <li><p>I ran back to the telephone.</p><p><span class="chinese-text">我跑回到电话机旁。</span></p></li>
          </ul>
        </div>
        <div class="synonym"><b>SYN </b><span class="form">race</span></div>
    "#;

    /// A usage guide: prose paragraphs, examples inline, no translations.
    const DIGEST_RECORD: &str = r#"
        <div class="hw">afraid</div>
        <div class="keys"><span class="key">aghast</span>; <span class="key">alarmed</span></div>
        <div class="paragraph"><span class="bold">Afraid</span> means showing fear.
          <span class="example">She's afraid of dogs.</span></div>
        <div class="paragraph"><span class="bold">Frightened</span> suggests fear of harm.</div>
    "#;

    /// A usage guide written in semantic elements rather than classes.
    const USAGE_RECORD: &str = r#"
        <hd>afraid</hd>
        <xgc><a href="entry://aghast"><h>aghast</h></a><hf>, </hf></xgc>
        <div class="content">
          <div class="ep">
            <x><xg>Afraid</xg><zh>是表示畏懼的意思。</zh></x>
            <yl><en>She's afraid of dogs</en><cn><zh>她怕狗</zh></cn></yl>
            <yl><en>We are afraid to walk there</en><cn><zh>我們不敢在那裡走</zh></cn></yl>
          </div>
        </div>
    "#;

    fn metadata(id: &str, name: &str) -> DictionaryMetadata {
        DictionaryMetadata { id: DictionaryId::new(id).expect("id"), name: name.to_owned() }
    }

    #[test]
    fn the_remaining_families_are_matched() {
        assert!(recipe_for_dictionary(&metadata("collins cobuild/a.mdx", "Collins COBUILD Dictionary Online")).is_some());
        assert!(recipe_for_dictionary(&metadata("r/a.mdx", "Reader's Digest Use the Right Word")).is_some());
        assert!(recipe_for_dictionary(&metadata("英文字用法指南/a.mdx", "英文字用法指南")).is_some());
    }

    #[test]
    fn a_caption_keeps_its_sentence_and_drops_its_furniture() {
        let entry = parse_entry(COBUILD_RECORD, &COLLINS_COBUILD);
        assert_eq!(entry.header().headword(), "run");
        let senses = entry.senses();
        assert_eq!(senses.len(), 1);
        assert_eq!(senses[0].marker(), "1");
        assert_eq!(
            senses[0].english_definition(),
            "When you run, you move more quickly than when you walk."
        );
        assert_eq!(senses[0].chinese_definition(), "跑;奔跑");
        assert_eq!(senses[0].examples()[0].english(), "I ran back to the telephone.");
        assert_eq!(senses[0].examples()[0].chinese(), "我跑回到电话机旁。");
    }

    #[test]
    fn cobuild_uses_ipa_and_orthography_instead_of_audio_furniture() {
        let entry = parse_entry(r#"
            <span class="word_key">finish</span>
            <span class="pron">
              <a><span class="pron">f<span>ɪ</span>nɪʃ</span><span class="icon-speak-uk"></span></a>
              <a><span class="pron">ˈfɪnɪʃ</span><span class="icon-speak-uk"></span></a>
              <a><span class="pron">ˈfɪnɪʃ</span><span class="icon-speak-us"></span></a>
            </span>
            <span class="inflected_forms"><span>Word forms</span>
              <a class="orth">finishes<span class="icon-speak-form"></span></a>
              <a class="orth">finishing</a><a class="orth">finished</a>
            </span>
            "#, &COLLINS_COBUILD);
        assert_eq!(entry.header().phonetic(), Some("ˈfɪnɪʃ"));
        assert_eq!(entry.header().inflections(), ["finishes", "finishing", "finished"]);
    }

    #[test]
    fn a_prose_entry_keeps_its_paragraphs_in_order() {
        let entry = parse_entry(DIGEST_RECORD, &READERS_DIGEST);
        assert_eq!(entry.header().headword(), "afraid");
        assert!(entry.senses().is_empty(), "a usage guide has no numbered senses");
        let sections = entry.secondary_sections();
        assert_eq!(sections.len(), 2);
        assert!(sections[0].content().starts_with("Afraid means showing fear."));
        assert!(sections[1].content().starts_with("Frightened suggests fear of harm."));
    }

    #[test]
    fn a_semantic_markup_guide_keeps_each_example_with_its_translation() {
        let entry = parse_entry(USAGE_RECORD, &ENGLISH_USAGE);
        assert_eq!(entry.header().headword(), "afraid");
        let sections = entry.secondary_sections();
        assert_eq!(sections.len(), 1);
        let text = sections[0].content();
        assert!(text.contains("afraid of dogs"), "the sentence is kept: {text}");
        assert!(text.contains("她怕狗"), "its translation is kept beside it: {text}");
    }
}
