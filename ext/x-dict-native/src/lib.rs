//! Native Shell bindings for the shared x-dict daemon.

use nsh_core::prelude::*;
use x_dict_domain::{DictionaryId, EntryPresentation, PresentedSense};
use x_dict_ipc::{Connection, RenderedLookupReport, Request, Response, SelectionDictionary};

/// What the app exports to TSX, imported from `x-dict-native`.
#[native_module("x-dict-native")]
fn native(registry: &mut Registry) {
    registry.class::<Dictionary>().module::<Dict>();
}

/// One loaded dictionary.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct DictionaryInfo {
    /// Stable catalog identifier, used for lookups and selection.
    pub id: String,
    /// Display name, as the sidebar shows it.
    pub name: String,
}

/// One entry of a lookup: its source dictionary and its article.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Article {
    /// The owning dictionary's identifier.
    pub dictionary_id: String,
    /// The owning dictionary's display name.
    pub dictionary: String,
    /// The final headword, after redirect resolution.
    pub headword: String,
    /// Self-contained article body: sanitized HTML with images inlined as
    /// `data:` URIs. Used for the full reading and as a fallback.
    pub html: String,
    /// The parsed entry, when the dictionary has a typed parser.
    pub entry: Option<Entry>,
}

/// A parsed dictionary entry: what a screen lays out with its own views.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Entry {
    /// The headword as the dictionary prints it.
    pub headword: String,
    /// Its pronunciation, without the slashes the source adds.
    pub phonetic: Option<String>,
    /// Its part of speech.
    pub part_of_speech: Option<String>,
    /// Its inflected forms.
    pub inflections: Vec<String>,
    /// Its senses, in source order.
    pub senses: Vec<Sense>,
    /// Sections after the senses: synonyms, phrases, phrasal verbs.
    pub sections: Vec<Section>,
}

/// One sense of an entry.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Sense {
    /// The number or letter the dictionary prints, `"1"`, `"a"`.
    pub marker: String,
    /// Part-of-speech heading when this sense begins a new group.
    pub part_of_speech: Option<String>,
    /// The definition in English.
    pub definition: String,
    /// The gloss in Chinese, when the dictionary has one.
    pub translation: Option<String>,
    /// Sentences that show the sense in use.
    pub examples: Vec<Example>,
    /// Sub-senses of this one.
    pub children: Vec<Sense>,
}

/// One example sentence and its translation.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Example {
    /// The sentence.
    pub english: String,
    /// Its translation, when the dictionary has one.
    pub chinese: Option<String>,
}

/// A section after an entry's senses.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Section {
    /// The section's heading, as the dictionary names it.
    pub heading: String,
    /// Its text.
    pub content: String,
    /// Structured phrases when the source provides a phrase group.
    pub phrases: Vec<Phrase>,
    /// Cross-references as individual lookup links.
    pub links: Vec<EntryLink>,
}

/// One dictionary cross-reference.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct EntryLink {
    /// The printed wording of the reference.
    pub label: String,
    /// The dictionary lookup key.
    pub target: String,
}

/// One phrase and its bilingual senses.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Phrase {
    /// The phrase as printed in the dictionary.
    pub title: String,
    /// Its definitions and examples.
    pub senses: Vec<Sense>,
}

/// The result of one lookup.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct LookupResult {
    /// Entries in dictionary order.
    pub articles: Vec<Article>,
    /// Non-fatal failures, one line each.
    pub diagnostics: Vec<String>,
    /// Recent terms held by the daemon.
    pub history: Vec<String>,
}

/// The daemon's catalog as read when the interface connects.
#[class]
pub struct Dictionary {
    dictionaries: Vec<DictionaryInfo>,
    error: Option<String>,
}

#[class]
impl Dictionary {
    /// Connects to the daemon and reads the available dictionaries.
    pub async fn open() -> Dictionary {
        match blocking(|| request(&Request::Dictionaries)).await {
            Ok(Ok(Response::Dictionaries(items))) => Dictionary {
                dictionaries: items.into_iter().map(|item| DictionaryInfo { id: item.id, name: item.name }).collect(),
                error: None,
            },
            Ok(Err(error)) => Dictionary { dictionaries: Vec::new(), error: Some(error) },
            _ => Dictionary { dictionaries: Vec::new(), error: Some("无法读取后台词典目录".to_owned()) },
        }
    }

    /// All dictionaries advertised when the client connected.
    #[getter]
    pub fn dictionaries(&self) -> Vec<DictionaryInfo> {
        self.dictionaries.clone()
    }

    /// The connection or catalog error, if any.
    #[getter]
    pub fn error(&self) -> Option<String> {
        self.error.clone()
    }

    /// Uses the daemon's index, HTML rendering and local resource resolution.
    pub async fn lookup(query: String, dictionary_id: Option<String>) -> Result<LookupResult, String> {
        blocking(move || {
            let mut connection = connect()?;
            let Response::Rendered(report) = connection.request(&Request::LookupRendered {
                ids: dictionary_id.into_iter().collect(),
                query,
            }).map_err(|error| error.message)? else {
                return Err("后台返回了无效的词条".to_owned());
            };
            let response = connection.request(&Request::HistoryGet).map_err(|error| error.message)?;
            Ok(articles_of(report, history_of(response)?))
        }).await.map_err(|error| error.to_string())?
    }
}

fn connect() -> Result<Connection, String> {
    let socket = x_dict_ipc::socket_path();
    Connection::connect_session(&socket).map(|(connection, _)| connection)
        .map_err(|error| format!("无法连接 x-dict-daemon（{error}）"))
}

fn request(request: &Request) -> Result<Response, String> {
    connect()?.request(request).map_err(|error| error.message)
}

fn history_of(response: Response) -> Result<Vec<String>, String> {
    match response {
        Response::History(items) => Ok(items.into_iter().take(8).map(|item| item.query).collect()),
        _ => Err("后台返回了无效的查询历史".to_owned()),
    }
}

/// System operations delegated to the daemon.
#[module]
pub struct Dict;

#[module]
impl Dict {
    /// Returns the saved scope for the reader's selection lookup.
    pub async fn selection_dictionary() -> Result<String, String> {
        blocking(|| match request(&Request::SelectionDictionaryGet)? {
            Response::SelectionDictionary(SelectionDictionary::Source) => Ok("source".to_owned()),
            Response::SelectionDictionary(SelectionDictionary::All) => Ok("all".to_owned()),
            Response::SelectionDictionary(SelectionDictionary::Dictionary(id)) => Ok(format!("dictionary:{id}")),
            _ => Err("后台返回了无效的选词词典设置".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }

    /// Persists the selection lookup scope through the daemon.
    pub async fn save_selection_dictionary(value: String) -> Result<(), String> {
        let preference = match value.as_str() {
            "source" => SelectionDictionary::Source,
            "all" => SelectionDictionary::All,
            value => {
                let id = value.strip_prefix("dictionary:").ok_or_else(|| "无效的选词词典设置".to_owned())?;
                SelectionDictionary::Dictionary(DictionaryId::new(id).map_err(|error| error.to_string())?)
            }
        };
        blocking(move || match request(&Request::SelectionDictionarySet(preference))? {
            Response::SelectionDictionary(_) => Ok(()),
            _ => Err("后台返回了无效的选词词典保存响应".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }

    /// Lists recently found terms for this daemon session.
    pub async fn history() -> Result<Vec<String>, String> {
        blocking(|| request(&Request::HistoryGet).and_then(history_of))
            .await.map_err(|error| error.to_string())?
    }

    /// Clears the daemon's shared lookup history.
    pub async fn clear_history() -> Result<(), String> {
        blocking(|| match request(&Request::HistoryClear)? {
            Response::HistoryCleared => Ok(()),
            _ => Err("后台返回了无效的查询历史响应".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }

    /// Model name, when the daemon has a key configured.
    pub async fn model() -> Result<Option<String>, String> {
        blocking(|| match request(&Request::ModelStatus)? {
            Response::ModelStatus(model) => Ok(model),
            _ => Err("后台返回了无效的模型状态".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }

    /// Stores gateway settings through the daemon.
    pub async fn save_ai(endpoint: String, api_key: String, model: String) -> Result<(), String> {
        blocking(move || match request(&Request::ModelConfigure { endpoint, api_key, model })? {
            Response::ModelConfigured => Ok(()),
            _ => Err("后台返回了无效的模型配置响应".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }

    /// Asks the daemon to analyse an example using the configured model.
    pub async fn analyse(word: String, sentence: String) -> Result<Analysis, String> {
        blocking(move || match request(&Request::ModelAnalyse { word, sentence })? {
            Response::ModelAnalysis { markdown, model } => Ok(Analysis { markdown, model }),
            _ => Err("后台返回了无效的语法解析".to_owned()),
        }).await.map_err(|error| error.to_string())?
    }
}

/// A model's analysis of one word in one sentence.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Analysis {
    /// The explanation, in Markdown.
    pub markdown: String,
    /// The model that answered.
    pub model: String,
}

/// A typed presentation, in the shape TSX reads.
fn entry_of(presentation: EntryPresentation) -> Entry {
    let header = presentation.header();
    Entry {
        headword: header.headword().to_owned(),
        phonetic: header.phonetic().map(str::to_owned),
        part_of_speech: header.part_of_speech().map(str::to_owned),
        inflections: header.inflections().to_vec(),
        senses: presentation.senses().iter().map(sense_of).collect(),
        sections: presentation
            .secondary_sections()
            .iter()
            .map(|section| Section {
                heading: section.heading().to_owned(),
                content: section.content().to_owned(),
                phrases: section.phrases().iter().map(|phrase| Phrase {
                    title: phrase.title().to_owned(),
                    senses: phrase.senses().iter().map(sense_of).collect(),
                }).collect(),
                links: section.links().iter().map(|link| EntryLink {
                    label: link.label.clone(),
                    target: link.target.clone(),
                }).collect(),
            })
            .collect(),
    }
}

fn sense_of(sense: &PresentedSense) -> Sense {
    Sense {
        marker: sense.marker().to_owned(),
        part_of_speech: sense.part_of_speech().map(str::to_owned),
        definition: sense.english_definition().to_owned(),
        translation: non_empty(sense.chinese_definition()),
        examples: sense
            .examples()
            .iter()
            .map(|example| Example {
                english: example.english().to_owned(),
                chinese: non_empty(example.chinese()),
            })
            .collect(),
        children: sense.children().iter().map(sense_of).collect(),
    }
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// A finished lookup, in the shape TSX reads.
fn articles_of(report: RenderedLookupReport, history: Vec<String>) -> LookupResult {
    LookupResult {
        articles: report
            .entries
            .into_iter()
            .map(|entry| Article {
                dictionary_id: entry.dictionary.id.as_str().to_owned(),
                dictionary: entry.dictionary.name.clone(),
                headword: entry.headword,
                html: entry.body_html,
                entry: entry.presentation.map(entry_of),
            })
            .collect(),
        diagnostics: report.diagnostics.into_iter().map(|diagnostic| diagnostic.message).collect(),
        history,
    }
}
