# x-dict

x-dict reads local MDict dictionaries. The macOS app, the `x-dict` CLI, and the Tinycast extension share a per-user background service, `x-dict-daemon`. The service opens the dictionaries and handles searches, resource access, settings and session history.

## Install on macOS

From the repository root, use Rust 1.97 or newer, the macOS command-line developer tools, and [Native Shell](https://nsh.dev/) 0.7.2 on your `PATH`.

```bash
bash scripts/install-macos.sh
open /Applications/x-dict.app
"$HOME/.local/bin/x-dict" status
```

The installer puts the CLI in `~/.local/bin` and registers the per-user LaunchAgent `dev.xartifact.x-dict.daemon`. The service starts at login and launchd restarts it if it exits. Add `~/.local/bin` to your `PATH` to use the commands below. The service log is at `~/Library/Logs/x-dict/daemon.log`.

## Build for Linux

Build the Native Shell desktop app on Linux with Rust, NSH 0.7.2, the GTK 4 and WebKitGTK development packages, OpenSSL development headers, and `appimagetool`. See the [NSH Linux requirements](https://nsh.dev/versions/v0.7.2/docs/linux/).

The AppImage and GTK lookup flow were verified on Ubuntu 24.04 ARM64.

```bash
bash scripts/package-linux.sh
```

The default output directory is `.nsh/linux`. It contains the AppImage and the companion `bin/x-dict` and `bin/x-dict-daemon` executables. The desktop uses the system GTK libraries, and the daemon needs OpenSSL 3 at runtime. Point the config at your dictionaries as described below, then start the daemon in one terminal.

```bash
.nsh/linux/bin/x-dict-daemon
```

In another terminal, check that the daemon has loaded the dictionaries, then open the AppImage from that output directory.

```bash
.nsh/linux/bin/x-dict status
./.nsh/linux/x-dict-$(uname -m).AppImage
```

## Add dictionaries

Place each `.mdx` file and its accompanying `.mdd` resource volumes in the same directory. x-dict associates resource volumes by filename, for example `example.mdx`, `example.mdd`, and `example.1.mdd`.

```bash
x-dict set-directories "$HOME/Documents/词典"
x-dict dictionaries
```

`set-directories` replaces the active list, saves it in the daemon configuration, and reloads the catalog. Pass all the directories you want to search. Use `x-dict config` to see the active list or `x-dict reload` after adding files.

The daemon checks its startup `--config` path, then `X_DICT_CONFIG`, then `$XDG_CONFIG_HOME/x-dict/config.toml` and `~/.config/x-dict/config.toml`. Without a config file it picks one root. It uses `$XDG_DOCUMENTS_DIR/dict` when that variable is set. Otherwise it prefers `~/Documents/dict` and falls back to an existing `~/Documents/词典`.

```toml
dictionary_dirs = ["~/Documents/词典", "/data/dictionaries"]
```

Relative directory paths are resolved from the config file's location. An empty list disables discovery. The supported files are MDict `.mdx` entries and associated `.mdd` resources.

## Read and look up words

- Search all dictionaries or pick a source in the sidebar. Each source in the combined results can be collapsed independently.
- The reader uses structured definitions, translations, examples and related terms when it recognizes the entry. **完整词条** opens the sanitized HTML, and **阅读版** returns to the structured view. Entries without a structured view open as sanitized HTML. Source scripts and stylesheets are discarded. Local audio playback and table cells spanning multiple rows are current reader limitations.
- Select text in the article or open **浮窗查词** to look up a word in place. The floating panel has its own dictionary selector and remembers the last choice as its default. Select text and use **查选中的词**, or click a related word, to continue looking up words in that panel. **返回** restores the previous query, dictionary scope and scroll position within the open panel.

### Command line

```bash
x-dict -d Macmillan close
x-dict -f json dictionaries
x-dict -f json -- "close up"
x-dict history
```

Use `-d` again to select additional dictionaries. An exact lookup returns exit code `1` for no matches. The [CLI reference](crates/x-dict-cli/README.md) lists the commands and JSON output options. Prefix searches with `x-dict search` currently fail because the daemon response is missing its `type` field.

### Tinycast

Install the [Raycast-compatible extension](apps/raycast/README.md) and set its alias to `def`. In Tinycast 0.17.0 the launcher uses a separate argument field. Type `def`, press Tab, enter the word or phrase, then press Return. The preview lets you switch dictionaries and remembers the selected scope.

### AI grammar analysis

Set a model and access key in **模型设置…** to enable **AI 语法解析** on example sentences. When you press the button, the daemon sends the selected example to the configured x-herald model. The gateway host is restricted to `x-herald.ts.xartifact.dev`. The access key is saved in the daemon's local configuration file.

## Develop and test

Build and test the Rust workspace from the repository root.

```bash
cargo test --workspace --locked
nsh check
```

The [UI suite](App.test.tsx) exercises real local dictionaries. Its cases expect specific editions and entries in the eight-dictionary development collection. Point it at an isolated daemon, since the tests change history and the floating panel preference. Copy the directory list into a separate `/tmp/x-dict-dev.toml` and start the daemon in one terminal.

```bash
cargo run --release --locked -p x-dict-kernel -- \
  --config /tmp/x-dict-dev.toml --socket /tmp/x-dict-dev.sock
```

In another terminal, check that the daemon has loaded the dictionaries before running the Native Shell app or tests against that socket.

```bash
export X_DICT_SOCKET=/tmp/x-dict-dev.sock
cargo run --locked -p x-dict-cli -- status
nsh test App.test.tsx
nsh test App.test.tsx --target macos --filter floating
nsh run
```

### Repository layout

| Path | Role |
| --- | --- |
| [App.tsx](App.tsx), [ext/x-dict-native](ext/x-dict-native) | Native Shell application and Rust IPC adapter |
| [crates/x-dict-kernel](crates/x-dict-kernel), [crates/x-dict-ipc](crates/x-dict-ipc) | Daemon and local socket protocol |
| [crates/x-dict-core](crates/x-dict-core), [crates/x-dict-domain](crates/x-dict-domain) | MDict parsing, resource handling and entry model |
| [crates/x-dict-cli](crates/x-dict-cli), [apps/raycast](apps/raycast) | CLI and launcher extension |

Native Shell is the desktop UI for macOS and the Linux AppImage. See the [architecture overview](docs/architecture.md) for platform boundaries and the [reader design](DESIGN.md) for UI behavior.
