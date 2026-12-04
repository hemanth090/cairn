# Security

Rune Notes is local-first. It does not make network requests, does not contain
telemetry, and stores notes as plain Markdown files in a folder you choose.

## Supported versions

Only the latest tagged release receives security fixes. Pre-release builds are
for testing and may change storage or layout details.

## Reporting

Please do not open a public issue for a vulnerability. Report it privately to
the maintainers through GitHub Security Advisories. Include the affected
version, reproduction steps, and impact. We will acknowledge reports within a
reasonable time and coordinate a fix.

## Threat model

- Notes are plaintext on disk. Protect the vault with filesystem permissions and
  your normal disk encryption.
- The app reads and writes only inside the configured vault and its own config
  directory, except for explicit user actions such as revealing the vault in the
  file manager or opening an external link.
- Wikilinks and Markdown links are local references unless they begin with
  `http://` or `https://`; external links are opened only after an explicit user
  action.
- Deleting a note moves it to `<vault>/.trash`; it is not securely erased.
- Crash logs are written locally under the platform log directory and can
  contain file paths or panic messages. Remove them before sharing a vault copy.
