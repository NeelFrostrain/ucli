# Contributing to ucli

Thank you for your interest in contributing to `ucli`!

## Development Setup

1. Install a recent stable Rust toolchain (`rustc` / `cargo`).
2. Clone the repository and run the test suite:
   ```powershell
   cargo test
   ```

## Before Submitting a Pull Request

Please make sure all checks pass cleanly with zero warnings:

```powershell
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Guidelines

- Keep platform-specific logic (Windows Registry, `.bat` invocation, etc.) isolated behind clean module boundaries so macOS and Linux support can evolve cleanly.
- Never mutate a user's `.uproject` or `.uplugin` in place during builds; use isolated staging directories.
- Add unit tests for new argument builders, config parsing, or validation rules.
- Update `--help` examples and `README.md` when adding user-facing commands or flags.
