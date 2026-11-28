# Temari

Temari is a file organizer under redesign. The product model is being rebuilt from scratch; this workspace contains only an initial Rust scaffold. The `temari` binary currently exposes help and version information.

## Development

With Rust 1.88 or later, run:

```sh
cargo run --locked -p temari-cli -- --help
cargo test --locked --workspace
```

On Nix, `nix develop` provides Cargo, Clippy, Rust, and rustfmt.

The previous implementation and its tests are available in Git at `2d1367e`.
