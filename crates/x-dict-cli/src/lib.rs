//! Command-line adapter for the shared x-dict lookup core.
//!
//! The CLI deliberately keeps parsing and rendering here rather than teaching
//! `x-dict-core` about command-line concerns. This also makes the formatter
//! functions usable by integration tests and other small adapters.

use std::fmt::Write as _;

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use x_dict_core::{RenderedEntry, RenderedLookupReport, SuggestionReport};
use x_dict_ipc::{Connection, Request, Response};

/// Process exit status used when a query has no matching entries.
pub const EXIT_NO_MATCHES: i32 = 1;
/// Process exit status used for an invalid command or an unusable dictionary root.
pub const EXIT_FATAL: i32 = 2;
/// The CLI deliberately keeps parsing and rendering here rather than teaching
/// `x-dict-core` about command-line concerns.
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
    /// List discovered dictionaries below the selected root.
    Dictionaries,
    /// Suggest indexed keys beginning with a prefix.
    Search {
        /// Prefix to search.
        prefix: String,
        /// Maximum number of suggestions.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Shows the connected daemon PID, protocol and loaded dictionary count.
    Status,
    /// Shows the daemon's active dictionary directories.
    Config,
    /// Replaces the daemon's dictionary directories and reloads its index.
    SetDirectories {
        /// Ordered dictionary directories. An empty list disables discovery.
        #[arg(value_name = "DIRECTORY")]
        directories: Vec<String>,
    },
    /// Reloads the daemon's configuration and dictionary index.
    Reload,
    /// Shows lookup history for the current daemon session.
    History,
    /// Clears lookup history for the current daemon session.
    ClearHistory,
    /// Submits a local system notification through the daemon.
    Notify {
        /// Message body.
        message: String,
    },
}
/// Supported lookup output representations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable plain text.
    Text,
    /// Structured JSON containing entries and diagnostics.
    Json,
}

/// Formats one entry as readable plain text.
///
/// A dictionary with a typed parser answers senses, which are laid out as the
/// dictionary does: number, definition, translation, examples. The rest answer
/// sanitized HTML, whose blocks are shown by their text.
pub fn format_entry_text(entry: &RenderedEntry) -> String {
    let mut output = String::new();
    match &entry.presentation {
        Some(presentation) => render_presentation(&mut output, presentation),
        None => output.push_str(&html_as_text(&entry.body_html)),
    }
    output.trim_end_matches('\n').to_owned()
}

fn render_presentation(output: &mut String, presentation: &x_dict_domain::EntryPresentation) {
    let header = presentation.header();
    let mut line = header.headword().to_owned();
    if let Some(phonetic) = header.phonetic() {
        line.push_str(&format!(" /{phonetic}/"));
    }
    if let Some(part) = header.part_of_speech() {
        line.push_str(&format!(" {part}"));
    }
    let _ = writeln!(output, "{line}");
    if !header.inflections().is_empty() {
        let _ = writeln!(output, "  inflections: {}", header.inflections().join(", "));
    }
    for sense in presentation.senses() {
        render_sense(output, sense, 1);
    }
    for section in presentation.secondary_sections() {
        if !section.heading().is_empty() {
            let _ = writeln!(output, "  [{}]", section.heading());
        }
        for line in section.content().lines() {
            if line.is_empty() {
                output.push('\n');
            } else {
                let _ = writeln!(output, "  {line}");
            }
        }
    }
}

fn render_sense(output: &mut String, sense: &x_dict_domain::PresentedSense, depth: usize) {
    let indent = "  ".repeat(depth);
    if let Some(part) = sense.part_of_speech() {
        let _ = writeln!(output, "{indent}[{part}]");
    }
    let marker = if sense.marker().is_empty() { String::new() } else { format!("{} ", sense.marker()) };
    let _ = writeln!(output, "{indent}{marker}{}", sense.english_definition());
    if !sense.chinese_definition().is_empty() {
        let _ = writeln!(output, "{indent}  {}", sense.chinese_definition());
    }
    for example in sense.examples() {
        let _ = writeln!(output, "{indent}  - {}", example.english());
        if !example.chinese().is_empty() {
            let _ = writeln!(output, "{indent}    {}", example.chinese());
        }
    }
    for child in sense.children() {
        render_sense(output, child, depth + 1);
    }
}

/// The text of a sanitized article, as the reader would show it.
///
/// The body is HTML whose blocks carry the dictionary's own wording; the CLI
/// only needs its text, in reading order, with one line per block.
fn html_as_text(html: &str) -> String {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        // A segment keeps the space around it: only the line's own ends are
        // trimmed, when it is committed.
        line.push_str(&unescape(&rest[..start]));
        let Some(end) = rest[start..].find('>') else { break };
        let tag = &rest[start + 1..start + end];
        // A block element ends the line it closes; an inline one does not.
        if is_block_tag(tag) && tag.trim_start().starts_with('/') {
            if !line.trim().is_empty() {
                lines.push(line.trim().to_owned());
            }
            line.clear();
        }
        rest = &rest[start + end + 1..];
    }
    line.push_str(&unescape(rest));
    if !line.trim().is_empty() {
        lines.push(line.trim().to_owned());
    }
    lines
        .into_iter()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_block_tag(tag: &str) -> bool {
    let name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("");
    matches!(
        name,
        "p" | "div" | "br" | "li" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr"
            | "table" | "blockquote" | "section" | "article" | "hgroup"
    )
}

fn unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Formats a lookup report as readable plain text, including diagnostics.
pub fn format_text(report: &RenderedLookupReport) -> String {
    let mut output = String::new();
    for entry in &report.entries {
        if !output.is_empty() {
            output.push('\n');
        }
        let _ = writeln!(output, "{} ({})", entry.headword, entry.dictionary.name);
        for line in format_entry_text(entry).lines() {
            let _ = writeln!(output, "  {line}");
        }
    }
    for diagnostic in &report.diagnostics {
        if !output.is_empty() {
            output.push('\n');
        }
        match &diagnostic.dictionary {
            Some(dictionary) => {
                let _ = writeln!(output, "diagnostic [{}] {}: {}", dictionary, diagnostic.query, diagnostic.message);
            }
            None => {
                let _ = writeln!(output, "diagnostic {}: {}", diagnostic.query, diagnostic.message);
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
struct JsonEntry<'a> {
    #[serde(flatten)]
    entry: &'a RenderedEntry,
    text: String,
}

#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    entries: Vec<JsonEntry<'a>>,
    diagnostics: Vec<JsonDiagnostic>,
}

/// Serializes a lookup report as stable, machine-readable JSON.
///
/// Diagnostics are included alongside the domain response so callers do not
/// have to infer partial failures from an otherwise valid `entries` array.
pub fn format_json(report: &RenderedLookupReport) -> Result<String, serde_json::Error> {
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
        entries: report.entries.iter()
            .map(|entry| JsonEntry { entry, text: format_entry_text(entry) })
            .collect(),
        diagnostics,
    })
}

/// Formats prefix suggestions as text, including diagnostics.
pub fn format_suggestions_text(report: &SuggestionReport) -> String {
    let mut output = String::new();
    for suggestion in &report.suggestions {
        let _ = writeln!(output, "{}\t{}", suggestion.headword, suggestion.dictionary.name);
    }
    for diagnostic in &report.diagnostics {
        if let Some(dictionary) = &diagnostic.dictionary {
            let _ = writeln!(output, "diagnostic [{}] {}: {}", dictionary, diagnostic.query, diagnostic.message);
        } else {
            let _ = writeln!(output, "diagnostic {}: {}", diagnostic.query, diagnostic.message);
        }
    }
    output.trim_end_matches('\n').to_owned()
}

/// Serializes prefix suggestions with stable fields and diagnostics.
pub fn format_suggestions_json(report: &SuggestionReport) -> Result<String, serde_json::Error> {
    let suggestions = report.suggestions.iter().map(|suggestion| serde_json::json!({
        "dictionary": &suggestion.dictionary,
        "headword": suggestion.headword,
    })).collect::<Vec<_>>();
    let diagnostics = report.diagnostics.iter().map(|diagnostic| serde_json::json!({
        "dictionary": diagnostic.dictionary,
        "query": diagnostic.query,
        "message": diagnostic.message,
    })).collect::<Vec<_>>();
    serde_json::to_string_pretty(&serde_json::json!({ "suggestions": suggestions, "diagnostics": diagnostics }))
}

/// Executes a command against the shared daemon.
pub fn execute(cli: Cli) -> i32 {
    match execute_command(cli) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("error: {error}");
            EXIT_FATAL
        }
    }
}

fn execute_command(cli: Cli) -> Result<i32, String> {
    let request = match cli.command {
        None => Some(Request::LookupRendered {
            ids: cli.dictionaries,
            query: cli.word.ok_or_else(|| "provide a word or run x-dict --help".to_owned())?,
        }),
        Some(Command::Dictionaries) => Some(Request::Dictionaries),
        Some(Command::Search { prefix, limit }) => Some(Request::Suggest { ids: cli.dictionaries, prefix, limit }),
        Some(Command::Status) => None,
        Some(Command::Config) => Some(Request::ConfigGet),
        Some(Command::SetDirectories { directories }) => Some(Request::ConfigSet { dictionary_dirs: directories }),
        Some(Command::Reload) => Some(Request::Reload),
        Some(Command::History) => Some(Request::HistoryGet),
        Some(Command::ClearHistory) => Some(Request::HistoryClear),
        Some(Command::Notify { message }) => Some(Request::Notify { message }),
    };
    let socket = x_dict_ipc::socket_path();
    let (mut connection, hello) = Connection::connect_session(&socket).map_err(|error| {
        format!("x-dict-daemon unavailable at {} ({error})", socket.display())
    })?;
    let Some(request) = request else {
        match cli.format {
            OutputFormat::Json => print_json(&hello)?,
            OutputFormat::Text => println!("x-dict-daemon PID {} | protocol {} | {} dictionaries",
                hello.daemon_pid, hello.protocol, hello.dictionaries_loaded),
        }
        return Ok(0);
    };
    let response = connection.request(&request).map_err(|error| error.message)?;
    print_response(response, cli.format)
}

fn print_response(response: Response, format: OutputFormat) -> Result<i32, String> {
    match response {
        Response::Rendered(report) => {
            match format {
                OutputFormat::Text => println!("{}", format_text(&report)),
                OutputFormat::Json => println!("{}", format_json(&report).map_err(|error| error.to_string())?),
            }
            return Ok(if report.entries.is_empty() { EXIT_NO_MATCHES } else { 0 });
        }
        Response::Suggest(report) => {
            let report = SuggestionReport {
                suggestions: report.suggestions.into_iter().map(|item| Ok(x_dict_core::Suggestion {
                    dictionary: x_dict_domain::DictionaryMetadata {
                        id: x_dict_domain::DictionaryId::new(item.dictionary.id).map_err(|error| error.to_string())?,
                        name: item.dictionary.name,
                    },
                    headword: item.headword,
                })).collect::<Result<_, String>>()?,
                diagnostics: report.diagnostics.into_iter().map(|item| x_dict_core::LookupDiagnostic {
                    dictionary: item.dictionary.and_then(|id| x_dict_domain::DictionaryId::new(id).ok()),
                    query: item.query,
                    message: item.message,
                }).collect(),
            };
            match format {
                OutputFormat::Text => println!("{}", format_suggestions_text(&report)),
                OutputFormat::Json => println!("{}", format_suggestions_json(&report).map_err(|error| error.to_string())?),
            }
            return Ok(if report.suggestions.is_empty() { EXIT_NO_MATCHES } else { 0 });
        }
        Response::Dictionaries(items) => match format {
            OutputFormat::Json => print_json(&serde_json::json!({ "dictionaries": items, "diagnostics": [] }))?,
            OutputFormat::Text => {
                for item in items {
                    println!("{}\t{}\t{} keys\t{}", item.id, item.name, item.key_count, item.path);
                }
            }
        },
        Response::ConfigGet(config) => match format {
            OutputFormat::Json => print_json(&config)?,
            OutputFormat::Text => {
                for path in config.dictionary_dirs {
                    println!("{path}");
                }
            }
        },
        Response::History(entries) => match format {
            OutputFormat::Json => print_json(&entries)?,
            OutputFormat::Text => {
                for entry in entries {
                    println!("{}", entry.query);
                }
            }
        },
        Response::Reloaded { loaded, config_path } => match format {
            OutputFormat::Json => print_json(&serde_json::json!({ "loaded": loaded, "config_path": config_path }))?,
            OutputFormat::Text => println!("Loaded {loaded} dictionaries."),
        },
        Response::HistoryCleared => print_acknowledgment(format, "History cleared.")?,
        Response::NotificationSubmitted => print_acknowledgment(format, "Notification submitted.")?,
        _ => return Err("unexpected response from x-dict-daemon".to_owned()),
    }
    Ok(0)
}

fn print_json(value: &impl Serialize) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|error| error.to_string())?);
    Ok(())
}

fn print_acknowledgment(format: OutputFormat, message: &str) -> Result<(), String> {
    match format {
        OutputFormat::Text => println!("{message}"),
        OutputFormat::Json => print_json(&serde_json::json!({ "ok": true }))?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn parses_lookup_and_global_options() {
        let cli = Cli::try_parse_from([
            "x-dict", "hello", "--format", "json", "-d", "one.mdx",
        ])
        .expect("valid lookup arguments");
        assert_eq!(cli.word.as_deref(), Some("hello"));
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
    fn text_formatter_reads_an_html_article_as_lines() {
        let text = html_as_text("<h1>close</h1><p>to shut <b>something</b></p><ul><li>one</li></ul>");
        assert_eq!(text, "close\nto shut something\none");
    }

    #[test]
    fn text_formatter_lays_out_a_typed_entry_with_its_senses() {
        let entry = RenderedEntry {
            dictionary: x_dict_domain::DictionaryMetadata {
                id: x_dict_domain::DictionaryId::new("d").expect("id"),
                name: "D".to_owned(),
            },
            headword: "close".to_owned(),
            body_html: String::new(),
            presentation: Some(x_dict_domain::EntryPresentation::new(
                x_dict_domain::EntryHeader::new("close", Some("kləʊz".to_owned()), Some("verb".to_owned()), Vec::new()),
                vec![x_dict_domain::PresentedSense::new(
                    "1",
                    "to shut something",
                    "关",
                    vec![x_dict_domain::PresentedExample::new("Close the door.", "关上门。")],
                    Vec::new(),
                )],
                Vec::new(),
            )),
        };
        let text = format_entry_text(&entry);
        assert!(text.contains("close /kləʊz/ verb"), "{text}");
        assert!(text.contains("1 to shut something"), "{text}");
        assert!(text.contains("关"), "{text}");
        assert!(text.contains("- Close the door."), "{text}");
        assert!(text.contains("关上门。"), "{text}");
    }
    #[test]
    fn parses_search_with_limit_and_global_options() {
        let cli = Cli::try_parse_from(["x-dict", "search", "hel", "--limit", "20", "--format", "json", "-d", "one.mdx"])
            .expect("valid search arguments");
        assert!(matches!(cli.command, Some(Command::Search { ref prefix, limit: 20 }) if prefix == "hel"));
        assert_eq!(cli.format, OutputFormat::Json);
        assert_eq!(cli.dictionaries, ["one.mdx"]);
    }

    #[test]
    fn suggestion_json_contains_stable_arrays() {
        let report = SuggestionReport::default();
        let json = format_suggestions_json(&report).expect("suggestions serialize");
        assert!(json.contains("\"suggestions\""));
        assert!(json.contains("\"diagnostics\""));
    }

    #[test]
    fn json_formatter_preserves_entries_and_diagnostics() {
        let report = RenderedLookupReport {
            entries: Vec::new(),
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
