# Build Game Editor

Use the official Stable SDK supplied with Teamfight Manager 2 v0.8.0 (ABI level 13) and a current stable Rust toolchain. Put the unmodified `mod-api-stable` crate at `../sdk/mod-api-stable` relative to the directory containing Game Editor's `Cargo.toml`.

```sh
cargo test --locked
cargo build --locked --release
```

On Windows, the build produces `game_editor.dll` and `game_editor_performance.exe` under `target/release`. Copy both into `mods/game_editor` alongside `mod.mod_info`, `font/`, and `text/`.

For a cross-build with LLVM-MinGW, configure the Windows GNU LLVM linker and build with `cargo build --locked --release --target x86_64-pc-windows-gnullvm`. The artifacts appear under `target/x86_64-pc-windows-gnullvm/release`.
