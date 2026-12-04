# Cairn

[![CI](https://github.com/hemanth090/cairn/actions/workflows/ci.yml/badge.svg)](https://github.com/hemanth090/cairn/actions/workflows/ci.yml)

A local-first Markdown workspace with a spatial canvas, built in Rust on the
[Rune](https://github.com/anomalyco/rune) UI framework.

Notes are plain `.md` files in a folder you own. The app adds a fast source
editor, a rendered preview, `[[wikilinks]]`, and a draggable 2D canvas. There is
no account, no sync service, no telemetry, and no network access.

![Rendered preview](docs/preview.png)

![Spatial canvas](docs/canvas.png)

## Install

Download the latest release from the repository's Releases page, or build from
source. Release archives include a `SHA256SUMS.txt` file.

Requirements for source builds:

- Rust **1.99.1** (`rust-toolchain.toml` selects it)
- macOS 13+ with Xcode command line tools
- Linux: `libxkbcommon-dev`, `libwayland-dev`, and a Vulkan driver
- Windows: the MSVC Rust toolchain and Visual Studio C++ build tools

```sh
cargo build --release
./target/release/cairn
```

The first build fetches the pinned Rune revision and its patched text/graphics
dependencies. Rune is pre-release; `Cargo.toml`, `Cargo.lock`, and every
`[patch.crates-io]` entry must stay on the same revision.

Check the build without opening a window:

```sh
./target/release/cairn --version
```

### macOS app bundle

```sh
./scripts/package-macos.sh
```

This produces an unsigned `dist/Cairn.app` and `dist/Cairn-<version>-macos.zip`.
Source builds are not notarized; right-click → Open on first launch if Gatekeeper
asks. The bundled build targets macOS 13+ on Apple silicon.

## Vault

Default vault: `~/Documents/Cairn`.

Choose another with either:

```sh
CAIRN_VAULT="$HOME/Notes" cargo run --release
cargo run --release -- --vault "$HOME/Notes"
```

You can also switch vaults from the command palette (`Cmd/Ctrl K` → **Switch
vault…**). The choice is persisted in the platform config directory. The first
launch creates `inbox.md`, `keyboard-shortcuts.md`, and `.canvas.json`. Existing
folders can be opened with **Switch vault…** or `--vault`; the app does not move
or upload them.

### Data and privacy

- Notes are plaintext Markdown. Protect the folder with OS permissions and disk
  encryption; the app does not encrypt notes.
- Spatial state is a human-readable `.canvas.json` sidecar in the vault.
- Writes go through a temp file, `fsync`, and atomic rename. Edits are debounced
  for 300 ms and flushed on close/quit.
- Deletion moves files into `<vault>/.trash` so they can be recovered.
- The recursive watcher ignores hidden folders and symlinked directories.
- The app makes no network requests. External links open only after a click.
- GUI crashes append a local backtrace to the platform log directory
  (`crash.log`); nothing is uploaded.

## Features

- **Writer + canvas.** `Cmd/Ctrl E` switches between a focused Markdown editor
  and an infinite 2D canvas.
- **Source and rendered views.** Edit raw Markdown with live syntax styling, or
  switch the writer to Preview (`Cmd/Ctrl Shift P`) with clickable tasks and
  wikilinks.
- **Plain-text vault.** Notes are atomically written `.md` files; spatial data is
  a separate sidecar.
- **Wikilinks.** Type `[[` to search notes or create a linked note. Links resolve
  by title or filename and draw as connections on the canvas.
- **Clickable tasks.** GFM task markers toggle from the editor and from rendered
  preview.
- **Spatial cards.** Drag headers, resize from the corner, hold `Shift` to snap
  to 16 points, pin, collapse, double-click to edit inline, or focus into the
  writer.
- **Camera.** Middle-drag, `Space` + drag, or trackpad pan; `Cmd/Ctrl` + scroll
  or pinch zooms around the pointer; fit all or reset to 100%.
- **Command palette.** Search notes or create a daily note, switch vaults,
  toggle the theme/sidebar/mode, export to clipboard, open the vault or trash,
  and view About.
- **Autosave and watcher.** Debounced atomic saves, a recursive file watcher, and
  an incremental full-text index.
- **Theme.** Rune's OpenCode tokens, light and dark, with Inter and IBM Plex Mono.

## Shortcuts

| Action | Shortcut |
|---|---|
| New note | `Cmd/Ctrl N` |
| Command palette | `Cmd/Ctrl K` |
| Toggle Write / Canvas | `Cmd/Ctrl E` |
| Toggle sidebar | `Cmd/Ctrl \` |
| Focus search | `Cmd/Ctrl F` or `/` |
| Save now | `Cmd/Ctrl S` |
| Toggle rendered preview | `Cmd/Ctrl Shift P` |
| Canvas: fit all | `Cmd/Ctrl 1` |
| Canvas: reset 100% | `Cmd/Ctrl 0` |
| Canvas: zoom in / out | `Cmd/Ctrl +` / `Cmd/Ctrl -` |
| Close popup, editor or selection | `Esc` |
| Canvas pan | Middle drag, `Space` + left drag, trackpad scroll |
| Canvas card snap | `Shift` while dragging |

Shortcut labels follow the platform: `⌘` on macOS, `Ctrl` elsewhere.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Headless visual checks use the real Rune renderer:

```sh
RUNE_DIRS_ROOT=/tmp/cairn-config \
CAIRN_VAULT=/tmp/cairn-qa \
  cargo run -- --scene inbox --snap /tmp/inbox.png --size 1280x820 --settle
```

Use `RUNE_DIRS_ROOT` for any isolated test so the real config and logs stay
untouched.

Scenes: `inbox`, `preview`, `canvas`, `palette`, `light`, `dark`, `about`, `vault`.

## Project layout

```
src/main.rs          Rune AppSpec / App setup
src/workspace.rs     Shell, views, dialogs, actions, key routing
src/editor.rs        TextEdit + Markdown paint
src/markdown.rs      Markdown scanner and wikilinks
src/canvas.rs        Camera, cards, connections, minimap
src/palette.rs       Command palette and fuzzy ranking
src/storage/         Vault, atomic writes, watcher, search index
src/model.rs         Data types and persisted config
src/shortcuts.rs     Platform shortcut labels
packaging/           macOS Info.plist, icon source, app icon
scripts/             Packaging, icon and license-generation helpers
licenses/            Rune and bundled font license texts
ARCHITECTURE.md      Rune primitives, data formats, performance invariants
```

## Status and limitations

- Rune is pre-release; this app pins one known-good revision.
- macOS is the primary tested platform and the release workflow builds an Apple
  silicon app bundle. The code has no macOS-only application logic; Linux and
  Windows source builds are possible but are not packaged or covered by CI yet.
- No sync, encryption, plugins, or WYSIWYG editor. Preview mode is rendered
  read-only except for task toggles.
- Open source under MIT. Contributions are welcome.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Security reports go through
[SECURITY.md](SECURITY.md). This project follows the
[Code of Conduct](CODE_OF_CONDUCT.md).

## License

MIT © Cairn contributors. See [LICENSE](LICENSE).

Rune, the bundled Inter and IBM Plex Mono fonts, and transitive dependencies
carry their own licenses. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
