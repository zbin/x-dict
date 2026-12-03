//! Adapter-independent dictionary lookup, redirect resolution, and entry cache.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use x_dict_domain::{
    DictionaryId, DictionaryMetadata, EntryPresentation, PresentationEntry, ResourceRef,
};

use crate::{
    DictionaryCatalog, MddDictionary, MddResourceError, MdxDictionary, OpenedDictionaries,
};
/// The default number of normalized entries retained by [`DictionaryService`].
pub const DEFAULT_ENTRY_CACHE_CAPACITY: usize = 256;
/// The default number of prefix suggestion entries retained by the service.
pub const DEFAULT_SUGGESTIONS_CACHE_CAPACITY: usize = 256;

/// One prefix suggestion associated with its source dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Dictionary that supplied the indexed key.
    pub dictionary: DictionaryMetadata,
    /// Indexed dictionary key.
    pub headword: String,
}

/// Suggestions and non-fatal diagnostics from a prefix search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuggestionReport {
    /// Matching indexed keys in selected dictionary order.
    pub suggestions: Vec<Suggestion>,
    /// Failures affecting individual dictionaries.
    pub diagnostics: Vec<LookupDiagnostic>,
}

/// A problem encountered while looking up a dictionary entry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LookupDiagnostic {
    /// The dictionary involved, when the problem could be associated with one.
    pub dictionary: Option<DictionaryId>,
    /// The query being resolved when the problem occurred.
    pub query: String,
    /// A stable, human-readable description of the problem.
    pub message: String,
}

/// One renderer-ready entry returned for a native reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlEntry {
    /// Dictionary metadata for the entry source.
    pub dictionary: DictionaryMetadata,
    /// Final entry key after redirect resolution.
    pub headword: String,
    /// Native presentation for supported dictionaries or sanitized HTML fallback.
    pub presentation: PresentationEntry,
}
/// One entry whose body HTML is self-contained.
///
/// Bundled images referenced by the source record are inlined as `data:` URIs,
/// so a renderer needs no resource protocol of its own. Images that cannot be
/// read lose their `src` and keep their alternative text.
///
/// A dictionary family with a typed parser also answers `presentation`, whose
/// senses and examples a native reader lays out with no HTML in between.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedEntry {
    /// Dictionary metadata for the entry source.
    pub dictionary: DictionaryMetadata,
    /// Final entry key after redirect resolution.
    pub headword: String,
    /// Sanitized, self-contained article body.
    pub body_html: String,
    /// The entry's senses, when its dictionary has a typed parser.
    pub presentation: Option<EntryPresentation>,
}

/// Rendered entries and non-fatal diagnostics from one lookup.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct RenderedLookupReport {
    /// Entries in selected dictionary order.
    pub entries: Vec<RenderedEntry>,
    /// Failures affecting individual dictionaries or redirects.
    pub diagnostics: Vec<LookupDiagnostic>,
}


/// HTML entries and non-fatal diagnostics from one lookup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HtmlLookupReport {
    /// Entries in selected dictionary order.
    pub entries: Vec<HtmlEntry>,
    /// Failures affecting individual dictionaries or redirects.
    pub diagnostics: Vec<LookupDiagnostic>,
}

impl LookupDiagnostic {
    /// One diagnostic about `query`, naming the dictionary when it is known.
    fn new(dictionary: Option<DictionaryId>, query: &str, message: impl Into<String>) -> Self {
        Self { dictionary, query: query.to_owned(), message: message.into() }
    }
}

/// A dictionary lookup service shared by desktop and CLI adapters.
///
/// Readers and bounded caches are kept behind mutexes because the underlying
/// MDict parser exposes mutable lookup operations.
#[derive(Debug)]
pub struct DictionaryService {
    catalog: DictionaryCatalog,
    dictionaries: HashMap<DictionaryId, Arc<Mutex<MdxDictionary>>>,
    resources: HashMap<DictionaryId, Arc<Mutex<MddDictionary>>>,
    open_diagnostics: Vec<LookupDiagnostic>,
    resource_cache: Mutex<ResourceCache>,
    suggestions_cache: Mutex<SuggestionCache>,
    redirect_limit: usize,
}

impl DictionaryService {
    /// Constructs a service with an explicit normalized-document cache capacity.
    ///
    /// A zero capacity disables caching. Opening failures are retained as
    /// diagnostics and do not prevent other catalog dictionaries from working.
    pub fn new(catalog: DictionaryCatalog, cache_capacity: usize) -> Self {
        Self::with_cache_capacities(catalog, cache_capacity, cache_capacity)
    }

    /// Constructs a service with independent entry and suggestion capacities.
    /// Suggestion capacity counts cached suggestion entries, not prefix keys.
    pub fn with_cache_capacities(
        catalog: DictionaryCatalog,
        entry_cache_capacity: usize,
        suggestions_cache_capacity: usize,
    ) -> Self {
        Self::adopt(catalog, OpenedDictionaries::default(), entry_cache_capacity, suggestions_cache_capacity)
    }

    /// Constructs a service over `catalog`, reusing the readers discovery opened.
    ///
    /// Every catalog entry whose reader is in `opened` is taken instead of
    /// opened again, which is what keeps startup from reading each dictionary
    /// twice.
    pub fn with_opened_dictionaries(
        catalog: DictionaryCatalog,
        opened: OpenedDictionaries,
    ) -> Self {
        Self::adopt(catalog, opened, DEFAULT_ENTRY_CACHE_CAPACITY, DEFAULT_SUGGESTIONS_CACHE_CAPACITY)
    }

    fn adopt(
        catalog: DictionaryCatalog,
        mut opened: OpenedDictionaries,
        entry_cache_capacity: usize,
        suggestions_cache_capacity: usize,
    ) -> Self {
        let mut dictionaries = HashMap::new();
        let mut resources = HashMap::new();
        let mut open_diagnostics = catalog
            .diagnostics()
            .iter()
            .map(|diagnostic| LookupDiagnostic::new(None, "", diagnostic.to_string()))
            .collect::<Vec<_>>();
        for item in catalog.entries() {
            let reader = match opened.take(&item.metadata.id) {
                Some(reader) => Ok(reader),
                None => MdxDictionary::open(&item.path),
            };
            match reader {
                Ok(dictionary) => {
                    dictionaries.insert(item.metadata.id.clone(), Arc::new(Mutex::new(dictionary)));
                }
                Err(error) => open_diagnostics.push(LookupDiagnostic::new(
                    Some(item.metadata.id.clone()), "", error.to_string(),
                )),
            }
            if !item.mdd_paths.is_empty() {
                match MddDictionary::open_volumes(item.mdd_paths.clone()) {
                    Ok(reader) => { resources.insert(item.metadata.id.clone(), Arc::new(Mutex::new(reader))); }
                    Err(error) => open_diagnostics.push(LookupDiagnostic::new(
                        Some(item.metadata.id.clone()), "", error.to_string(),
                    )),
                }
            }
        }
        Self {
            catalog,
            dictionaries,
            resources,
            open_diagnostics,
            resource_cache: Mutex::new(ResourceCache::new(entry_cache_capacity)),
            suggestions_cache: Mutex::new(SuggestionCache::new(suggestions_cache_capacity)),
            redirect_limit: 16,
        }
    }

    /// Constructs a service using the default entry and suggestion capacities.
    pub fn with_default_cache(catalog: DictionaryCatalog) -> Self {
        Self::with_cache_capacities(catalog, DEFAULT_ENTRY_CACHE_CAPACITY, DEFAULT_SUGGESTIONS_CACHE_CAPACITY)
    }

    /// Returns the catalog used by this service.
    pub fn catalog(&self) -> &DictionaryCatalog {
        &self.catalog
    }

    /// Sets the maximum redirect chain length.
    ///
    /// A limit of zero permits an ordinary entry but rejects every redirect.
    pub fn set_redirect_limit(&mut self, limit: usize) {
        self.redirect_limit = limit;
    }

    /// Performs an exact lookup and returns sanitized HTML articles.
    pub fn lookup_html(&self, dictionary_ids: &[DictionaryId], query: &str) -> HtmlLookupReport {
        let selected = if dictionary_ids.is_empty() {
            self.catalog.entries().iter().map(|entry| &entry.metadata.id).collect::<Vec<_>>()
        } else {
            dictionary_ids.iter().collect::<Vec<_>>()
        };
        let mut report = HtmlLookupReport { diagnostics: self.open_diagnostics.clone(), ..HtmlLookupReport::default() };
        for id in selected {
            let Some(metadata) = self.catalog.entries().iter().find(|entry| entry.metadata.id == *id).map(|entry| entry.metadata.clone()) else {
                report.diagnostics.push(LookupDiagnostic::new(Some(id.clone()), query, "dictionary is not present in the catalog"));
                continue;
            };
            let Some(reader) = self.dictionaries.get(id) else { continue; };
            match self.resolve_html(id, &metadata, reader, query) {
                Ok(Some((headword, presentation))) => report.entries.push(HtmlEntry { dictionary: metadata, headword, presentation }),
                Ok(None) => {}
                Err(diagnostic) => report.diagnostics.push(diagnostic),
            }
        }
        report
    }

    /// Performs an exact lookup and returns self-contained article bodies.
    ///
    /// Every entry is the sanitized HTML of its record, with each bundled image
    /// inlined as a `data:` URI, so a renderer needs no resource protocol of its
    /// own. Dictionaries that also have a native presentation keep it in
    /// [`Self::lookup_html`]; here they render through the same HTML path, which
    /// is what a generic reader shows.
    pub fn lookup_rendered(&self, dictionary_ids: &[DictionaryId], query: &str) -> RenderedLookupReport {
        let selected = if dictionary_ids.is_empty() {
            self.catalog.entries().iter().map(|entry| &entry.metadata.id).collect::<Vec<_>>()
        } else {
            dictionary_ids.iter().collect::<Vec<_>>()
        };
        let mut report = RenderedLookupReport { entries: Vec::new(), diagnostics: self.open_diagnostics.clone() };
        for id in selected {
            let Some(metadata) = self.catalog.entries().iter().find(|entry| entry.metadata.id == *id).map(|entry| entry.metadata.clone()) else {
                report.diagnostics.push(LookupDiagnostic::new(Some(id.clone()), query, "dictionary is not present in the catalog"));
                continue;
            };
            let Some(reader) = self.dictionaries.get(id) else { continue };
            match self.resolve_record(id, reader, query) {
                Ok(Some((headword, html))) => {
                    let (article, presentation) = crate::html::article_readings(&html, &metadata, &headword);
                    report.entries.push(RenderedEntry {
                        dictionary: metadata,
                        headword,
                        body_html: self.inline_resources(id, article.body_html),
                        presentation,
                    });
                }
                Ok(None) => {}
                Err(diagnostic) => report.diagnostics.push(diagnostic),
            }
        }
        report
    }

    /// Resolves redirects and returns the final headword with its raw record HTML.
    fn resolve_record(
        &self,
        id: &DictionaryId,
        reader: &Arc<Mutex<MdxDictionary>>,
        query: &str,
    ) -> Result<Option<(String, String)>, LookupDiagnostic> {
        let mut visited = Vec::new();
        let mut current = query.to_owned();
        loop {
            check_redirect_safety(&current, &visited, self.redirect_limit)
                .map_err(|issue| LookupDiagnostic::new(Some(id.clone()), query, issue.message()))?;
            visited.push(current.clone());
            let raw = {
                let mut dictionary = reader.lock().map_err(|_| LookupDiagnostic::new(Some(id.clone()), query, "dictionary reader poisoned"))?;
                dictionary.lookup(&current)
            };
            let Some(entry) = raw else { return Ok(None) };
            match redirect_target(&entry.html) {
                Ok(None) => return Ok(Some((entry.headword, entry.html))),
                Err(message) => return Err(LookupDiagnostic::new(Some(id.clone()), query, message)),
                Ok(Some(target)) => current = target.to_owned(),
            }
        }
    }

    /// Replaces every `xdict://resource` reference in `body` with a `data:` URI.
    ///
    /// A reference whose bytes cannot be read becomes an empty `src`, so a
    /// renderer shows the alternative text instead of a broken image.
    fn inline_resources(&self, dictionary: &DictionaryId, body: String) -> String {
        const PREFIX: &str = "<img src=\"xdict://resource/";
        if !body.contains(PREFIX) {
            return body;
        }
        let mut output = String::with_capacity(body.len() + 4096);
        let mut rest = body.as_str();
        while let Some(at) = rest.find(PREFIX) {
            output.push_str(&rest[..at]);
            output.push_str("<img src=\"");
            rest = &rest[at + PREFIX.len()..];
            let end = rest.find('"').unwrap_or(rest.len());
            let reference = &rest[..end];
            rest = &rest[end..];
            let key = reference.split_once('/').map_or(reference, |(_, key)| key);
            let Ok(resource) = ResourceRef::new(crate::html::percent_decode(key)) else { continue };
            let Ok(bytes) = self.read_resource(dictionary, &resource) else { continue };
            let mime = self
                .resource_info(dictionary, &resource)
                .map(|info| info.mime_type)
                .unwrap_or_else(|_| "application/octet-stream".to_owned());
            write_data_uri(&mime, &bytes, &mut output);
        }
        output.push_str(rest);
        output
    }
    /// Returns indexed keys beginning with `prefix` in selected dictionary order.
    ///
    /// Empty `dictionary_ids` selects all catalog entries. `limit` bounds the
    /// returned suggestions (zero returns no suggestions). Reader lock and
    /// missing-reader failures are reported while other dictionaries continue.
    pub fn suggestions(
        &self,
        dictionary_ids: &[DictionaryId],
        prefix: &str,
        limit: usize,
    ) -> SuggestionReport {
        let selected = if dictionary_ids.is_empty() {
            self.catalog.entries().iter().map(|entry| &entry.metadata.id).collect::<Vec<_>>()
        } else {
            dictionary_ids.iter().collect::<Vec<_>>()
        };
        let cache_key = SuggestionCacheKey {
            prefix: prefix.to_owned(),
            dictionaries: selected.iter().map(|id| (*id).clone()).collect(),
        };
        let mut report = SuggestionReport { diagnostics: self.open_diagnostics.clone(), ..SuggestionReport::default() };
        if limit == 0 { return report; }
        let cached = self.suggestions_cache.lock().ok().and_then(|mut cache| cache.get(&cache_key));
        if let Some(values) = cached {
            report.suggestions.extend(values.iter().take(limit).cloned());
            return report;
        }
        let mut values = Vec::new();
        for id in selected {
            let Some(metadata) = self.catalog.entries().iter().find(|entry| entry.metadata.id == *id).map(|entry| entry.metadata.clone()) else {
                report.diagnostics.push(LookupDiagnostic::new(Some(id.clone()), prefix, "dictionary is not present in the catalog"));
                continue;
            };
            let Some(reader) = self.dictionaries.get(id) else {
                report.diagnostics.push(LookupDiagnostic::new(Some(id.clone()), prefix, "dictionary reader is unavailable"));
                continue;
            };
            let keys = match reader.lock() {
                Ok(dictionary) => dictionary.prefix_keys(prefix),
                Err(_) => {
                    report.diagnostics.push(LookupDiagnostic::new(Some(id.clone()), prefix, "dictionary reader poisoned"));
                    continue;
                }
            };
            for headword in keys {
                values.push(Suggestion { dictionary: metadata.clone(), headword });
            }
        }
        if let Ok(mut cache) = self.suggestions_cache.lock() {
            cache.insert(cache_key, Arc::from(values.clone().into_boxed_slice()));
        }
        report.suggestions.extend(values.into_iter().take(limit));
        report
    }
    /// Alias for [`Self::suggestions`] with a descriptive API name.
    pub fn prefix_suggestions(&self, dictionary_ids: &[DictionaryId], prefix: &str, limit: usize) -> SuggestionReport {
        self.suggestions(dictionary_ids, prefix, limit)
    }

    /// Reads one bundled resource from a dictionary's associated MDD volumes.
    pub fn read_resource(&self, dictionary_id: &DictionaryId, key: &ResourceRef) -> Result<Vec<u8>, MddResourceError> {
        let cache_key = ResourceCacheKey { dictionary: dictionary_id.clone(), key: key.clone() };
        if let Ok(mut cache) = self.resource_cache.lock() {
            if let Some(bytes) = cache.get(&cache_key) { return Ok((*bytes).clone()); }
        }
        let reader = self.resources.get(dictionary_id).ok_or_else(|| MddResourceError::NotFound { key: key.to_string() })?;
        let bytes = reader.lock().map_err(|_| MddResourceError::Volume { path: std::path::PathBuf::new(), message: "resource reader poisoned".to_owned() })?.read_resource(key)?;
        if let Ok(mut cache) = self.resource_cache.lock() { cache.insert(cache_key, Arc::new(bytes.clone())); }
        Ok(bytes)
    }

    /// Returns metadata for a bundled resource without reading bytes.
    pub fn resource_info(&self, dictionary_id: &DictionaryId, key: &ResourceRef) -> Result<crate::MddResourceInfo, MddResourceError> {
        let reader = self.resources.get(dictionary_id).ok_or_else(|| MddResourceError::NotFound { key: key.to_string() })?;
        reader.lock().map_err(|_| MddResourceError::Volume { path: std::path::PathBuf::new(), message: "resource reader poisoned".to_owned() })?.get_resource_info(key)
    }

    fn resolve_html(
        &self,
        id: &DictionaryId,
        metadata: &DictionaryMetadata,
        reader: &Arc<Mutex<MdxDictionary>>,
        query: &str,
    ) -> Result<Option<(String, PresentationEntry)>, LookupDiagnostic> {
        self.resolve_record(id, reader, query).map(|record| {
            record.map(|(headword, html)| {
                let presentation = crate::presentation_entry_for_dictionary(&html, metadata, headword.clone());
                (headword, presentation)
            })
        })
    }
}


/// Appends `bytes` as a `data:` URI of `mime`, base64-encoded.
fn write_data_uri(mime: &str, bytes: &[u8], output: &mut String) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    output.push_str("data:");
    output.push_str(mime);
    output.push_str(";base64,");
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        output.push(char::from(ALPHABET[(value >> 18) as usize & 63]));
        output.push(char::from(ALPHABET[(value >> 12) as usize & 63]));
        output.push(if chunk.len() > 1 { char::from(ALPHABET[(value >> 6) as usize & 63]) } else { '=' });
        output.push(if chunk.len() > 2 { char::from(ALPHABET[value as usize & 63]) } else { '=' });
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
struct SuggestionCacheKey {
    prefix: String,
    dictionaries: Vec<DictionaryId>,
}

#[derive(Debug)]
struct SuggestionCache {
    capacity: usize,
    values: HashMap<SuggestionCacheKey, Arc<[Suggestion]>>,
    order: VecDeque<SuggestionCacheKey>,
    entries: usize,
}

impl SuggestionCache {
    fn new(capacity: usize) -> Self {
        Self { capacity, values: HashMap::new(), order: VecDeque::new(), entries: 0 }
    }

    fn get(&mut self, key: &SuggestionCacheKey) -> Option<Arc<[Suggestion]>> {
        let value = self.values.get(key).cloned()?;
        self.order.retain(|item| item != key);
        self.order.push_back(key.clone());
        Some(value)
    }

    fn insert(&mut self, key: SuggestionCacheKey, value: Arc<[Suggestion]>) {
        if self.capacity == 0 { return; }
        if let Some(previous) = self.values.remove(&key) {
            self.entries = self.entries.saturating_sub(previous.len());
            self.order.retain(|item| item != &key);
        }
        if value.len() > self.capacity { return; }
        self.entries += value.len();
        self.values.insert(key.clone(), value);
        self.order.push_back(key);
        while self.entries > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(value) = self.values.remove(&oldest) {
                    self.entries = self.entries.saturating_sub(value.len());
                }
            } else { break; }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ResourceCacheKey { dictionary: DictionaryId, key: ResourceRef }

#[derive(Debug)]
struct ResourceCache {
    capacity: usize,
    values: HashMap<ResourceCacheKey, Arc<Vec<u8>>>,
    order: VecDeque<ResourceCacheKey>,
}

impl ResourceCache {
    fn new(capacity: usize) -> Self { Self { capacity, values: HashMap::new(), order: VecDeque::new() } }
    fn get(&mut self, key: &ResourceCacheKey) -> Option<Arc<Vec<u8>>> {
        let value = self.values.get(key).cloned()?;
        self.order.retain(|item| item != key);
        self.order.push_back(key.clone());
        Some(value)
    }
    fn insert(&mut self, key: ResourceCacheKey, value: Arc<Vec<u8>>) {
        if self.capacity == 0 { return; }
        self.values.insert(key.clone(), value);
        self.order.retain(|item| item != &key);
        self.order.push_back(key);
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() { self.values.remove(&oldest); }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::{ResourceCache, ResourceCacheKey, Suggestion, SuggestionCache, SuggestionCacheKey};
    use std::sync::Arc;
    use x_dict_domain::{DictionaryId, DictionaryMetadata, ResourceRef};

    #[test]
    fn resource_cache_evicts_least_recently_used_bytes() {
        let dictionary = x_dict_domain::DictionaryId::new("test.mdx").expect("valid id");
        let resource = |value| ResourceCacheKey {
            dictionary: dictionary.clone(),
            key: ResourceRef::new(value).expect("valid resource key"),
        };
        let mut cache = ResourceCache::new(2);
        cache.insert(resource("a.png"), Arc::new(vec![1]));
        cache.insert(resource("b.png"), Arc::new(vec![2]));
        assert_eq!(cache.get(&resource("a.png")).as_deref(), Some(&vec![1]));
        cache.insert(resource("c.png"), Arc::new(vec![3]));
        assert!(cache.get(&resource("b.png")).is_none());
        assert_eq!(cache.get(&resource("c.png")).as_deref(), Some(&vec![3]));
    }

    #[test]
    fn zero_capacity_does_not_retain_resource_bytes() {
        let key = ResourceCacheKey {
            dictionary: DictionaryId::new("test.mdx").expect("valid id"),
            key: ResourceRef::new("a.png").expect("valid resource key"),
        };
        let mut cache = ResourceCache::new(0);
        cache.insert(key.clone(), Arc::new(vec![1]));
        assert!(cache.get(&key).is_none());
    }

    #[test]
    fn redirect_safety_detects_loops_and_depth() {
        let visited = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(super::check_redirect_safety("a", &visited, 8), Err(super::RedirectIssue::Loop));
        assert_eq!(super::check_redirect_safety("c", &visited, 1), Err(super::RedirectIssue::Depth));
        assert!(super::check_redirect_safety("c", &visited, 2).is_ok());
    }

    fn suggestion_key(value: &str) -> SuggestionCacheKey {
        SuggestionCacheKey { prefix: value.to_owned(), dictionaries: vec![] }
    }

    fn suggestion(value: &str) -> Suggestion {
        Suggestion {
            dictionary: DictionaryMetadata {
                id: DictionaryId::new("test.mdx").expect("valid id"),
                name: "Test".to_owned(),
            },
            headword: value.to_owned(),
        }
    }

    #[test]
    fn suggestion_cache_evicts_by_entry_count_and_lru() {
        let mut cache = SuggestionCache::new(2);
        cache.insert(suggestion_key("a"), Arc::from(vec![suggestion("a")].into_boxed_slice()));
        cache.insert(suggestion_key("b"), Arc::from(vec![suggestion("b")].into_boxed_slice()));
        assert!(cache.get(&suggestion_key("a")).is_some());
        cache.insert(suggestion_key("c"), Arc::from(vec![suggestion("c")].into_boxed_slice()));
        assert!(cache.get(&suggestion_key("a")).is_some());
        assert!(cache.get(&suggestion_key("b")).is_none());
    }

    #[test]
    fn suggestion_cache_zero_capacity_does_not_retain() {
        let mut cache = SuggestionCache::new(0);
        cache.insert(suggestion_key("a"), Arc::from(vec![suggestion("a")].into_boxed_slice()));
        assert!(cache.get(&suggestion_key("a")).is_none());
    }
}
