//! JSON-RPC protocol, length-prefixed framing, and blocking client for the
//! x-dict kernel daemon.
//!
//! The wire format is JSON-RPC 2.0 over a Unix domain socket, framed with an
//! LSP-style `Content-Length` header per message. Protocol types mirror the
//! core domain instead of re-exporting it so the dependency direction stays
//! one-way: adapters depend on this crate, never on kernel internals.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use x_dict_core::{DictionaryCatalogEntry, DictionaryConfig};
pub use x_dict_core::{RenderedLookupReport, SelectionDictionary};

/// Protocol version negotiated during the handshake.
pub const PROTOCOL_VERSION: u32 = 2;

const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const RPC_TIMEOUT: Duration = Duration::from_secs(55);

/// Payload sent by the kernel immediately after a connection is accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// Protocol version implemented by the kernel.
    pub protocol: u32,
    /// Kernel package version string.
    pub kernel_version: String,
    /// Number of dictionaries loaded at handshake time.
    pub dictionaries_loaded: usize,
    /// Process serving this connection.
    pub daemon_pid: u32,
}

/// Requests accepted by the kernel. Method names are stable wire identifiers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum Request {
    /// Exact lookup across the selected dictionaries.
    #[serde(rename = "lookup")]
    Lookup {
        /// Selected dictionary IDs; empty selects every loaded dictionary.
        ids: Vec<String>,
        /// Exact query word.
        query: String,
        /// Preferred renderer-ready content format.
        #[serde(default)]
        format: EntryFormat,
    },
    /// Structured reading and complete HTML, with bundled images resolved.
    #[serde(rename = "lookup.rendered")]
    LookupRendered {
        /// Dictionary IDs or display names.
        ids: Vec<String>,
        /// Exact query word.
        query: String,
    },
    /// Prefix suggestions across the selected dictionaries.
    #[serde(rename = "suggest")]
    Suggest {
        /// Selected dictionary IDs; empty selects every loaded dictionary.
        ids: Vec<String>,
        /// Query prefix.
        prefix: String,
        /// Maximum number of suggestions.
        limit: usize,
    },
    /// Reads one bundled resource as base64.
    #[serde(rename = "resource")]
    Resource {
        /// Owning dictionary ID.
        dictionary_id: String,
        /// Validated resource key.
        key: String,
    },
    /// Lists loaded dictionaries.
    #[serde(rename = "dictionaries")]
    Dictionaries,
    /// Returns the active configuration.
    #[serde(rename = "config.get")]
    ConfigGet,
    /// Persists and hot-reloads the configuration.
    #[serde(rename = "config.set")]
    ConfigSet {
        /// New dictionary directories.
        dictionary_dirs: Vec<String>,
    },
    /// Reads the preferred scope for lookups from a text selection.
    #[serde(rename = "selection_dictionary.get")]
    SelectionDictionaryGet,
    /// Persists the selection lookup preference.
    #[serde(rename = "selection_dictionary.set")]
    SelectionDictionarySet(SelectionDictionary),
    /// Returns the current session history.
    #[serde(rename = "history.get")]
    HistoryGet,
    /// Clears the current session history.
    #[serde(rename = "history.clear")]
    HistoryClear,
    /// Returns the selected model without disclosing its key.
    #[serde(rename = "model.status")]
    ModelStatus,
    /// Saves the model configuration to the daemon's configuration file.
    #[serde(rename = "model.configure")]
    ModelConfigure {
        /// HTTPS gateway base URL.
        endpoint: String,
        /// Gateway API key.
        api_key: String,
        /// Model ID.
        model: String,
    },
    /// Sends an example to the user's configured grammar model.
    #[serde(rename = "model.analyse")]
    ModelAnalyse {
        /// Headword being explained.
        word: String,
        /// Example sentence.
        sentence: String,
    },
    /// Submits a notification in the current user session.
    #[serde(rename = "notify")]
    Notify {
        /// Brief notification body.
        message: String,
    },
    /// Reloads the configuration from disk.
    #[serde(rename = "reload")]
    Reload,
}

/// One recent query in the current kernel session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Query submitted by the user.
    pub query: String,
}
/// Serializable dictionary metadata transferred between kernel and clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryDto {
    /// Stable catalog identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Absolute source path.
    pub path: String,
    /// Indexed key count.
    pub key_count: usize,
}

/// Serializable mirror of [`x_dict_core::LookupReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookupReportDto {
    /// Entries in selection order.
    pub entries: Vec<EntryDto>,
    /// Non-fatal diagnostics.
    pub diagnostics: Vec<DiagnosticDto>,
}

/// Content representation requested by a client.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryFormat {
    /// The dictionary's typed presentation, or sanitized HTML when it has none.
    #[default]
    HtmlArticle,
}

/// One entry content payload selected during lookup negotiation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum EntryContentDto {
    /// Renderer-ready native or HTML presentation.
    Presentation {
        /// Dictionary-family presentation selected by core.
        presentation: x_dict_domain::PresentationEntry,
    },
}

/// Serializable mirror of one dictionary entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryDto {
    /// Dictionary metadata.
    pub dictionary: DictionaryDto,
    /// Returned headword.
    pub headword: String,
    /// Renderer-ready content selected by the request format.
    pub content: EntryContentDto,
}

/// Serializable mirror of one lookup diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticDto {
    /// Dictionary involved, when known.
    pub dictionary: Option<String>,
    /// Query being resolved.
    pub query: String,
    /// Human-readable message.
    pub message: String,
}

/// Serializable mirror of [`x_dict_core::SuggestionReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionReportDto {
    /// Suggestions in selection order.
    pub suggestions: Vec<SuggestionDto>,
    /// Non-fatal diagnostics.
    pub diagnostics: Vec<DiagnosticDto>,
}

/// Serializable mirror of one suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionDto {
    /// Dictionary metadata.
    pub dictionary: DictionaryDto,
    /// Indexed headword.
    pub headword: String,
}

/// Serializable mirror of the active configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigDto {
    /// Configured dictionary directories.
    pub dictionary_dirs: Vec<String>,
}

/// Successful RPC result payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Response {
    /// Exact lookup response.
    Lookup(LookupReportDto),
    /// Exact lookup in the shared format used by the current clients.
    Rendered(RenderedLookupReport),
    /// Prefix suggestion response.
    Suggest(SuggestionReportDto),
    /// Resource bytes response.
    Resource {
        /// Base64-encoded bytes.
        base64: String,
        /// MIME type.
        mime: String,
    },
    /// Result of dictionaries listing.
    Dictionaries(Vec<DictionaryDto>),
    /// Returns session history.
    History(Vec<HistoryEntry>),
    /// Clears session history.
    HistoryCleared,
    /// Configured model ID, if available.
    ModelStatus(Option<String>),
    /// Model configuration was persisted.
    ModelConfigured,
    /// Markdown analysis and the answering model.
    ModelAnalysis {
        /// Explanation of the sentence.
        markdown: String,
        /// Model reported by the gateway.
        model: String,
    },
    /// Notification was submitted to the platform.
    NotificationSubmitted,
    /// Result of config.get.
    ConfigGet(ConfigDto),
    /// Saved selection lookup preference.
    SelectionDictionary(SelectionDictionary),
    /// Result of config.set / reload.
    Reloaded {
        /// Dictionaries loaded after the change.
        loaded: usize,
        /// Active configuration file path, when known.
        config_path: Option<String>,
    },
}

/// JSON-RPC error object returned instead of [`Response`] on failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    /// JSON-RPC error code.
    pub code: i64,
    /// Error message.
    pub message: String,
}

/// One framed JSON-RPC message exchanged on the socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// JSON-RPC version literal.
    pub jsonrpc: String,
    /// Monotonic request id; zero for notifications.
    pub id: u64,
    /// Method name for requests.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Request parameters or response result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    /// Response result, present on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Response error, present on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// Returns the default kernel socket path.
///
/// Both clients and the daemon use this path. macOS uses the current user's
/// Caches directory; other Unix platforms prefer the XDG runtime directory.
pub fn default_socket_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            return Path::new(&home).join("Library/Caches/dev.xartifact.x-dict/daemon.sock");
        }
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return Path::new(&runtime).join("x-dict/daemon.sock");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return Path::new(&home).join(".cache/x-dict/daemon.sock");
    }
    let user = std::env::var("USER").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "shared".to_owned());
    std::env::temp_dir().join(format!("x-dict-{user}/daemon.sock"))
}

/// Resolves a one-session override and the standard daemon socket.
pub fn socket_path() -> PathBuf {
    std::env::var_os("X_DICT_SOCKET").filter(|value| !value.is_empty())
        .map_or_else(default_socket_path, PathBuf::from)
}


/// Reads one `Content-Length` framed message from the stream.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Message> {
    let mut length = None;
    loop {
        let mut line = String::new();
        let read = reader.take(1024).read_line(&mut line)?;
        if read == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed"));
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            );
        }
    }
    let length = length.filter(|count| *count <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing or invalid Content-Length"))?;
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    let message: Message = serde_json::from_reader(payload.as_slice())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(message)
}

/// Writes one framed message to the stream.
pub fn write_message(writer: &mut impl Write, message: &Message) -> io::Result<()> {
    let payload = serde_json::to_vec(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if payload.len() > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message exceeds daemon IPC limit"));
    }
    write!(writer, "Content-Length: {}\r\n\r\n", payload.len())?;
    writer.write_all(&payload)?;
    writer.flush()
}

/// Blocking request/response connection to the kernel.
#[derive(Debug)]
pub struct Connection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Connection {
    /// Connects to the kernel and returns the live connection plus handshake.
    pub fn connect_session(socket: impl AsRef<Path>) -> io::Result<(Self, Hello)> {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(RPC_TIMEOUT))?;
        stream.set_write_timeout(Some(RPC_TIMEOUT))?;
        let mut connection = Self {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
            next_id: 1,
        };
        let hello = read_message(&mut connection.reader)?;
        let hello: Hello = serde_json::from_value(hello.params.unwrap_or(Value::Null))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if hello.protocol != PROTOCOL_VERSION {
            return Err(io::Error::new(io::ErrorKind::InvalidData,
                format!("daemon protocol {} is incompatible with client protocol {PROTOCOL_VERSION}", hello.protocol)));
        }
        Ok((connection, hello))
    }

    /// Connects to the kernel socket and performs the handshake.
    pub fn connect(socket: impl AsRef<Path>) -> io::Result<Hello> {
        Self::connect_session(socket).map(|(_, hello)| hello)
    }

    /// Sends one request and waits for the matching response.
    pub fn request(&mut self, request: &Request) -> Result<Response, RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        let message = Message {
            jsonrpc: "2.0".to_owned(),
            id,
            method: None,
            params: Some(serde_json::to_value(request).unwrap_or(Value::Null)),
            result: None,
            error: None,
        };
        write_message(&mut self.writer, &message).map_err(to_rpc_error)?;
        loop {
            let reply = read_message(&mut self.reader).map_err(to_rpc_error)?;
            if reply.id != id {
                continue;
            }
            if let Some(error) = reply.error {
                return Err(error);
            }
            return serde_json::from_value(reply.result.unwrap_or(Value::Null))
                .map_err(|error| RpcError { code: -32700, message: error.to_string() });
        }
    }
}

fn to_rpc_error(error: io::Error) -> RpcError {
    RpcError { code: -32000, message: error.to_string() }
}

/// Converts a catalog entry into its wire form.
pub fn dictionary_dto(entry: &DictionaryCatalogEntry) -> DictionaryDto {
    DictionaryDto {
        id: entry.metadata.id.as_str().to_owned(),
        name: entry.metadata.name.clone(),
        path: entry.path.display().to_string(),
        key_count: entry.key_count,
    }
}

/// Converts the active configuration into its wire form.
pub fn config_dto(config: &DictionaryConfig) -> ConfigDto {
    ConfigDto {
        dictionary_dirs: config
            .dictionary_dirs
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(message: &Message) -> Vec<u8> {
        let mut buffer = Vec::new();
        write_message(&mut buffer, message).unwrap();
        buffer
    }

    #[test]
    fn framing_round_trips_messages() {
        let message = Message {
            jsonrpc: "2.0".to_owned(),
            id: 7,
            method: Some("lookup".into()),
            params: Some(serde_json::json!({"query": "hello"})),
            result: None,
            error: None,
        };
        let bytes = frame(&message);
        let mut cursor = Cursor::new(bytes);
        let decoded = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn framing_handles_multiple_back_to_back_messages() {
        let first = Message { jsonrpc: "2.0".to_owned(), id: 1, method: Some("a".into()), params: None, result: None, error: None };
        let second = Message { jsonrpc: "2.0".to_owned(), id: 2, method: Some("b".into()), params: None, result: None, error: None };
        let mut bytes = frame(&first);
        bytes.extend(frame(&second));
        let mut cursor = Cursor::new(bytes);
        assert_eq!(read_message(&mut cursor).unwrap(), first);
        assert_eq!(read_message(&mut cursor).unwrap(), second);
    }

    #[test]
    fn missing_content_length_is_rejected() {
        let mut cursor = Cursor::new(b"\r\n{}".to_vec());
        assert!(read_message(&mut cursor).is_err());
    }

    #[test]
    fn request_response_pairs_over_unix_stream() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let mut connection = Connection {
            reader: BufReader::new(client.try_clone().unwrap()),
            writer: client,
            next_id: 1,
        };
        let server_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let request = read_message(&mut reader).unwrap();
            let reply = Message {
                jsonrpc: "2.0".to_owned(),
                id: request.id,
                method: None,
                params: None,
                result: Some(serde_json::to_value(Response::History(Vec::new())).unwrap()),
                error: None,
            };
            write_message(&mut server, &reply).unwrap();
        });
        let response = connection.request(&Request::HistoryGet).unwrap();
        server_thread.join().unwrap();
        assert_eq!(response, Response::History(Vec::new()));
    }
}
