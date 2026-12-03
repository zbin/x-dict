# Dictionary reader design

The macOS Native Shell app is organized around repeated lookup. Search and library selection stay in place while the reading pane changes. The reader centers a single measure with a serif headword, compact lexical metadata, and a stable gutter for sense markers. Definitions, translations, and examples have distinct line spacing. Each dictionary has its own source heading and can expose the full reading from the same entry. The Iris palette follows the system appearance.

| Change | Treatment | Reduced motion |
| --- | --- | --- |
| Search, source, history and reading controls | Hover and pressed color transition, 150 ms ease-out. Keyboard focus appears immediately. | Immediate color feedback. |
| Switching dictionaries | The selection wash follows the chosen source. The result scroll returns to the top without animation so the new word starts in a predictable place. | Immediate selection and scroll. |
| Lookup and its outcome | Pending, empty, error and result states replace one another when their actual state changes. No artificial delay or animated placeholder. | Same behavior. |
| Reading view and full entry | The chosen view opens in place and retains the source heading and control. No movement of the document while it is being read. | Same behavior. |
| Additional examples | Two examples introduce a sense. The expansion control stays below these two pairs while the additional pairs open or close beneath it. The block reflows immediately. | Same behavior. |
| Entry cross-reference | Begin a new lookup in the current scope and reset the reading pane to the top. | Same behavior. |
| Related terms and idioms | Related terms wrap as individual links. Idioms keep their own titles, definitions and examples. Long link groups expand in place. | Same behavior. |
| Dictionary disclosure | Each source opens and closes in place. The source name and its disclosure stay visible. | Same behavior. |
| Lookup from a selection | A short selection opens its result panel beside the selected text. The panel includes an editable query field. Escape, scrolling the pane, or a press outside dismisses a selection-anchored panel. | Same behavior. |
| Floating lookup | The toolbar opens the same panel with focus in its query field. A submitted term updates the panel in place, with loading feedback while the lookup runs. | Same behavior. |
| Floating lookup dictionary | The selector in the panel shows the current scope and re-runs the current word when the user changes it. The choice also becomes the default for the next panel. | Immediate selection and scroll. |
| Lookup inside the floating panel | Select text and use the selection action, or follow a related term. Each opens its results in the existing panel. | Same behavior. |
| Back in the floating panel | Back restores the prior word, dictionary scope and reading position in the panel. | Immediate scroll restoration. |
| Analysis under an example | The action shows progress and the answer appears under the relevant text. No animation or reordering while text is selected. | Same behavior. |
