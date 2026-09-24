//! Adapter-independent dictionary lookup, redirect resolution, and entry cache.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use x_dict_domain::{
    DictionaryEntry, DictionaryId, DictionaryMetadata, DefinitionDocument, LookupRequest,
    LookupResponse,
};

use crate::{normalize_mdict_html, DictionaryCatalog, MdxDictionary};

/// The default number of normalized entries retained by [`DictionaryService`].
pub const DEFAULT_ENTRY_CACHE_CAPACITY: usize = 256;

/// A problem encountered while looking up a dictionary entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupDiagnostic {
    /// The dictionary involved, when the problem could be associated with one.
    pub dictionary: Option<DictionaryId>,
    /// The query being resolved when the problem occurred.
    pub query: String,
    /// A stable, human-readable description of the problem.
    pub message: String,
}

/// Structured results and non-fatal diagnostics from a lookup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookupReport {
    /// Entries that were successfully read and normalized.
    pub response: LookupResponse,
    /// Failures affecting individual dictionaries or redirects.
    pub diagnostics: Vec<LookupDiagnostic>,
}

impl LookupReport {
    fn diagnostic(
        dictionary: Option<DictionaryId>,
        query: &str,
        message: impl Into<String>,
    ) -> LookupDiagnostic {
        LookupDiagnostic {
            dictionary,
            query: query.to_owned(),
            message: message.into(),
        }
    }
}

/// A dictionary lookup service shared by desktop and CLI adapters.
///
/// Readers are opened once per catalog entry and guarded because the MDict
/// dependency currently exposes mutable lookup. Record data is read lazily;
/// only normalized documents are retained in the bounded entry cache.
#[derive(Debug)]
pub struct DictionaryService {
    catalog: DictionaryCatalog,
    dictionaries: HashMap<DictionaryId, Arc<Mutex<MdxDictionary>>>,
    open_diagnostics: Vec<LookupDiagnostic>,
    entry_cache: Mutex<EntryCache>,
    redirect_limit: usize,
}

impl DictionaryService {
    /// Constructs a service with an explicit normalized-document cache capacity.
    ///
    /// A zero capacity disables caching. Opening failures are retained as
    /// diagnostics and do not prevent other catalog dictionaries from working.
    pub fn new(catalog: DictionaryCatalog, cache_capacity: usize) -> Self {
        let mut dictionaries = HashMap::new();
        let mut open_diagnostics = catalog
            .diagnostics()
            .iter()
            .map(|diagnostic| LookupReport::diagnostic(None, "", diagnostic.to_string()))
            .collect::<Vec<_>>();
        for item in catalog.entries() {
            match MdxDictionary::open(&item.path) {
                Ok(dictionary) => {
                    dictionaries.insert(
                        item.metadata.id.clone(),
                        Arc::new(Mutex::new(dictionary)),
                    );
                }
                Err(error) => open_diagnostics.push(LookupReport::diagnostic(
                    Some(item.metadata.id.clone()),
                    "",
                    error.to_string(),
                )),
            }
        }
        Self {
            catalog,
            dictionaries,
            open_diagnostics,
            entry_cache: Mutex::new(EntryCache::new(cache_capacity)),
            redirect_limit: 16,
        }
    }

    /// Constructs a service using [`DEFAULT_ENTRY_CACHE_CAPACITY`].
    pub fn with_default_cache(catalog: DictionaryCatalog) -> Self {
        Self::new(catalog, DEFAULT_ENTRY_CACHE_CAPACITY)
    }

    /// Returns the catalog used by this service.
    pub fn catalog(&self) -> &DictionaryCatalog {
        &self.catalog
    }

    /// Returns the configured normalized-document cache capacity.
    pub fn cache_capacity(&self) -> usize {
        self.entry_cache
            .lock()
            .map(|cache| cache.capacity())
            .unwrap_or(0)
    }

    /// Sets the maximum redirect chain length.
    ///
    /// A limit of zero permits an ordinary entry but rejects every redirect.
    pub fn set_redirect_limit(&mut self, limit: usize) {
        self.redirect_limit = limit;
    }

    /// Performs a lookup for the dictionaries named by `request`.
    pub fn lookup_request(&self, request: &LookupRequest) -> LookupReport {
        self.lookup(&request.dictionary_ids, &request.query)
    }

    /// Performs an exact lookup in each selected dictionary, in selection order.
    ///
    /// Empty `dictionary_ids` selects every successfully discovered dictionary
    /// in catalog order. A failed dictionary contributes a diagnostic only; it
    /// cannot hide entries returned by another dictionary.
    pub fn lookup(&self, dictionary_ids: &[DictionaryId], query: &str) -> LookupReport {
        let selected = if dictionary_ids.is_empty() {
            self.catalog
                .entries()
                .iter()
                .map(|entry| &entry.metadata.id)
                .collect::<Vec<_>>()
        } else {
            dictionary_ids.iter().collect::<Vec<_>>()
        };
        let mut report = LookupReport {
            diagnostics: self.open_diagnostics.clone(),
            ..LookupReport::default()
        };
        for id in selected {
            let Some(metadata) = self
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.metadata.id == *id)
                .map(|entry| entry.metadata.clone())
            else {
                report.diagnostics.push(LookupReport::diagnostic(
                    Some(id.clone()),
                    query,
                    "dictionary is not present in the catalog",
                ));
                continue;
            };
            let Some(reader) = self.dictionaries.get(id) else {
                continue;
            };
            match self.resolve(id, &metadata, reader, query) {
                Ok(Some(document)) => report.response.entries.push(DictionaryEntry {
                    dictionary: metadata,
                    headword: query.to_owned(),
                    document,
                }),
                Ok(None) => {}
                Err(diagnostic) => report.diagnostics.push(diagnostic),
            }
        }
        report
    }

    fn resolve(
        &self,
        id: &DictionaryId,
        _metadata: &DictionaryMetadata,
        reader: &Arc<Mutex<MdxDictionary>>,
        query: &str,
    ) -> Result<Option<DefinitionDocument>, LookupDiagnostic> {
        let key = LookupCacheKey {
            dictionary: id.clone(),
            query: query.to_owned(),
        };
        if let Ok(mut cache) = self.entry_cache.lock() {
            if let Some(document) = cache.get(&key) {
                return Ok(Some((*document).clone()));
            }
        }

        let mut visited = Vec::new();
        let mut current = query.to_owned();
        let document = loop {
            check_redirect_safety(&current, &visited, self.redirect_limit).map_err(|issue| {
                LookupReport::diagnostic(Some(id.clone()), query, issue.message())
            })?;
            visited.push(current.clone());
            let raw = {
                let mut dictionary = reader.lock().map_err(|_| {
                    LookupReport::diagnostic(Some(id.clone()), query, "dictionary reader poisoned")
                })?;
                dictionary.lookup(&current)
            };
            let Some(entry) = raw else { return Ok(None) };
            match redirect_target(&entry.html) {
                Ok(None) => break normalize_mdict_html(&entry.html),
                Err(message) => {
                    return Err(LookupReport::diagnostic(Some(id.clone()), query, message));
                }
                Ok(Some(target)) => {
                    current = target.to_owned();
                }
            }
        };

        if let Ok(mut cache) = self.entry_cache.lock() {
            cache.insert(key, Arc::new(document.clone()));
        }
        Ok(Some(document))
    }
}

fn redirect_target(html: &str) -> Result<Option<&str>, &'static str> {
    let html = html.trim();
    if let Some(target) = html.strip_prefix("@@@LINK=") {
        let target = target.trim();
        if target.is_empty() {
            return Err("malformed redirect: empty target");
        }
        return Ok(Some(target));
    }
    if html.starts_with("@@@LINK") {
        return Err("malformed redirect: expected @@@LINK=<target>");
    }
    Ok(None)
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectIssue {
    Loop,
    Depth,
}

impl RedirectIssue {
    fn message(self) -> &'static str {
        match self {
            Self::Loop => "redirect loop detected",
            Self::Depth => "redirect depth limit exceeded",
        }
    }
}

fn check_redirect_safety(
    current: &str,
    visited: &[String],
    redirect_limit: usize,
) -> Result<(), RedirectIssue> {
    if visited.iter().any(|seen| seen == current) {
        return Err(RedirectIssue::Loop);
    }
    if visited.len() > redirect_limit {
        return Err(RedirectIssue::Depth);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LookupCacheKey {
    dictionary: DictionaryId,
    query: String,
}

#[derive(Debug)]
struct EntryCache {
    capacity: usize,
    values: HashMap<LookupCacheKey, Arc<DefinitionDocument>>,
    order: VecDeque<LookupCacheKey>,
}

impl EntryCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            values: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn capacity(&self) -> usize {
        self.capacity
    }

    fn get(&mut self, key: &LookupCacheKey) -> Option<Arc<DefinitionDocument>> {
        let value = self.values.get(key).cloned()?;
        self.order.retain(|item| item != key);
        self.order.push_back(key.clone());
        Some(value)
    }

    fn insert(&mut self, key: LookupCacheKey, value: Arc<DefinitionDocument>) {
        if self.capacity == 0 {
            return;
        }
        self.values.insert(key.clone(), value);
        self.order.retain(|item| item != &key);
        self.order.push_back(key);
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.values.remove(&oldest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EntryCache, LookupCacheKey};
    use std::sync::Arc;
    use x_dict_domain::DefinitionDocument;

    fn key(value: &str) -> LookupCacheKey {
        LookupCacheKey {
            dictionary: x_dict_domain::DictionaryId::new("test.mdx").expect("valid id"),
            query: value.to_owned(),
        }
    }

    #[test]
    fn cache_evicts_least_recently_used_entry() {
        let mut cache = EntryCache::new(2);
        cache.insert(key("a"), Arc::new(DefinitionDocument::default()));
        cache.insert(key("b"), Arc::new(DefinitionDocument::default()));
        assert!(cache.get(&key("a")).is_some());
        cache.insert(key("c"), Arc::new(DefinitionDocument::default()));
        assert!(cache.get(&key("a")).is_some());
        assert!(cache.get(&key("b")).is_none());
        assert!(cache.get(&key("c")).is_some());
    }

    #[test]
    fn zero_capacity_does_not_retain_entries() {
        let mut cache = EntryCache::new(0);
        cache.insert(key("a"), Arc::new(DefinitionDocument::default()));
        assert!(cache.get(&key("a")).is_none());
    }

    #[test]
    fn redirect_safety_detects_loops_and_depth() {
        let visited = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(super::check_redirect_safety("a", &visited, 8), Err(super::RedirectIssue::Loop));
        assert_eq!(super::check_redirect_safety("c", &visited, 1), Err(super::RedirectIssue::Depth));
        assert!(super::check_redirect_safety("c", &visited, 2).is_ok());
    }
}
