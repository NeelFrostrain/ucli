# Security Policy

## Supported Versions

Security fixes are applied to the latest release on the `main` branch.

| Version | Supported          |
| ------- | ------------------ |
| 0.2.x   | :white_check_mark: |
| < 0.2.0 | :x:                |

## Security Design Notes

- `extraArgs` in launch profiles is validated to reject shell metacharacters (`;`, `&`, `|`, `` ` ``, `$`, `(`, `)`), path traversal (`..`), and `-exec` / `-system` prefixes.
- `ucli fab check` inspects `.zip` archives read-only via `zip::ZipArchive` without extracting entries to disk and flags path traversal (`..`), leading slashes, and encrypted entries.
- `ucli update` uses TLS (`ureq` with `rustls`) for GitHub Releases queries and downloads.

## Reporting a Vulnerability

Please do **not** open a public GitHub issue for security vulnerabilities. Instead, report them privately to the repository maintainer via GitHub Security Advisories ("Report a vulnerability" on the repository's Security tab).

Include steps to reproduce, affected version, and any relevant logs or proof-of-concept inputs.
