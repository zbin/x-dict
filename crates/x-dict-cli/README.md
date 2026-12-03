# x-dict CLI

`x-dict` sends local IPC requests to `x-dict-daemon` and formats the response
as plain text or JSON. The daemon owns the loaded dictionary collection and
the resources it resolves.

## Usage

```bash
x-dict status
x-dict dictionary-word
x-dict close -d Macmillan
x-dict search clo --limit 5 -f json
x-dict dictionaries -f json
x-dict config
x-dict set-directories '~/Documents/词典'
x-dict reload
x-dict history
x-dict clear-history
x-dict notify "Complete"
```

`-d` accepts a dictionary ID from `x-dict dictionaries`, an exact display
name, or an unambiguous part of a display name. Repeat it for multiple
dictionaries. `-f json` preserves the lookup report's `entries` and
`diagnostics`. Prefix searches return `suggestions` and `diagnostics`.

The daemon accepts `--config PATH` when it starts. Use `set-directories` to
change the active collection and keep the rest of its TOML configuration.
Both clients use the default socket unless `X_DICT_SOCKET` specifies a separate
running instance. See the [repo README](../../README.md) for installation.

## Exit status

- `0` means the command succeeded.
- `1` means lookup or prefix search found no matches.
- `2` means the request was invalid or the daemon could not serve it.
