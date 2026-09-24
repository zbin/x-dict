# x-dict CLI

`x-dict` is a small command-line adapter over `x-dict-core`. It discovers local
MDict `.mdx` files, performs exact lookup through `DictionaryService`, and
renders the shared `DefinitionDocument` as plain text or JSON. Parsing and
normalization remain in the core crate; the CLI does not implement another
MDict or HTML parser.

## Usage

```text
x-dict <WORD> [OPTIONS]
x-dict dictionaries [OPTIONS]

Options:
  -r, --root <DIR>                 Dictionary root. If omitted, use
                                   `$XDG_DOCUMENTS_DIR/dict` or
                                   `$HOME/Documents/dict`.
  -f, --format <text|json>         Output format (default: text).
  -d, --dictionary <ID_OR_NAME>    Restrict lookup; repeat this option.
      --help                      Show help.
      --version                   Show version.
```

Examples:

```bash
x-dict hello --root "$HOME/Documents/dict"
x-dict hello --root ./dictionaries --format json
x-dict hello --dictionary "Oxford" --dictionary other.mdx
x-dict dictionaries --root ./dictionaries
x-dict dictionaries --root ./dictionaries --format json
```

Dictionary IDs are root-relative paths (for example `Oxford/main.mdx`). A
`--dictionary` value may instead be an exact catalog display name.

## Exit status

- `0`: a dictionary listing succeeded, or lookup returned at least one entry;
- `1`: lookup completed but no selected dictionary contained the exact word;
- `2`: the root cannot be discovered/read, a requested dictionary argument is
  invalid, or another fatal command error occurred.

Discovery is best-effort for individual malformed files: diagnostics remain
visible in both formats. A root read failure is fatal. JSON lookup output has a
`response.entries` array and a `diagnostics` array; JSON dictionary listing has
`dictionaries` and `diagnostics` arrays.
