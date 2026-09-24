# x-dict-gpui

`x-dict-gpui` is the platform-neutral GPUI shell for the x-dict desktop
application. It uses `gpui-kit`, which supplies compatible GPUI and
gpui-component releases, and keeps dictionary IO outside the view layer.

## Integration

Add `x-dict-gpui` to the desktop composition root, initialize gpui-kit, and
open an `AppShell` in a window:

```rust,no_run
use gpui_kit::*;
use x_dict_gpui::AppShell;

gpui_kit::application().run(|cx| {
    gpui_kit::init(cx);
    cx.open_window(WindowOptions::default(), |window, cx| {
        cx.new(|cx| AppShell::new(window, cx, |event| {
            // Forward event.query() to the lookup/service adapter.
        }))
    }).expect("failed to open window");
});
```

The native client is in `apps/desktop`. Run it with the default local root
(`$HOME/Documents/dict`, or the platform environment documented by core):

```text
cargo run -p x-dict-desktop
```

Pass a dictionary root as the first argument to override discovery:

```text
cargo run -p x-dict-desktop -- /path/to/dict
```

The composition root performs discovery and synchronous lookup on the UI
thread for this MVP. Dictionary files are opened once and normalized entries
are bounded by the core service cache; a future release can move lookup to a
background task without changing the view boundary.

Build the workspace with the normal Cargo workspace commands. Native window
and platform setup belongs in `apps/desktop`; this crate itself is
platform-neutral.
## Current shell boundary

The shell provides:

- a visible GPUI search input and submit button;
- Enter and button-submit events carrying a trimmed, non-empty query;
- deterministic `SearchState` transitions (`Idle`, `Searching`, `Ready`, and
  `Error`);
- startup status, structured result text, and diagnostics supplied by the
  composition root.

Actual dictionary lookup is owned by `apps/desktop`, while this crate remains
platform-neutral and renderer-independent. The desktop adapter converts each
`DefinitionDocument` into readable text and displays every diagnostic without
terminating the application.
