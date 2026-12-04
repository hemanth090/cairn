# Changelog

## 0.1.0 (2026-12-04)

- Project identity is Cairn. The binary, bundle, config directory, and default vault use the new name.
- Plain-text Markdown vault with starter notes and atomic, debounced saves.
- Source editor with live Markdown styling, clickable tasks, and `[[wikilink]]` autocomplete.
- Rendered Preview mode and a persisted Source/Preview switch.
- Infinite spatial canvas with pan/zoom, draggable/resizable cards, pin/collapse,
  inline card editing, wikilink connections, minimap, fit, arrange, and HUD.
- Command palette for note search and workspace actions.
- Light and dark themes using Rune's OpenCode design tokens.
- Recursive file watcher, incremental search index, vault switching, About dialog.
- Local recoverable deletion via `<vault>/.trash`, with unique names.
- New note-and-canvas application icon, with a reproducible Swift renderer.
- Symlink-safe vault scans and corrupt-config backups.
- macOS app bundle with icon, checksummed release artifacts, and GitHub Actions
  CI/release workflows.
- `--version`, local crash logs, and generated third-party license notices.
- macOS/Linux/Windows source build; ARM macOS app bundle is published.
