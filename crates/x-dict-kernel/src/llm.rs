//! Grammar analysis through the x-herald gateway.
//!
//! The app asks one model, through an OpenAI-compatible endpoint, to explain a
//! word in the sentence the reader is looking at. The gateway this app targets
//! is a transparent proxy, so the request is the plain Chat Completions shape.
//!
//! Nothing here runs without a key: an app with no `[llm]` section answers no
//! analysis, and the screen hides the action.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

/// What the app may ask a model, from the configuration file's `[llm]` section.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LlmConfig {
    /// The gateway's base URL, without `/v1` (`https://host/api/v1` is set
    /// here in full: request paths are appended to it).
    pub endpoint: String,
    /// The gateway's virtual key (`xg_…`).
    pub api_key: String,
    /// The model id the gateway serves.
    pub model: String,
}

impl LlmConfig {
    /// Reads the section from the configuration file, if it has one.
    ///
    /// A file that is absent or has no `[llm]` answers `None`: the app runs
    /// without model features, which is the default.
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let document = text.parse::<toml_edit::DocumentMut>().ok()?;
        let section = document.get("llm")?;
        let read = |key: &str| section.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            endpoint: read("endpoint")?,
            api_key: read("api_key")?,
            model: read("model")?,
        })
    }

    /// Writes the section, keeping the rest of the file.
    pub(crate) fn write(&self, path: &Path, dictionary_dirs: &[PathBuf]) -> Result<(), String> {
        let existing = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.to_string()),
        };
        let mut document = existing
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| format!("配置文件不是有效的 TOML：{error}"))?;
        if document.get("llm").is_none() {
            document["llm"] = toml_edit::Item::Table(toml_edit::Table::new());
        }
        if document.get("dictionary_dirs").is_none() {
            let roots = dictionary_dirs.iter().map(|root| root.to_string_lossy().into_owned())
                .collect::<toml_edit::Array>();
            document["dictionary_dirs"] = toml_edit::value(roots);
        }
        document["llm"]["endpoint"] = toml_edit::value(self.endpoint.clone());
        document["llm"]["api_key"] = toml_edit::value(self.api_key.clone());
        document["llm"]["model"] = toml_edit::value(self.model.clone());
        write_atomically(path, &document.to_string())
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let url = reqwest::Url::parse(&self.endpoint).map_err(|_| "无效的网关地址".to_owned())?;
        if url.scheme() != "https" || url.host_str() != Some("x-herald.ts.xartifact.dev")
            || url.port_or_known_default() != Some(443) || !url.username().is_empty()
            || url.password().is_some() || url.query().is_some() || url.fragment().is_some()
        {
            return Err("网关地址必须使用 https://x-herald.ts.xartifact.dev".to_owned());
        }
        if self.api_key.trim().is_empty() || self.model.trim().is_empty() {
            return Err("请填写虚拟密钥和模型".to_owned());
        }
        Ok(())
    }
}

/// Writes `text` beside `path` and renames it into place.
fn write_atomically(path: &Path, text: &str) -> Result<(), String> {
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let nonce = format!("{}.{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let temporary = parent.join(format!(".{}.tmp-{nonce}", path.file_name().and_then(|name| name.to_str()).unwrap_or("config")));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&temporary).map_err(|error| error.to_string())?;
    file.write_all(text.as_bytes()).and_then(|()| std::fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    }).map_err(|error| error.to_string())
}

/// What the model answered: the analysis, as Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Analysis {
    /// The explanation, in Markdown (the reader renders it).
    pub markdown: String,
    /// The model that answered, as the gateway reports it.
    pub model: String,
}

/// Asks the model to analyse `word` in `sentence`.
///
/// The prompt asks for the grammar only — part of speech in this context,
/// what it modifies, and one plain-language note — so the answer reads as a
/// dictionary gloss rather than a lecture.
pub(crate) fn analyse(config: &LlmConfig, word: &str, sentence: &str) -> Result<Analysis, String> {
    config.validate()?;
    let instruction = format!(
        "Analyse the word \"{word}\" as it is used in this sentence:\n\n\
         > {sentence}\n\n\
         Answer in Markdown with exactly these three short sections, and nothing else:\n\
         **词性** — its part of speech in this sentence, and what it modifies or governs.\n\
         **结构** — the grammatical structure of the clause it sits in, in one sentence.\n\
         **说明** — one sentence a learner would find useful about this use of the word.\n\n\
         Write the headings in Chinese as shown and the content in Chinese."
    );
    let body = serde_json::json!({
        "model": config.model,
        "messages": [{ "role": "user", "content": instruction }],
        "max_tokens": 600,
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(40))
        .redirect(reqwest::redirect::Policy::none())
        .build().map_err(|error| error.to_string())?;
    let response = client.post(format!("{}/chat/completions", config.endpoint.trim_end_matches('/')))
        .bearer_auth(&config.api_key)
        .json(&body)
        .send().map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    let text = response.text().map_err(|error| error.without_url().to_string())?;
    if !status.is_success() {
        return Err(format!("网关返回 {status}：{}", first_line(&text)));
    }
    let decoded: ChatResponse = serde_json::from_str(&text)
        .map_err(|error| format!("网关响应无法解析：{error}"))?;
    let markdown = decoded
        .choices
        .into_iter()
        .next()
        .map(|choice| choice.message.content)
        .filter(|content| !content.trim().is_empty())
        .ok_or_else(|| "网关返回了空的分析".to_owned())?;
    Ok(Analysis { markdown, model: decoded.model })
}

/// The part of an error body worth showing: one line, at most a sentence.
fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let line = line.chars().take(200).collect::<String>();
    if line.is_empty() { "(空响应)".to_owned() } else { line }
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    #[serde(default)]
    model: String,
    #[serde(default)]
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    #[serde(default)]
    content: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("x-dict-llm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        directory.join("config.toml")
    }

    #[test]
    fn a_file_without_the_section_answers_none() {
        let path = scratch("absent");
        std::fs::write(&path, "dictionary_dirs = []\n").expect("written");
        assert!(LlmConfig::read(&path).is_none());
    }

    #[test]
    fn the_section_is_read_and_written_without_losing_the_rest() {
        let path = scratch("roundtrip");
        std::fs::write(&path, "dictionary_dirs = [\"/d\"]\n").expect("written");
        let config = LlmConfig {
            endpoint: "https://gateway.example/api/v1".to_owned(),
            api_key: "xg_test".to_owned(),
            model: "m-1".to_owned(),
        };
        config.write(&path, &[]).expect("written");
        assert!(LlmConfig::read(&path).is_some_and(|saved| saved == config));
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("dictionary_dirs = [\"/d\"]"), "the directories stay: {text}");
    }

    #[test]
    fn an_error_body_is_shortened_to_one_line() {
        assert_eq!(first_line("{\"error\":\"bad key\"}\nmore"), "{\"error\":\"bad key\"}");
        assert_eq!(first_line("   "), "(空响应)");
    }
}
