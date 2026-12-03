# x-dict-core MDict spike

This crate provides MDict discovery, lookup, resources, and normalized domain documents.

## TOML dictionary configuration

The optional configuration file is selected from `X_DICT_CONFIG`, then
`$XDG_CONFIG_HOME/x-dict/config.toml`, then `$HOME/.config/x-dict/config.toml`.
An explicit path is fatal when missing or invalid. Example:

```toml
# ~/.config/x-dict/config.toml
dictionary_dirs = ["~/Documents/词典", "/data/dictionaries"]
```

Configured paths expand a leading `~` with `HOME`; relative paths resolve from
the configuration file's parent directory. An explicitly empty list is valid
and discovers no dictionaries. `DictionaryCatalog::discover_roots` scans each
configured directory in stable order and disambiguates duplicate IDs.

Without a configuration file, `DictionaryCatalog::discover_default()` retains
the existing `$XDG_DOCUMENTS_DIR/dict`, `$HOME/Documents/dict`, and
`$HOME/Documents/词典` behavior.
