# Contributing

## Rules that keep Ferry safe and consistent

- Shells (Swift, C#) never call AWS or spawn processes. Everything goes through `ferry-core`.
- `ferry-core` and `ferry-cli` are `#![forbid(unsafe_code)]`. `unsafe` lives only in `ferry-platform`, each block with a `// SAFETY:` comment.
- Every value that reaches a command line goes through `ferry_core::validate`. Never `sh -c`, `cmd /c`, or PowerShell `-Command`.
- Never log tokens, session payloads, or full access key IDs.
- Tests, scripts and screenshot runs set `FERRY_DATA_DIR` to a temp dir. Never open the user's real ferry.db from a test.
- The core returns error kinds; each shell owns its English copy (macOS Title Case, Windows sentence case).

## Before opening a PR

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat(core): …`, `fix(macos): …`). Link the issue the PR closes.
