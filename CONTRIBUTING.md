# Contributing

Thanks for helping make Rune Notes better.

## Development

Requirements:

- Rust 1.99+ (the pinned Rune revision requires edition 2024)
- macOS: Xcode command line tools
- Linux: `libxkbcommon-dev`, `libwayland-dev`, and your distro's Vulkan driver

Clone the repository, then:

```sh
cargo test
cargo run
```

The first build fetches the pinned Rune revision and the patched graphics/text
crates. Keep `Cargo.toml`, `Cargo.lock`, and the `[patch.crates-io]` block in
sync when bumping Rune.

## Before opening a pull request

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

If you change the app icon, regenerate the PNG and ICNS:

```sh
./scripts/render-appicon.sh
```

If you change a dependency, regenerate the license report:

```sh
cargo install cargo-about --locked --features cli
./scripts/third-party-licenses.sh
```

Also render a headless check when changing UI:

```sh
RUNE_NOTES_VAULT=/tmp/rune-notes-qa \
  cargo run -- --scene inbox --snap /tmp/inbox.png --size 1280x820 --settle
```

## Design constraints

- Use Rune's public `El`, `Cx`, `Tx`, `TextEdit`, `Shape`/`canvas` APIs and
  `rune-kit` primitives. Do not invent a second UI layer.
- Read semantic colors, type, radii, and motion from `rune-theme-opencode::kit`.
- Preserve plain Markdown on disk. Spatial state belongs in `.canvas.json`.
- Every write must go through the atomic writer.
- No network, telemetry, fake placeholder content, or stubbed handlers.
- Keep the editor keyboard-first and the layout dense; no decorative gradients.

## Reporting bugs

Include the app version, OS, Rune revision, vault layout (names only), steps to
reproduce, and a headless snapshot or element-tree dump when possible.
