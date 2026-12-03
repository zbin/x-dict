# x-dict architecture

The daemon owns MDict readers, indexes, caches, settings writes, session history,
model requests and local notifications. The core crate implements dictionary
parsing and stores no client state. CLI and GUI use the daemon's local IPC
socket and handle input and presentation.

## Service lifecycle

The macOS installer registers a per-user LaunchAgent with `KeepAlive`. The
daemon opens one private socket and takes a file lock before reading the
catalog. It holds that lock until exit. A new process can replace a stale
socket after acquiring the lock. Fresh IPC connections use protocol 2 and
report the daemon PID and number of loaded dictionaries.

Native Shell and CLI lookups use `lookup.rendered`, which supplies a typed
presentation and sanitized HTML with bundled images resolved. The CLI also
uses `suggest` for prefix searches. Lookup history belongs to the daemon
session and is bounded to 100 entries.

## Dictionary configuration

Optional TOML configuration is loaded by the core API
`load_dictionary_config`. Selection precedence is explicit `--config`, then
`X_DICT_CONFIG`, then `$XDG_CONFIG_HOME/x-dict/config.toml`, then
`$HOME/.config/x-dict/config.toml`. An absent default file preserves the
existing default discovery. The daemon accepts the configuration path at
startup. Clients request configuration changes using IPC.

```toml
dictionary_dirs = ["~/Documents/词典", "/data/dictionaries"]
```

Leading `~` expands using `HOME`; relative directories resolve relative to the
configuration file. An explicit empty `dictionary_dirs` list intentionally
loads no roots. `DictionaryCatalog::discover_roots` scans configured roots in
stable order and reports deterministic ID collisions.

## Desktop client

The Native Shell client is `App.tsx` over `ext/x-dict-native`. TSX owns the
screens and mirrors responses from the Rust IPC adapter into signals. The
daemon's `DictionaryService::with_opened_dictionaries` takes the readers that
`DictionaryCatalog::discover_roots_opening` already opened, so an index is
read once per daemon start or catalog reload.

macOS and Linux use the same NSH entry and native adapter. The Linux package
ships the AppImage alongside the daemon and CLI. Both Linux clients use the
daemon's Unix socket, normally under `$XDG_RUNTIME_DIR/x-dict`.

The shared reader and Rust dictionary core are the starting point for other
platforms. Windows needs a local IPC transport for its native client. Mobile
and web builds need lookup adapters that match their filesystem access and
application lifecycle.

`ext/` is a workspace of its own because `nsh` builds it standalone. The crates
it uses across the boundary are `x-dict-ipc` and `x-dict-domain`.

## Entry parsers

A dictionary family with a typed parser answers an `EntryPresentation` (header,
senses, examples, translations, sections) alongside HTML. The older
`DefinitionDocument` is available from core's HTML normalizer.
`RenderedEntry` carries an optional `EntryPresentation` and the sanitized
HTML body. The clients use the structured fields for reading and keep the
HTML for a complete reading or fallback.

Families mark the same things with different names, but share one shape.
`crates/x-dict-core/src/entry.rs` has a single parser that reads a `Recipe`, and
`recipe_for_dictionary` picks one by catalog id or display name. A family is a
table, not a parser.

| Recipe | Named by | Senses | Notes |
|---|---|---|---|
| `MACMILLAN` | classes | yes | gloss inside the definition |
| `OXFORD` | classes and tags | yes | number is an `li` attribute; gloss is a `<chn>` beside the definition |
| `MERRIAM_WEBSTER` | classes | yes | number sits above the sense |
| `COLLINS_COBUILD` | classes | yes | one `caption` holds number, part of speech, gloss and sentence |
| `READERS_DIGEST` | classes | prose | usage guide: paragraphs, examples inline |
| `ENGLISH_USAGE` | tags | prose | `<hd>`, `<x>`, `<en>`, `<cn>` |

Four shapes the parser handles beyond plain classes: a part may be a tag
(`<chn>`, `<hd>`, `<en>`); a number or gloss may sit in the element containing
the sense rather than inside it; a gloss may be split over several elements of
one class; and a prose entry has no numbered senses, so its paragraphs become
sections.

## Model features

`crates/x-dict-kernel/src/llm.rs` calls an OpenAI-compatible chat endpoint through
the x-herald gateway. It reads its settings from the configuration file's
`[llm]` section; without one the app hides the actions and makes no request.
Only the daemon sends the HTTP request. Its gateway host is restricted to
`x-herald.ts.xartifact.dev`.

`save_dictionary_config` edits the existing TOML document in place, so the
app's own sections (`[llm]`) survive a dictionary-directory save.

## Historical design notes

- [Kernel and UI separation](archive/architecture-v2.md)
- [GPUI dictionary rendering](archive/rendering-architecture-v3.md)
