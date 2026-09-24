# x-dict-core MDict spike

`MdxDictionary` is the intentionally narrow first core boundary:

- `MdxDictionary::open(path)` accepts one lowercase `.mdx` file and parses its MDict header/key index.
- `header()` exposes stable metadata (`engine_version`, `encoding`, `format`, `encryption`, and all attributes).
- `key_count()` reports the index count.
- `lookup(key)` lazily reads one record and returns raw decoded HTML (`MdxEntry`). It does not read the complete source file into memory.

The crate uses `rs-mdict` 0.1.1, whose published manifest identifies an MIT license and whose implementation supports MDict v2 key-info encryption (`Encrypted="2"`), UTF-8/UTF-16 and compressed blocks. The dependency parses the key index during open and positions record reads for lookup. No `.mdx`/`.mdd` or copyrighted dictionary data is included here.

## Lookup service

`DictionaryService::new(catalog, cache_capacity)` opens each successfully
discovered MDX file and provides adapter-independent exact lookup. Use
`lookup_request` with the domain `LookupRequest`, or `lookup` with an ordered
slice of `DictionaryId` values. An empty selection searches every catalog
entry. Results are returned as normalized `DefinitionDocument` values inside
`LookupReport`; per-dictionary failures and malformed redirect diagnostics are
reported without discarding successful results from other dictionaries.

`@@@LINK=` records are followed with loop detection and a bounded redirect
depth. The normalized-document cache is an explicit LRU with deterministic
eviction; pass zero capacity to disable it or use
`DictionaryService::with_default_cache` for the default capacity. Only domain
documents are cached, never presentation objects or complete dictionary files.

## Explicit limitations

This crate does not resolve `entry://`/`sound://` references, read MDD
resources, expose prefix search, or handle multi-volume resources. `Encrypted="1"`
record-block dictionaries and unknown encryption flags are surfaced in
metadata but are not promised as a supported product contract. The reader
still performs positioned record reads and does not load a source file into
memory.

## Catalog discovery

`DictionaryCatalog::discover(root)` scans `.mdx` files directly under `root`
and directly under each immediate child directory. It intentionally does not
walk deeper directories. Entries are sorted by root-relative path, and each
successful entry contains a stable relative-path `DictionaryId`, display name,
source path, parsed header, and indexed key count. A header `Title` is used as
the display name when present; otherwise the immediate dictionary directory (or
file stem at the root) is used.

Malformed or unreadable candidates are retained as `DiscoveryDiagnostic` values
and do not prevent other candidates from being discovered. Filesystem access
failures are reported in the same way. `DictionaryCatalog::discover_default()`
uses `$XDG_DOCUMENTS_DIR/dict`, falling back to `$HOME/Documents/dict`; the
core crate reads these environment variables but contains no OS-specific
conditional code. Platform adapters may select a root explicitly and call
`discover`.

## Diagnostic run against local dictionaries

The fixture-free example accepts a user-owned path:

```text
cargo run -p x-dict-core --example inspect_mdx -- \
  "$HOME/Documents/dict/新牛津_2.4/新牛津Beta_V2.4.mdx" hello
```

The New Oxford file is MDict 1.2 with `Encrypted="0"`, not an Encrypted=2 fixture. In the local diagnostic probe, `rs-mdict` opened it and returned `hello`; this crate deliberately keeps the same lookup as a raw-HTML result and does not claim normalized definition success. An Encrypted=2 local dictionary (for example Collins COBUILD) was also opened and `hello` was read successfully by the dependency probe. Run the example above (or its Encrypted=2 equivalent) to exercise the public API on a local file.
