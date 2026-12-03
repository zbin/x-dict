#!/usr/bin/env bash
# Build and install the per-user service, CLI and Native Shell app.
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo"

if [[ "$(uname -s)" != Darwin ]]; then
    echo "This installer requires macOS." >&2
    exit 2
fi

label=dev.xartifact.x-dict.daemon
session="gui/$(id -u)"
support="$HOME/Library/Application Support/x-dict"
agents="$HOME/Library/LaunchAgents"
plist="$agents/$label.plist"
logs="$HOME/Library/Logs/x-dict"
app=/Applications/x-dict.app
cli="$HOME/.local/bin/x-dict"
daemon="$support/bin/x-dict-daemon"
build="$repo/.nsh/install-macos"

if [[ ! -w /Applications ]]; then
    echo "/Applications is not writable by this user." >&2
    exit 2
fi
if [[ -e "$cli" || -L "$cli" ]]; then
    if [[ ! -L "$cli" || "$(readlink "$cli")" != "$support/bin/x-dict" ]]; then
        echo "A different CLI already occupies $cli." >&2
        exit 2
    fi
fi
if [[ -e "$app" ]]; then
    identifier="$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$app/Contents/Info.plist")"
    if [[ "$identifier" != dev.xartifact.x-dict ]]; then
        echo "A different application already occupies $app." >&2
        exit 2
    fi
fi
launchctl print "$session" >/dev/null

cargo build --release --locked -p x-dict-kernel -p x-dict-cli
nsh check
nsh package --target macos -o "$build"
codesign --verify --deep --strict "$build/x-dict.app"

umask 077
mkdir -p "$support/bin" "$agents" "$logs" "$(dirname "$cli")"
scratch="$(mktemp -d "$support/install.XXXXXX")"
trap 'rmdir "$scratch" 2>/dev/null || true' EXIT
staged_plist="$scratch/$label.plist"
plutil -create xml1 "$staged_plist"
plutil -insert Label -string "$label" "$staged_plist"
plutil -insert ProgramArguments -json '[]' "$staged_plist"
plutil -insert ProgramArguments.0 -string "$daemon" "$staged_plist"
if [[ -n "${X_DICT_CONFIG:-}" ]]; then
    config_path="$X_DICT_CONFIG"
    if [[ "$config_path" != /* ]]; then config_path="$repo/$config_path"; fi
    plutil -insert ProgramArguments.1 -string --config "$staged_plist"
    plutil -insert ProgramArguments.2 -string "$config_path" "$staged_plist"
fi
plutil -insert RunAtLoad -bool YES "$staged_plist"
plutil -insert KeepAlive -bool YES "$staged_plist"
plutil -insert StandardErrorPath -string "$logs/daemon.log" "$staged_plist"
plutil -lint "$staged_plist"

install -m 755 target/release/x-dict-daemon "$scratch/x-dict-daemon"
install -m 755 target/release/x-dict "$scratch/x-dict"
codesign --force --sign - --identifier "$label" "$scratch/x-dict-daemon"
codesign --verify --strict "$scratch/x-dict-daemon"

if cmp -s "$scratch/x-dict-daemon" "$daemon" && cmp -s "$staged_plist" "$plist" \
    && launchctl print "$session/$label" >/dev/null 2>&1; then
    unlink "$scratch/x-dict-daemon"
    unlink "$staged_plist"
else
    if launchctl print "$session/$label" >/dev/null 2>&1; then
        launchctl bootout "$session/$label"
    fi
    mv "$scratch/x-dict-daemon" "$daemon"
    mv "$staged_plist" "$plist"
    for ((attempt = 0; attempt < 20; attempt++)); do
        if launchctl bootstrap "$session" "$plist" 2>"$logs/bootstrap.log"; then
            break
        fi
        if ((attempt == 19)); then
            cat "$logs/bootstrap.log" >&2
            exit 1
        fi
        sleep 0.5
    done
fi
mv "$scratch/x-dict" "$support/bin/x-dict"

for ((attempt = 0; attempt < 120; attempt++)); do
    if env -u X_DICT_SOCKET "$support/bin/x-dict" status; then
        break
    fi
    if ((attempt == 119)); then
        echo "The service did not become ready. See $logs/daemon.log" >&2
        exit 1
    fi
    sleep 0.5
done 2>"$logs/startup-probe.log"

if [[ ! -L "$cli" ]]; then
    ln -s "$support/bin/x-dict" "$cli"
fi

app_stage="$(mktemp -d /Applications/.x-dict-install.XXXXXX)"
ditto "$build/x-dict.app" "$app_stage/x-dict.app"
codesign --verify --deep --strict "$app_stage/x-dict.app"
if [[ -e "$app" ]]; then
    backup="$(mktemp -d "$support/previous-app.XXXXXX")"
    mv "$app" "$backup/x-dict.app"
    if ! mv -n "$app_stage/x-dict.app" "$app" || [[ -e "$app_stage/x-dict.app" ]]; then
        mv -n "$backup/x-dict.app" "$app"
        exit 1
    fi
    printf 'Previous application saved to %s\n' "$backup/x-dict.app"
else
    mv -n "$app_stage/x-dict.app" "$app"
fi
rmdir "$app_stage"
codesign --verify --deep --strict "$app"
printf 'Installed app at %s and CLI at %s\n' "$app" "$cli"
