# Contributing

Thank you for helping. Questions and ideas are welcome in
[issues](https://github.com/bbonsen/Numera/issues) and on the
[Numera Discord](https://discord.gg/GsVyBTpZK). Report security problems privately, as
described in [SECURITY.md](SECURITY.md).

## Building

- Rust (stable) from <https://rustup.rs>, and Node.js for the desktop app and KaTeX.
- `npm ci` and `npm run vendor` once: this copies KaTeX into `ui/vendor`. The command-line tool
  builds without it, but then `numera web` and exported pages load KaTeX from a CDN.
- `cargo build --release` builds the command-line tool, `target/release/numera`.
- `npm run build` builds the desktop app; `npm run dev` runs it while you work.
- `numera web` opens the same app in your browser; `--ui ui` serves the `ui/` folder from disk,
  so changes show after a reload.

More in [NOTES.md](NOTES.md#build) and the design in [ARCHITECTURE.md](ARCHITECTURE.md).

## Before you open a pull request

CI runs these; please run them first:

```bash
cargo test --workspace --exclude numera-app
```

```bash
cargo clippy --workspace --exclude numera-app --all-targets -- -D warnings
```

```bash
node --test "ui/tests/*.test.mjs"
```

- Add a test for every fix and every new function (`cargo test -p <crate> <name>` runs one).
- The code is not formatted with rustfmt; follow the style of the file you change.
- New dependencies (crates or npm packages) need a good reason; say it in the pull request.
- Keep `Cargo.lock` in the pull request when it changes: CI builds with `--locked`.
- Write documentation and messages in plain, clear English.

## Licence

By contributing you agree that your work is licensed under the project's licence,
Apache-2.0 OR MIT, as described in [README.md](README.md#licence).
