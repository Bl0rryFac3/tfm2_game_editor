# Building Game Editor v1.2

Use the official Stable SDK that comes with Teamfight Manager 2 v0.8.0 (ABI 13). Place its unmodified crate at `../sdk/mod-api-stable` relative to the repository root. The SDK, game files and saves are supplied separately.

## Tests

Run these from the directory containing `Cargo.toml`. The second command runs the three benchmarks separately.

```sh
cargo test --locked
cargo test --locked --lib -- --ignored --test-threads=1
```

## Windows x64 release

The release was built on Linux x86_64 with Rust 1.100.1, the Windows GNU target, the POSIX MinGW-w64 linker, Python 3 and the checked-in lockfile. Install `x86_64-w64-mingw32-gcc-posix` and make sure it is on your path.

```sh
rustup target add x86_64-pc-windows-gnu
cargo fetch --locked --target x86_64-pc-windows-gnu
python3 tools/build_windows.py --verify
```

The script builds offline. It uses a temporary Cargo workspace, strips symbols and omits linker timestamps. With `--verify`, it checks the SDK inventory and compares the two binaries with `docs/Windows-files.csv`. Changes to the source, compiler or linker can change the hashes. Omit the flag for a modified build.

Copy `game_editor.dll` and `game_editor_performance.exe` from `target/x86_64-pc-windows-gnu/release/` into `mods/game_editor/` alongside `mod.mod_info`, `font/` and `text/`. The CSV lists all six files relative to that directory. Keep the third-party notices with the package.

Use a separate career for testing. Check the changes in the game, undo them, and reload a test save before using a new build with an existing career.
