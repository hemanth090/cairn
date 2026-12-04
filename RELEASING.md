# Releasing

Rune Notes ships from GitHub Releases. The workflow in
`.github/workflows/release.yml` builds, packages, checksums, and attaches the
macOS artifact when a `v*` tag is pushed.

## Checklist

1. Update `version` in `Cargo.toml` and `CHANGELOG.md`.
2. Run the full gate:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test --locked
   ./scripts/package-macos.sh
   ```

3. Launch `dist/Rune Notes.app` once and open a temporary vault.
4. Commit, tag, and push:

   ```sh
   git tag v0.1.0
   git push origin main --tags
   ```

5. Confirm the Release workflow attached the zip and `SHA256SUMS.txt`.
6. Download the artifact on a clean Mac and verify Gatekeeper behavior.

## Versioning

Use semantic versioning. While Rune is pre-release, minor versions may change
layout or storage details; keep the `.canvas.json` version field and document
migrations.
