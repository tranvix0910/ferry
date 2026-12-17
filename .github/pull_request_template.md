## What

Closes #

## How I tested

- [ ] `cargo fmt`, `cargo clippy -D warnings`, `cargo test`
- [ ] Ran it on macOS / Windows (say which)

## Security checklist

- [ ] No new shell string building; new command-line values go through `validate`
- [ ] No tokens or credentials logged or stored
