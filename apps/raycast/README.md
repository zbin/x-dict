# x-dict for Tinycast and Raycast

The **Def** command previews local dictionary entries in the launcher. Choose a dictionary from the search bar menu, or use **全部词典** to compare results. The menu lists the dictionaries loaded by `x-dict-daemon` and remembers your choice.

## Tinycast

Install x-dict on the Mac so its CLI and background service are available. Build from this directory.

```bash
pnpm install --frozen-lockfile
pnpm check
pnpm build
```

In Tinycast, open **Settings → Extensions → Install → Add from Folder** and pick `apps/raycast/dist`. Set the **Def** command's alias to `def` on its row in Extensions settings.

Type `def` in the launcher, press Tab to focus the word field, then type `close` and press Return. You can also open **Def** first and type in its search box. The highlighted dictionary's definition appears beside the results.

[Install prebuilt extensions](https://tinycast.dev/docs/extensions/installing/) · [Set an alias](https://tinycast.dev/docs/launcher/aliases/)

## Raycast

Run `pnpm dev` from this directory while Raycast is running. Set **Def** to the alias `def` in Raycast Settings → Shortcuts.

The extension uses `~/.local/bin/x-dict` by default. Set **x-dict CLI Path** in the extension preferences if your executable lives elsewhere.
