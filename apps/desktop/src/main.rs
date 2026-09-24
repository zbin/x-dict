//! x-dict GPUI desktop composition root.

use std::path::PathBuf;

use gpui_kit::{AppContext, WindowBounds, WindowOptions, px, size};
use x_dict_core::{DictionaryCatalog, DictionaryService};
use x_dict_domain::{DefinitionBlock, DefinitionDocument, DictionaryId, Inline};
use x_dict_gpui::{AppShell, SearchQuerySubmitted, SearchResult, SearchResultEntry};

fn main() {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    let root = arguments.iter().find(|argument| !argument.to_string_lossy().starts_with("--")).map(PathBuf::from);
    let requested_ids = arguments
        .iter()
        .filter_map(|argument| argument.to_str())
        .filter_map(|argument| argument.strip_prefix("--dictionary="))
        .flat_map(|value| value.split(',').map(str::to_owned).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let catalog = root
        .as_deref()
        .map(DictionaryCatalog::discover)
        .unwrap_or_else(DictionaryCatalog::discover_default);
    let scope = DictionaryScope::from_requested_ids(&catalog, requested_ids);
    let status = catalog_status(&catalog, &scope);
    let service = DictionaryService::with_default_cache(catalog);

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::centered(size(px(1180.), px(760.)), cx)),
                titlebar: Some(gpui_kit::TitlebarOptions {
                    title: Some("x-dict".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let status = status.clone();
                let scope = scope.clone();
                cx.new(move |cx| {
                    AppShell::new_with_result_callback_and_status(window, cx, status, move |event| {
                        lookup(&service, &scope, event)
                    })
                })
            },
        )
        .expect("failed to open x-dict window");
    });
}

/// The dictionaries searched by a desktop session.
///
/// `All` is represented as an empty ID list when handed to the core service,
/// preserving the service's stable catalog ordering. `Selected` keeps the
/// requested IDs for the lifetime of the window, even when an ID is absent;
/// the service then reports that missing dictionary as a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictionaryScope {
    /// Search all discovered dictionaries.
    All,
    /// Search only the requested dictionary IDs.
    Selected(Vec<DictionaryId>),
}

impl DictionaryScope {
    /// Creates a scope containing all discovered dictionaries.
    pub fn all() -> Self {
        Self::All
    }

    /// Creates a scope containing the supplied dictionary IDs.
    pub fn selected(ids: Vec<DictionaryId>) -> Self {
        Self::Selected(ids)
    }


    fn from_requested_ids(_catalog: &DictionaryCatalog, requested: Vec<String>) -> Self {
        let ids = requested
            .into_iter()
            .filter_map(|value| value.parse::<DictionaryId>().ok())
            .collect::<Vec<_>>();
        if ids.is_empty() { Self::All } else { Self::Selected(ids) }
    }

    /// Returns true when this session searches every discovered dictionary.
    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }

    /// Returns selected IDs, or an empty slice for the all-dictionaries scope.
    pub fn dictionary_ids(&self) -> &[DictionaryId] {
        self.ids_for_lookup()
    }

    fn ids_for_lookup(&self) -> &[DictionaryId] {
        match self {
            Self::All => &[],
            Self::Selected(ids) => ids,
        }
    }

    fn status(&self, catalog: &DictionaryCatalog) -> String {
        match self {
            Self::All => format!("Scope: all {} discovered dictionaries.", catalog.entries().len()),
            Self::Selected(ids) => format!("Scope: {} selected dictionary(s): {}.", ids.len(), ids.iter().map(DictionaryId::as_str).collect::<Vec<_>>().join(", ")),
        }
    }
}


fn catalog_status(catalog: &DictionaryCatalog, scope: &DictionaryScope) -> String {
    let root = catalog
        .root()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "<unavailable>".to_owned());
    let count = catalog.entries().len();
    let dictionaries = if count == 0 {
        format!("No dictionaries found in {root}.")
    } else {
        format!("{count} dictionary(s) loaded from {root}.")
    };
    format!("{dictionaries} {}", scope.status(catalog))
}

fn lookup(service: &DictionaryService, scope: &DictionaryScope, event: SearchQuerySubmitted) -> SearchResult {
    let report = service.lookup(scope.ids_for_lookup(), event.query());
    SearchResult {
        entries: report
            .response
            .entries
            .into_iter()
            .map(|entry| SearchResultEntry {
                dictionary: entry.dictionary.name,
                headword: entry.headword,
                definition: format_document(&entry.document),
            })
            .collect(),
        diagnostics: report.diagnostics.into_iter().map(|d| d.message).collect(),
    }
}


fn format_document(document: &DefinitionDocument) -> String {
    let mut lines = Vec::new();
    for block in &document.blocks {
        format_block(block, 0, &mut lines);
    }
    if lines.is_empty() {
        "(definition is empty)".to_owned()
    } else {
        lines.join("\n")
    }
}

fn format_block(block: &DefinitionBlock, depth: usize, lines: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    match block {
        DefinitionBlock::Headword(headword) => {
            let mut labels = Vec::new();
            if let Some(phonetic) = &headword.phonetic { labels.push(format!("/{phonetic}/")); }
            if let Some(part_of_speech) = &headword.part_of_speech { labels.push(part_of_speech.clone()); }
            let suffix = if labels.is_empty() { String::new() } else { format!(" ({})", labels.join(", ")) };
            lines.push(format!("{indent}{}{suffix}", headword.text));
        }
        DefinitionBlock::Paragraph(content) => lines.push(format!("{indent}{}", format_inline(content))),
        DefinitionBlock::Example(example) => {
            lines.push(format!("{indent}Example: {}", format_inline(&example.content)));
            if let Some(translation) = &example.translation {
                lines.push(format!("{indent}  Translation: {}", format_inline(translation)));
            }
        }
        DefinitionBlock::Sense(sense) => {
            if let Some(label) = &sense.label { lines.push(format!("{indent}{label}.")); }
            for child in &sense.blocks { format_block(child, depth + 1, lines); }
        }
        DefinitionBlock::List(items) => {
            for (index, item) in items.iter().enumerate() {
                lines.push(format!("{indent}{}.", index + 1));
                for child in &item.blocks { format_block(child, depth + 1, lines); }
            }
        }
        DefinitionBlock::Image(resource) => lines.push(format!("{indent}[image: {}]", resource.as_str())),
        DefinitionBlock::Table(table) => {
            lines.push(format!("{indent}Table:"));
            for row in &table.rows {
                let cells = row.cells.iter().map(|cell| {
                    let mut cell_lines = Vec::new();
                    for child in &cell.blocks { format_block(child, 0, &mut cell_lines); }
                    cell_lines.join(" ")
                }).collect::<Vec<_>>();
                lines.push(format!("{indent}  {}", cells.join(" | ")));
            }
        }
    }
}

fn format_inline(content: &[Inline]) -> String {
    content
        .iter()
        .map(|inline| match inline {
            Inline::Text(text) | Inline::Phonetic(text) | Inline::PartOfSpeech(text) => text.clone(),
            Inline::Emphasis(children) => format_inline(children),
            Inline::CrossReference { label, target } => format!("{label} ({target})"),
        })
        .collect::<Vec<_>>()
        .join("")
}
#[cfg(test)]
mod tests {
    use super::{format_document, DictionaryScope};
    use x_dict_domain::{DefinitionBlock, DefinitionDocument, Example, Headword, Inline, Sense};

    #[test]
    fn selected_scope_preserves_requested_ids() {
        let first: x_dict_domain::DictionaryId = "one.mdx".parse().expect("valid dictionary id");
        let second: x_dict_domain::DictionaryId = "missing.mdx".parse().expect("valid dictionary id");
        let scope = DictionaryScope::selected(vec![first.clone(), second.clone()]);
        assert_eq!(scope, DictionaryScope::Selected(vec![first, second]));
        assert_eq!(scope.ids_for_lookup().len(), 2);
    }

    #[test]
    fn formatter_keeps_headword_senses_and_examples_readable() {
        let document = DefinitionDocument::new(vec![
            DefinitionBlock::Headword(Headword { text: "word".to_owned(), phonetic: Some("wɜːd".to_owned()), part_of_speech: Some("noun".to_owned()) }),
            DefinitionBlock::Sense(Sense { label: Some("1".to_owned()), blocks: vec![DefinitionBlock::Paragraph(vec![Inline::Text("A unit of language".to_owned())])] }),
            DefinitionBlock::Example(Example { content: vec![Inline::Text("Use the word.".to_owned())], translation: Some(vec![Inline::Text("Example gloss".to_owned())]) }),
        ]);
        let rendered = format_document(&document);
        assert!(rendered.contains("word (/wɜːd/, noun)"));
        assert!(rendered.contains("1."));
        assert!(rendered.contains("Example: Use the word."));
        assert!(rendered.contains("Translation: Example gloss"));
    }
}


