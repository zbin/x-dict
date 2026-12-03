//! Per-user service for dictionary state and system interactions.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, BufReader};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use parking_lot::Mutex;

mod llm;
mod notification;

use x_dict_core::{DictionaryCatalog, DictionaryConfig, DictionaryService, SelectionDictionary};
use x_dict_ipc::{
    ConfigDto, DictionaryDto, Hello, Message, Request, Response, RpcError,
    dictionary_dto, read_message, write_message,
};

fn main() {
    if let Err(error) = run() {
        eprintln!("x-dict-daemon: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut config_path: Option<PathBuf> = None;
    let mut socket_path: Option<PathBuf> = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--config" => config_path = Some(arguments.next().ok_or("--config requires a path")?.into()),
            "--socket" => socket_path = Some(arguments.next().ok_or("--socket requires a path")?.into()),
            "--help" | "-h" => {
                println!("Usage: x-dict-daemon [--config PATH] [--socket PATH]");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }

    let socket = socket_path.unwrap_or_else(x_dict_ipc::socket_path);
    let parent = socket.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    let lock = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600)
        .open(socket.with_extension("lock"))?;
    lock.try_lock().map_err(|error| format!("cannot acquire daemon socket lock: {error}"))?;
    match fs::symlink_metadata(&socket) {
        Ok(info) if info.file_type().is_socket() => {
            if UnixStream::connect(&socket).is_ok() {
                return Err(format!("socket already has a listener: {}", socket.display()).into());
            }
            fs::remove_file(&socket)?;
        }
        Ok(_) => return Err(format!("socket path is occupied by a non-socket: {}", socket.display()).into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let loaded = load_state(config_path.as_deref())?;
    let listener = UnixListener::bind(&socket)?;
    let _socket_cleanup = SocketCleanup(socket.clone());
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    eprintln!("listening on {} ({} dictionaries)", socket.display(), loaded.service.catalog().entries().len());
    let state = Arc::new(Mutex::new(loaded));
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let state = state.clone();
                std::thread::spawn(move || serve_connection(stream, &state));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

struct SocketCleanup(PathBuf);

impl Drop for SocketCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Mutable daemon state: active config, service, and session history.
struct KernelState {
    explicit_config: Option<PathBuf>,
    config_path: Option<PathBuf>,
    config: DictionaryConfig,
    service: DictionaryService,
    history: std::collections::VecDeque<String>,
}

fn load_state(explicit: Option<&std::path::Path>) -> Result<KernelState, String> {
    let loaded = x_dict_core::load_dictionary_config(explicit).map_err(|error| error.to_string())?;
    let config = if loaded.present {
        loaded.config
    } else {
        DictionaryConfig {
            dictionary_dirs: x_dict_core::default_dictionary_root().into_iter().collect(),
            ..DictionaryConfig::default()
        }
    };
    let service = open_dictionaries(&config)?;
    Ok(KernelState {
        explicit_config: explicit.map(Path::to_path_buf),
        config_path: loaded.path.or_else(|| x_dict_core::default_config_candidates().into_iter().next()),
        config,
        history: std::collections::VecDeque::new(),
        service,
    })
}

fn open_dictionaries(config: &DictionaryConfig) -> Result<DictionaryService, String> {
    let (catalog, opened) = DictionaryCatalog::discover_roots_opening(&config.dictionary_dirs);
    if catalog.entries().is_empty() {
        if let Some(error) = catalog.diagnostics().first() {
            return Err(error.to_string());
        }
    }
    Ok(DictionaryService::with_opened_dictionaries(catalog, opened))
}

fn serve_connection(stream: UnixStream, state: &Mutex<KernelState>) {
    let peer = match stream.try_clone() {
        Ok(peer) => peer,
        Err(error) => {
            eprintln!("connection clone failed: {error}");
            return;
        }
    };
    let mut reader = BufReader::new(stream);
    let mut writer = peer;

    let dictionaries_loaded = state.lock().service.catalog().entries().len();
    let hello = Message {
        jsonrpc: "2.0".to_owned(),
        id: 0,
        method: None,
        params: Some(serde_json::to_value(Hello {
            protocol: x_dict_ipc::PROTOCOL_VERSION,
            kernel_version: env!("CARGO_PKG_VERSION").to_owned(),
            dictionaries_loaded,
            daemon_pid: std::process::id(),
        }).unwrap_or_default()),
        result: None,
        error: None,
    };
    if write_message(&mut writer, &hello).is_err() {
        return;
    }

    loop {
        let message = match read_message(&mut reader) {
            Ok(message) => message,
            Err(_) => {
                return;
            }
        };
        let request: Request = match message.params {
            Some(params) => match serde_json::from_value(params) {
                Ok(request) => request,
                Err(error) => {
                    let reply = error_reply(message.id, -32600, &error.to_string());
                    let _ = write_message(&mut writer, &reply);
                    continue;
                }
            },
            None => continue,
        };
        let reply = handle(state, message.id, &request);
        if write_message(&mut writer, &reply).is_err() {
            return;
        }
    }
}

fn error_reply(id: u64, code: i64, message: &str) -> Message {
    Message {
        jsonrpc: "2.0".to_owned(),
        id,
        method: None,
        params: None,
        result: None,
        error: Some(RpcError { code, message: message.to_owned() }),
    }
}

fn handle(state: &Mutex<KernelState>, id: u64, request: &Request) -> Message {
    match request {
        Request::ModelAnalyse { word, sentence } => {
            let path = state.lock().config_path.clone();
            let config = path.as_deref().and_then(llm::LlmConfig::read);
            let result = config.ok_or_else(|| "尚未配置模型".to_owned())
                .and_then(|config| llm::analyse(&config, word, sentence))
                .map(|analysis| Response::ModelAnalysis { markdown: analysis.markdown, model: analysis.model });
            return system_reply(id, result);
        }
        Request::Notify { message } => {
            return system_reply(id, notification::send(message).map(|()| Response::NotificationSubmitted));
        }
        _ => {}
    }
    let mut state = state.lock();
    let result = match request {
        Request::Lookup { ids, query, format } => {
            let selected = match resolve_ids(&state, ids) {
                Ok(selected) => selected,
                Err(error) => return error_reply(id, -32602, &error),
            };
            let _ = format;
            let report = state.service.lookup_html(&selected, query);
            if !report.entries.is_empty() {
                record_history(&mut state, query);
            }
            serde_json::to_value(lookup_html_dto(&report))
        }
        Request::LookupRendered { ids, query } => {
            let selected = match resolve_ids(&state, ids) {
                Ok(selected) => selected,
                Err(error) => return error_reply(id, -32602, &error),
            };
            let report = state.service.lookup_rendered(&selected, query);
            if !report.entries.is_empty() {
                record_history(&mut state, query);
            }
            serde_json::to_value(Response::Rendered(report))
        }
        Request::Suggest { ids, prefix, limit } => {
            let selected = match resolve_ids(&state, ids) {
                Ok(selected) => selected,
                Err(error) => return error_reply(id, -32602, &error),
            };
            let report = state.service.suggestions(&selected, prefix, *limit);
            serde_json::to_value(suggestions_dto(&report))
        }
        Request::Resource { dictionary_id, key } => match x_dict_domain::ResourceRef::new(key.clone()) {
            Ok(resource) => match x_dict_domain::DictionaryId::new(dictionary_id.clone()) {
                Ok(dictionary) => match state.service.read_resource(&dictionary, &resource) {
                    Ok(bytes) => {
                        let mime = state
                            .service
                            .resource_info(&dictionary, &resource)
                            .map(|info| info.mime_type)
                            .unwrap_or_else(|_| "application/octet-stream".to_owned());
                        serde_json::to_value(Response::Resource { base64: base64_encode(&bytes), mime })
                    }
                    Err(error) => return error_reply(id, -32000, &error.to_string()),
                },
                Err(error) => return error_reply(id, -32602, &error.to_string()),
            },
            Err(error) => return error_reply(id, -32602, &error.to_string()),
        },
        Request::HistoryGet => serde_json::to_value(Response::History(state.history.iter().map(|query| x_dict_ipc::HistoryEntry { query: query.clone() }).collect())),
        Request::HistoryClear => {
            state.history.clear();
            serde_json::to_value(Response::HistoryCleared)
        }
        Request::Dictionaries => {
            let dictionaries: Vec<DictionaryDto> =
                state.service.catalog().entries().iter().map(dictionary_dto).collect();
            serde_json::to_value(Response::Dictionaries(dictionaries))
        }
        Request::ConfigGet => serde_json::to_value(Response::ConfigGet(ConfigDto {
            dictionary_dirs: state
                .config
                .dictionary_dirs
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
        })),
        Request::SelectionDictionaryGet => {
            serde_json::to_value(Response::SelectionDictionary(state.config.selection_dictionary.clone()))
        }
        Request::SelectionDictionarySet(preference) => {
            if let SelectionDictionary::Dictionary(dictionary_id) = &preference
                && !state.service.catalog().entries().iter().any(|entry| entry.id() == dictionary_id)
            {
                return error_reply(id, -32602, "所选词典当前不可用");
            }
            let Some(path) = state.config_path.as_deref() else {
                return error_reply(id, -32000, "daemon has no configuration file path");
            };
            let mut config = state.config.clone();
            config.selection_dictionary = preference.clone();
            if let Err(error) = x_dict_core::save_selection_dictionary(path, &config) {
                return error_reply(id, -32000, &error.to_string());
            }
            state.config = config;
            serde_json::to_value(Response::SelectionDictionary(preference.clone()))
        }
        Request::ConfigSet { dictionary_dirs } => {
            let Some(path) = state.config_path.as_deref() else {
                return error_reply(id, -32000, "daemon has no configuration file path");
            };
            let mut config = DictionaryConfig {
                dictionary_dirs: dictionary_dirs
                    .iter()
                    .map(PathBuf::from)
                    .collect(),
                ..state.config.clone()
            };
            if let Err(error) = config.resolve_paths(path) {
                return error_reply(id, -32602, &error.to_string());
            }
            let service = match open_dictionaries(&config) {
                Ok(service) => service,
                Err(error) => return error_reply(id, -32000, &error),
            };
            if let Err(error) = x_dict_core::save_dictionary_config(path, &config) {
                return error_reply(id, -32000, &error.to_string());
            }
            let loaded_count = service.catalog().entries().len();
            state.config = config;
            state.service = service;
            serde_json::to_value(Response::Reloaded {
                loaded: loaded_count,
                config_path: state.config_path.as_ref().map(|path| path.display().to_string()),
            })
        }
        Request::Reload => {
            let explicit = state.explicit_config.clone();
            match load_state(explicit.as_deref()) {
                Ok(fresh) => {
                    let loaded = fresh.service.catalog().entries().len();
                    let config_path = fresh.config_path.as_ref().map(|path| path.display().to_string());
                    state.config_path = fresh.config_path;
                    state.config = fresh.config;
                    state.service = fresh.service;
                    serde_json::to_value(Response::Reloaded { loaded, config_path })
                }
                Err(error) => return error_reply(id, -32000, &error),
            }
        }
        Request::ModelStatus => {
            let model = state.config_path.as_deref().and_then(llm::LlmConfig::read).map(|config| config.model);
            serde_json::to_value(Response::ModelStatus(model))
        }
        Request::ModelConfigure { endpoint, api_key, model } => {
            let Some(path) = state.config_path.as_deref() else {
                return error_reply(id, -32000, "daemon has no configuration file path");
            };
            let config = llm::LlmConfig {
                endpoint: endpoint.clone(), api_key: api_key.clone(), model: model.clone(),
            };
            if let Err(error) = config.validate().and_then(|_| config.write(path, &state.config.dictionary_dirs)) {
                return error_reply(id, -32000, &error);
            }
            serde_json::to_value(Response::ModelConfigured)
        }
        Request::ModelAnalyse { .. } | Request::Notify { .. } => unreachable!("handled outside state lock"),
    };
    match result {
        Ok(value) => Message {
            jsonrpc: "2.0".to_owned(),
            id,
            method: None,
            params: None,
            result: Some(value),
            error: None,
        },
        Err(error) => error_reply(id, -32000, &error.to_string()),
    }
}

fn system_reply(id: u64, result: Result<Response, String>) -> Message {
    match result.and_then(|response| serde_json::to_value(response).map_err(|error| error.to_string())) {
        Ok(value) => Message {
            jsonrpc: "2.0".to_owned(), id, method: None, params: None, result: Some(value), error: None,
        },
        Err(error) => error_reply(id, -32000, &error),
    }
}

fn record_history(state: &mut KernelState, query: &str) {
    state.history.retain(|item| item != query);
    state.history.push_front(query.to_owned());
    state.history.truncate(100);
}

fn resolve_ids(state: &KernelState, ids: &[String]) -> Result<Vec<x_dict_domain::DictionaryId>, String> {
    let entries = state.service.catalog().entries();
    ids.iter()
        .map(|value| {
            if let Some(entry) = entries.iter().find(|entry| entry.id().as_str() == value
                || entry.display_name().eq_ignore_ascii_case(value))
            {
                return Ok(entry.id().clone());
            }
            let mut matches = entries.iter().filter(|entry| {
                entry.display_name().to_lowercase().contains(&value.to_lowercase())
            });
            match (matches.next(), matches.next()) {
                (Some(entry), None) => Ok(entry.id().clone()),
                (Some(_), Some(_)) => Err(format!("ambiguous dictionary name: {value}")),
                _ => Err(format!("unknown dictionary: {value}")),
            }
        })
        .collect()
}

fn lookup_html_dto(report: &x_dict_core::HtmlLookupReport) -> x_dict_ipc::LookupReportDto {
    x_dict_ipc::LookupReportDto {
        entries: report.entries.iter().map(|entry| x_dict_ipc::EntryDto {
            dictionary: DictionaryDto { id: entry.dictionary.id.as_str().to_owned(), name: entry.dictionary.name.clone(), path: String::new(), key_count: 0 },
            headword: entry.headword.clone(),
            content: x_dict_ipc::EntryContentDto::Presentation { presentation: entry.presentation.clone() },
        }).collect(),
        diagnostics: report.diagnostics.iter().map(|diagnostic| x_dict_ipc::DiagnosticDto {
            dictionary: diagnostic.dictionary.as_ref().map(|id| id.as_str().to_owned()),
            query: diagnostic.query.clone(),
            message: diagnostic.message.clone(),
        }).collect(),
    }
}

fn suggestions_dto(report: &x_dict_core::SuggestionReport) -> x_dict_ipc::SuggestionReportDto {
    x_dict_ipc::SuggestionReportDto {
        suggestions: report
            .suggestions
            .iter()
            .map(|suggestion| x_dict_ipc::SuggestionDto {
                dictionary: DictionaryDto {
                    id: suggestion.dictionary.id.as_str().to_owned(),
                    name: suggestion.dictionary.name.clone(),
                    path: String::new(),
                    key_count: 0,
                },
                headword: suggestion.headword.clone(),
            })
            .collect(),
        diagnostics: report
            .diagnostics
            .iter()
            .map(|diagnostic| x_dict_ipc::DiagnosticDto {
                dictionary: diagnostic.dictionary.as_ref().map(|id| id.as_str().to_owned()),
                query: diagnostic.query.clone(),
                message: diagnostic.message.clone(),
            })
            .collect(),
    }
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bytes = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let value = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        output.push(ALPHABET[(value >> 18) as usize & 63] as char);
        output.push(ALPHABET[(value >> 12) as usize & 63] as char);
        output.push(if chunk.len() > 1 { ALPHABET[(value >> 6) as usize & 63] as char } else { '=' });
        output.push(if chunk.len() > 2 { ALPHABET[value as usize & 63] as char } else { '=' });
    }
    output
}
