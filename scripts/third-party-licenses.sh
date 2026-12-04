#!/usr/bin/env bash
# Regenerate THIRD_PARTY_NOTICES.md from Cargo.lock. Requires cargo-about:
#   cargo install cargo-about --locked --features cli
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

cargo about generate about.hbs -o THIRD_PARTY_NOTICES.md

{
  echo
  echo "## Bundled assets"
  echo
  echo "The macOS bundle includes the Inter and IBM Plex Mono typefaces under the"
  echo "SIL Open Font License 1.1. The Rune UI framework is MIT licensed."
  echo
  echo "### Inter"
  echo
  echo '```text'
  cat licenses/INTER-OFL.txt
  echo '```'
  echo
  echo "### IBM Plex Mono"
  echo
  echo '```text'
  cat licenses/IBM-PLEX-MONO-OFL.txt
  echo '```'
  echo
  echo "### Rune"
  echo
  echo '```text'
  cat licenses/RUNE-MIT.txt
  echo '```'
} >> THIRD_PARTY_NOTICES.md

echo "Wrote $ROOT/THIRD_PARTY_NOTICES.md"
