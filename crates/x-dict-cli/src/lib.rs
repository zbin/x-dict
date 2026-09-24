//! Command-line adapter for the shared x-dict lookup core.
//!
//! The CLI deliberately keeps parsing and rendering here rather than teaching
//! `x-dict-core` about command-line concerns. This also makes the formatter
//! functions usable by integration tests and other small adapters.

use std::{fmt::Write as _, path::{Path, PathBuf}};

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use x_dict_core::{DictionaryCatalog, DictionaryService, LookupReport};
use x_dict_domain::{DefinitionBlock, DefinitionDocument, Inline, LookupResponse};

/// Process exit status used when a query has no matching entries.
pub const EXIT_NO_MATCHES: i32 = 1;
/// Process exit status used for an invalid command or an unusable dictionary root.
pub const EXIT_FATAL: i32 = 2;

/// x-dict command-line arguments.
#[derive(Debug, Parser)]
#[command(name = "x-dict", version, about = "Look up words in local MDict dictionaries")]
pub struct Cli {
    /// List discovered dictionaries instead of looking up a word.
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Exact word to look up.
    #[arg(value_name = "WORD")]
    pub word: Option<String>,
    /// Directory containing .mdx files. Defaults to the platform-neutral
    /// $XDG_DOCUMENTS_DIR/dict or $HOME/Documents/dict location.
    #[arg(short = 'r', long, value_name = "DIR", global = true)]
    pub root: Option<PathBuf>,
    /// Output representation for lookup results.
    #[arg(short, long, value_enum, default_value = "text", global = true)]
    pub format: OutputFormat,
    /// Dictionary ID (relative path) or display name. Repeat for multiple dictionaries.
    #[arg(short = 'd', long = "dictionary", alias = "dict", value_name = "ID_OR_NAME", global = true)]
    pub dictionaries: Vec<String>,
}

/// x-dict subcommands.
#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// List dictionaries discovered below the selected root.
    Dictionaries,
}

/// Supported lookup output representations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable plain text.
    Text,
    /// Structured JSON containing entries and diagnostics.
    Json,
}

/// Formats a normalized definition document as readable plain text.
pub fn format_document_text(document: &DefinitionDocument) -> String {
    let mut output = String::new();
    render_blocks(&mut output, &document.blocks, 0);
    while output.ends_with('\n') {
        output.pop();
    }
    output
}

/// Formats a lookup report as readable plain text, including diagnostics.
pub fn format_text(report: &LookupReport) -> String {
    let mut output = String::new();
    for entry in &report.response.entries {
        if !output.is_empty() {
            output.push('\n');
        }
        let _ = writeln!(output, "{} ({})", entry.headword, entry.dictionary.name);
        let definition = format_document_text(&entry.document);
        if !definition.is_empty() {
            for line in definition.lines() {
                let _ = writeln!(output, "  {line}");
            }
        }
    }
    for diagnostic in &report.diagnostics {
        if !output.is_empty() {
            output.push('\n');
        }
        match &diagnostic.dictionary {
            Some(dictionary) => {
                let _ = writeln!(
                    output,
                    "diagnostic [{}] {}: {}",
                    dictionary, diagnostic.query, diagnostic.message
                );
            }
            None => {
                let _ = writeln!(
                    output,
                    "diagnostic {}: {}",
                    diagnostic.query, diagnostic.message
                );
            }
        }
    }
    output.trim_end_matches('\n').to_owned()
}

#[derive(Debug, Serialize)]
struct JsonDiagnostic {
    dictionary: Option<String>,
    query: String,
    message: String,
}

#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    response: &'a LookupResponse,
    diagnostics: Vec<JsonDiagnostic>,
}

/// Serializes a lookup report as stable, machine-readable JSON.
///
/// Diagnostics are included alongside the domain response so callers do not
/// have to infer partial failures from an otherwise valid `entries` array.
pub fn format_json(report: &LookupReport) -> Result<String, serde_json::Error> {
    let diagnostics = report
        .diagnostics
        .iter()
        .map(|diagnostic| JsonDiagnostic {
            dictionary: diagnostic.dictionary.as_ref().map(ToString::to_string),
            query: diagnostic.query.clone(),
            message: diagnostic.message.clone(),
        })
        .collect();
    serde_json::to_string_pretty(&JsonReport {
        response: &report.response,
        diagnostics,
    })
}

fn render_blocks(output: &mut String, blocks: &[DefinitionBlock], depth: usize) {
    for block in blocks {
        let indent = "  ".repeat(depth);
        match block {
            DefinitionBlock::Headword(headword) => {
                let _ = writeln!(output, "{indent}{}", headword.text);
                if let Some(phonetic) = &headword.phonetic {
                    let _ = writeln!(output, "{indent}/ {phonetic} /");
                }
                if let Some(part_of_speech) = &headword.part_of_speech {
                    let _ = writeln!(output, "{indent}[{part_of_speech}]");
                }
            }
            DefinitionBlock::Paragraph(inlines) => {
                let _ = writeln!(output, "{indent}{}", format_inlines(inlines));
            }
            DefinitionBlock::Sense(sense) => {
                let label = sense
                    .label
                    .as_deref()
                    .map(|value| format!("{value}. "))
                    .unwrap_or_default();
                let _ = writeln!(output, "{indent}{label}");
                render_blocks(output, &sense.blocks, depth + 1);
            }
            DefinitionBlock::Example(example) => {
                let _ = writeln!(output, "{indent}example: {}", format_inlines(&example.content));
                if let Some(translation) = &example.translation {
                    let _ = writeln!(output, "{indent}translation: {}", format_inlines(translation));
                }
            }
            DefinitionBlock::List(items) => {
                for (index, item) in items.iter().enumerate() {
                    let _ = writeln!(output, "{indent}{}. ", index + 1);
                    render_blocks(output, &item.blocks, depth + 1);
                }
            }
            DefinitionBlock::Image(resource) => {
                let _ = writeln!(output, "{indent}[image: {resource}]");
            }
            DefinitionBlock::Table(table) => {
                for row in &table.rows {
                    let cells = row
                        .cells
                        .iter()
                        .map(|cell| {
                            let mut cell_text = String::new();
                            render_blocks(&mut cell_text, &cell.blocks, 0);
                            cell_text.trim().replace('\n', " ")
                        })
                        .collect::<Vec<_>>();
                    let _ = writeln!(output, "{indent}{}", cells.join(" | "));
                }
            }
        }
    }
}

fn format_inlines(inlines: &[Inline]) -> String {
    inlines.iter().map(format_inline).collect()
}

fn format_inline(inline: &Inline) -> String {
    match inline {
        Inline::Text(text) => text.clone(),
        Inline::Emphasis(content) => format_inlines(content),
        Inline::Phonetic(value) => format!("/{value}/"),
        Inline::PartOfSpeech(value) => format!("[{value}]"),
        Inline::CrossReference { label, target } => format!("{label} (→ {target})"),
    }
}

fn catalog_for_root(root: Option<&Path>) -> DictionaryCatalog {
    match root {
        Some(root) => DictionaryCatalog::discover(root),
        None => DictionaryCatalog::discover_default(),
    }
}

fn fatal_root_issue(catalog: &DictionaryCatalog) -> bool {
    let Some(root) = catalog.root() else {
        return true;
    };
    catalog.diagnostics().iter().any(|diagnostic| diagnostic.path == root)
}

fn selected_ids(catalog: &DictionaryCatalog, requested: &[String]) -> Result<Vec<x_dict_domain::DictionaryId>, String> {
    let mut selected = Vec::with_capacity(requested.len());
    for value in requested {
        if let Some(entry) = catalog
            .entries()
            .iter()
            .find(|entry| entry.metadata.name == *value || entry.metadata.id.as_str() == value)
        {
            selected.push(entry.metadata.id.clone());
            continue;
        }
        selected.push(value.parse().map_err(|error| format!("invalid dictionary {value:?}: {error}"))?);
    }
    Ok(selected)
}

fn print_dictionaries(catalog: &DictionaryCatalog, format: OutputFormat) -> i32 {
    match format {
        OutputFormat::Text => {
            let mut output = String::new();
            for entry in catalog.entries() {
                let _ = writeln!(
                    output,
                    "{}\t{}\t{} keys\t{}",
                    entry.metadata.id, entry.metadata.name, entry.key_count, entry.path.display()
                );
            }
            for diagnostic in catalog.diagnostics() {
                let _ = writeln!(output, "diagnostic: {diagnostic}");
            }
            print!("{}", output.trim_end_matches('\n'));
            if !output.is_empty() {
                println!();
            }
        }
        OutputFormat::Json => {
            // Catalog entries are intentionally not serde types in core; keep
            // the public JSON contract explicit and compact at this boundary.
            let dictionaries = catalog
                .entries()
                .iter()
                .map(|entry| serde_json::json!({
                    "id": entry.metadata.id,
                    "name": entry.metadata.name,
                    "path": entry.path,
                    "key_count": entry.key_count,
                }))
                .collect::<Vec<_>>();
            let diagnostics = catalog
                .diagnostics()
                .iter()
                .map(|diagnostic| serde_json::json!({
                    "path": diagnostic.path,
                    "error": diagnostic.error,
                }))
                .collect::<Vec<_>>();
            let value = serde_json::json!({ "dictionaries": dictionaries, "diagnostics": diagnostics });
            println!("{}", serde_json::to_string_pretty(&value).expect("JSON values are serializable"));
        }
    }
    if fatal_root_issue(catalog) { EXIT_FATAL } else { 0 }
}

/// Executes parsed arguments and returns the process exit status.
pub fn execute(cli: Cli) -> i32 {
    let catalog = catalog_for_root(cli.root.as_deref());
    if matches!(cli.command, Some(Command::Dictionaries)) {
        return print_dictionaries(&catalog, cli.format);
    }
    if fatal_root_issue(&catalog) {
        let report = LookupReport {
            diagnostics: catalog
                .diagnostics()
                .iter()
                .map(|diagnostic| x_dict_core::LookupDiagnostic {
                    dictionary: None,
                    query: cli.word.clone().unwrap_or_default(),
                    message: diagnostic.to_string(),
                })
                .collect(),
            ..LookupReport::default()
        };
        match cli.format {
            OutputFormat::Text => eprintln!("{}", format_text(&report)),
            OutputFormat::Json => eprintln!("{}", format_json(&report).expect("JSON report is serializable")),
        }
        return EXIT_FATAL;
    }
    let word = cli.word.as_deref().unwrap_or_default();
    let service = DictionaryService::with_default_cache(catalog);
    let ids = match selected_ids(service.catalog(), &cli.dictionaries) {
        Ok(ids) => ids,
        Err(error) => {
            eprintln!("error: {error}");
            return EXIT_FATAL;
        }
    };
    let report = service.lookup(&ids, word);
    match cli.format {
        OutputFormat::Text => println!("{}", format_text(&report)),
        OutputFormat::Json => println!("{}", format_json(&report).expect("JSON report is serializable")),
    }
    if report.response.entries.is_empty() { EXIT_NO_MATCHES } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use x_dict_domain::{DefinitionBlock, Inline};

    #[test]
    fn parses_lookup_and_global_options() {
        let cli = Cli::try_parse_from([
            "x-dict", "hello", "--root", "/tmp/dict", "--format", "json", "-d", "one.mdx",
        ])
        .expect("valid lookup arguments");
        assert_eq!(cli.word.as_deref(), Some("hello"));
        assert_eq!(cli.root.as_deref(), Some(Path::new("/tmp/dict")));
        assert_eq!(cli.format, OutputFormat::Json);
        assert_eq!(cli.dictionaries, ["one.mdx"]);
    }

    #[test]
    fn parses_dictionaries_subcommand_without_word() {
        let cli = Cli::try_parse_from(["x-dict", "dictionaries", "--format", "json"])
            .expect("valid dictionary listing arguments");
        assert!(matches!(cli.command, Some(Command::Dictionaries)));
        assert!(cli.word.is_none());
    }

    #[test]
    fn text_formatter_renders_nested_content() {
        let document = DefinitionDocument::new(vec![DefinitionBlock::Paragraph(vec![
            Inline::Text("hello ".to_owned()),
            Inline::Emphasis(vec![Inline::Text("world".to_owned())]),
        ])]);
        assert_eq!(format_document_text(&document), "hello world");
    }

    #[test]
    fn json_formatter_preserves_entries_and_diagnostics() {
        let report = LookupReport {
            response: LookupResponse::default(),
            diagnostics: vec![x_dict_core::LookupDiagnostic {
                dictionary: None,
                query: "hello".to_owned(),
                message: "not found".to_owned(),
            }],
        };
        let json = format_json(&report).expect("report serializes");
        assert!(json.contains("\"diagnostics\""));
        assert!(json.contains("not found"));
    }
}
