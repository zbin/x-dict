//! Platform-neutral GPUI shell for x-dict.
//!
//! [`SearchState`] is independent from GPUI and is the stable protocol between
//! a view and a lookup adapter. [`AppShell`] supplies the GPUI search surface
//! and renders adapter-provided result text; dictionary IO remains outside the
//! view layer.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{div, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled, Window};
use gpui_kit::base::{StyledExt, v_flex};

/// The state exposed by the search surface while a query is handled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchStatus {
    /// No query has been submitted, or the input changed after a result.
    Idle,
    /// A submitted query is awaiting a lookup adapter.
    Searching,
    /// A lookup adapter completed successfully.
    Ready {
        /// Number of entries available to display.
        result_count: usize,
    },
    /// A lookup adapter could not complete the query.
    Error(String),
}

impl SearchStatus {
    /// Returns the short status text suitable for a status surface.
    pub fn message(&self) -> String {
        match self {
            Self::Idle => "Enter a word to search.".to_owned(),
            Self::Searching => "Searching…".to_owned(),
            Self::Ready { result_count } => format!("{result_count} result(s)."),
            Self::Error(message) => format!("Lookup failed: {message}"),
        }
    }
}

/// Deterministic, GPUI-independent state for the search/query boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchState {
    query: String,
    status: SearchStatus,
}

impl Default for SearchState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchState {
    /// Creates an empty search state.
    pub fn new() -> Self {
        Self {
            query: String::new(),
            status: SearchStatus::Idle,
        }
    }

    /// Returns the current input text without normalization.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns the current status.
    pub fn status(&self) -> &SearchStatus {
        &self.status
    }

    /// Updates input text and returns the state to idle.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.status = SearchStatus::Idle;
    }

    /// Marks the query as waiting for a lookup adapter.
    pub fn begin_search(&mut self) -> Option<String> {
        let query = self.query.trim();
        if query.is_empty() {
            self.status = SearchStatus::Idle;
            return None;
        }

        let query = query.to_owned();
        self.status = SearchStatus::Searching;
        Some(query)
    }

    /// Records a successful adapter response.
    pub fn set_ready(&mut self, result_count: usize) {
        self.status = SearchStatus::Ready { result_count };
    }

    /// Records an adapter failure for the current query.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.status = SearchStatus::Error(message.into());
    }
}

/// Event emitted when the user submits a non-empty query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuerySubmitted {
    query: String,
}

impl SearchQuerySubmitted {
    /// Creates a submission event, trimming surrounding whitespace.
    pub fn new(query: impl Into<String>) -> Option<Self> {
        let query = query.into();
        let query = query.trim();
        (!query.is_empty()).then(|| Self {
            query: query.to_owned(),
        })
    }

    /// Returns the normalized submitted query.
    pub fn query(&self) -> &str {
        &self.query
    }
}

/// One renderer-ready dictionary result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResultEntry {
    /// Human-readable dictionary name.
    pub dictionary: String,
    /// Entry key returned by the dictionary.
    pub headword: String,
    /// Plain, structured-definition text suitable for the simple desktop view.
    pub definition: String,
}

/// A lookup adapter response prepared for the shell.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchResult {
    /// Entries to display in dictionary order.
    pub entries: Vec<SearchResultEntry>,
    /// Non-fatal diagnostics to display below the results.
    pub diagnostics: Vec<String>,
}

/// Native GPUI rendering for one dictionary definition.
///
/// The adapter supplies already-normalized text while this view owns only the
/// presentation structure. Keeping this type independent of dictionary IO
/// makes it usable by desktop and future GPUI composition roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionView {
    entry: SearchResultEntry,
}

impl DefinitionView {
    /// Creates a view for one renderer-ready result entry.
    pub fn new(entry: SearchResultEntry) -> Self {
        Self { entry }
    }

    /// Builds a native vertical result element with separately laid-out text lines.
    pub fn into_element(self) -> impl IntoElement {
        let mut view = v_flex()
            .gap_1()
            .child(format!("{} — {}", self.entry.headword, self.entry.dictionary));
        for line in self.entry.definition.lines() {
            view = view.child(line.to_owned());
        }
        view
    }
}

/// The initial GPUI desktop shell.
///
/// The callback is the only lookup integration point. The shell does not know
/// how dictionaries are selected, opened, or queried. Applications that want
/// to render lookup responses directly can use
/// [`Self::new_with_result_callback`].
pub struct AppShell {
    search: SearchState,
    input_state: Entity<InputState>,
    on_query_submitted: Box<dyn FnMut(SearchQuerySubmitted) -> Option<SearchResult>>,
    results: SearchResult,
    catalog_status: String,
    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl AppShell {
    /// Creates a shell with a callback that owns lookup integration.
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        mut on_query_submitted: impl FnMut(SearchQuerySubmitted) + 'static,
    ) -> Self {
        Self::new_with_status(window, cx, "Dictionary status unavailable", move |event| {
            on_query_submitted(event);
            None
        })
    }

    /// Creates a shell whose callback returns display-ready lookup results.
    pub fn new_with_result_callback(
        window: &mut Window,
        cx: &mut Context<Self>,
        on_query_submitted: impl FnMut(SearchQuerySubmitted) -> SearchResult + 'static,
    ) -> Self {
        Self::new_with_result_callback_and_status(
            window,
            cx,
            "Dictionary status unavailable",
            on_query_submitted,
        )
    }

    /// Creates a result-rendering shell with an explicit startup status.
    pub fn new_with_result_callback_and_status(
        window: &mut Window,
        cx: &mut Context<Self>,
        catalog_status: impl Into<String>,
        mut on_query_submitted: impl FnMut(SearchQuerySubmitted) -> SearchResult + 'static,
    ) -> Self {
        Self::new_with_status(window, cx, catalog_status, move |event| {
            Some(on_query_submitted(event))
        })
    }

    fn new_with_status(
        window: &mut Window,
        cx: &mut Context<Self>,
        catalog_status: impl Into<String>,
        on_query_submitted: impl FnMut(SearchQuerySubmitted) -> Option<SearchResult> + 'static,
    ) -> Self {
        let input_state = cx.new(|cx| InputState::new(window, cx).placeholder("Search dictionary"));
        input_state.focus_handle(cx).focus(window, cx);
        let subscription = cx.subscribe_in(&input_state, window, {
            let input_state = input_state.clone();
            move |this, _, event, _, cx| match event {
                InputEvent::Change => {
                    this.search.set_query(input_state.read(cx).value().to_string());
                    this.results = SearchResult::default();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit_query(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }
        });

        Self {
            search: SearchState::default(),
            input_state,
            on_query_submitted: Box::new(on_query_submitted),
            results: SearchResult::default(),
            catalog_status: catalog_status.into(),
            _subscriptions: vec![subscription],
        }
    }

    /// Returns the current query state for an application adapter.
    pub fn search_state(&self) -> &SearchState {
        &self.search
    }

    /// Updates the displayed result count after an adapter completes.
    ///
    /// Adapters that manage their own result surface can use this compatibility
    /// method; result-rendering adapters should prefer [`Self::set_result`].
    pub fn set_ready(&mut self, result_count: usize) {
        self.search.set_ready(result_count);
    }

    /// Updates the result surface after an adapter completes.
    pub fn set_result(&mut self, result: SearchResult) {
        self.search.set_ready(result.entries.len());
        self.results = result;
    }

    /// Updates the result surface after an adapter fails.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.search.set_error(message);
        self.results = SearchResult::default();
    }

    fn submit_query(&mut self, cx: &mut Context<Self>) {
        // A button click can arrive independently of the input's Change event.
        // Read the component state at submission time so both Enter and Search
        // always submit the text currently visible in the input.
        self.search
            .set_query(self.input_state.read(cx).value().to_string());
        let Some(query) = self.search.begin_search() else {
            cx.notify();
            return;
        };

        let event = SearchQuerySubmitted { query };
        if let Some(result) = (self.on_query_submitted)(event) {
            self.set_result(result);
        }
        cx.notify();
    }
}

impl std::fmt::Debug for AppShell {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AppShell")
            .field("search", &self.search)
            .field("catalog_status", &self.catalog_status)
            .field("results", &self.results)
            .finish_non_exhaustive()
    }
}

impl Render for AppShell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let submit = cx.listener(|this, _, _, cx| this.submit_query(cx));
        let mut content = v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .child("x-dict")
            .child("Search")
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(Input::new(&self.input_state).id("dictionary-search").cleanable(true))
                    .child(Button::new("dictionary-search-submit").primary().label("Search").on_click(submit)),
            )
            .child(self.catalog_status.clone())
            .child(self.search.status().message());

        if self.results.entries.is_empty() {
            content = content.child("No matching entries.");
        } else {
            for entry in &self.results.entries {
                content = content.child(DefinitionView::new(entry.clone()).into_element());
            }
        }
        for diagnostic in &self.results.diagnostics {
            content = content.child(format!("Diagnostic: {diagnostic}"));
        }
        content
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchState, SearchStatus, SearchQuerySubmitted};

    #[test]
    fn empty_submission_does_not_start_search() {
        let mut state = SearchState::new();
        state.set_query("  ");

        assert_eq!(state.begin_search(), None);
        assert_eq!(state.status(), &SearchStatus::Idle);
    }

    #[test]
    fn submission_trims_query_and_enters_searching() {
        let mut state = SearchState::new();
        state.set_query("  hello  ");

        assert_eq!(state.begin_search().as_deref(), Some("hello"));
        assert_eq!(state.status(), &SearchStatus::Searching);
    }

    #[test]
    fn input_change_resets_completed_status() {
        let mut state = SearchState::new();
        state.set_query("hello");
        state.set_ready(2);
        state.set_query("help");

        assert_eq!(state.query(), "help");
        assert_eq!(state.status(), &SearchStatus::Idle);
    }

    #[test]
    fn submission_event_rejects_blank_queries() {
        assert_eq!(SearchQuerySubmitted::new("  "), None);
        assert_eq!(SearchQuerySubmitted::new(" hi ").unwrap().query(), "hi");
    }
}
