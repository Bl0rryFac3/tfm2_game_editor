"""Build the two Windows components and optionally match the published release."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import sys

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-gnu"
FILES = ("game_editor.dll", "game_editor_performance.exe")
FLAGS = ("-Dwarnings", "-Cstrip=symbols", "-Clink-arg=-Wl,--no-insert-timestamp")


SDK_MANIFEST_SHA256 = "cd3ea937aa6238bb1b2ed4db458555dc12a9e0fb883b9cd290c40b0df82b4671"


def sdk_fingerprint(crate):
    """Match the sorted sha256sum inventory of the official Stable SDK."""
    inventory = hashlib.sha256()
    for p in sorted(crate.rglob("*"), key=lambda f: f.relative_to(crate).as_posix()):
        if p.is_symlink():
            raise ValueError("A staged SDK entry is a symlink")
        if p.is_file():
            line = hashlib.sha256(p.read_bytes()).hexdigest() + "  ./" + p.relative_to(crate).as_posix()
            inventory.update((line + chr(10)).encode("utf-8"))
    return inventory.hexdigest()


def stage(root, sdk, dest, verify):
    """Compile members by relative names, regardless of the source or SDK location."""
    member = dest / "editor"
    crate = dest / "sdk" / "mod-api-stable"
    manifest = (root / "Cargo.toml").read_text(encoding="utf-8")
    package, marker, profile = manifest.partition("[profile.release]")
    if not marker or "[workspace]" in manifest or any(
            line.startswith("[") for line in profile.splitlines()):
        raise ValueError("Review build staging after a change to Cargo.toml sections")
    # Only the release profile moves to the workspace root. Leave all paths,
    # package metadata, source files and the checked-in lock file intact.
    workspace = '[workspace]\nmembers = ["editor", "sdk/mod-api-stable"]\nresolver = "2"\n\n'
    (dest / "Cargo.toml").write_text(workspace + marker + profile, encoding="utf-8")
    shutil.copyfile(root / "Cargo.lock", dest / "Cargo.lock")
    shutil.copytree(root / "src", member / "src")
    (member / "Cargo.toml").write_text(package, encoding="utf-8")
    shutil.copytree(sdk / "mod-api-stable", crate, symlinks=True,
                    ignore=shutil.ignore_patterns(".git", "target"))
    actual = sdk_fingerprint(crate)
    if verify and actual != SDK_MANIFEST_SHA256:
        raise ValueError("Stable SDK inventory mismatch. Check the unmodified game SDK.")
    return actual


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", action="store_true",
                        help="Require both SHA-256 hashes in docs/Windows-files.csv")
    args = parser.parse_args()
    env = os.environ.copy()
    env.pop("RUSTFLAGS", None)
    cache = Path(env.get("CARGO_HOME", Path.home() / ".cargo")).resolve()
    sdk = (ROOT.parent / "sdk").resolve()
    mappings = (f"--remap-path-prefix={cache}=/cargo",)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(FLAGS + mappings)
    env["CARGO_INCREMENTAL"] = "0"
    env.setdefault("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
                   "x86_64-w64-mingw32-gcc-posix")
    target_dir = Path(env.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    expected = {}
    if args.verify:
        with (ROOT / "docs/Windows-files.csv").open(newline="", encoding="utf-8") as f:
            rows = list(csv.DictReader(f))
        for name in FILES:
            matches = [r["SHA256"] for r in rows if r["File"] == name]
            if len(matches) != 1:
                sys.exit(f"Expected a single reference hash for {name}")
            expected[name] = matches[0]
    target_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="editor-build-", dir=target_dir) as work:
        print("Stable SDK inventory", stage(ROOT, sdk, Path(work), args.verify), flush=True)
        subprocess.run(["cargo", "build", "-p", "game_editor", "--release",
                        "--locked", "--offline", "--target", TARGET,
                        "--target-dir", str(target_dir), "--lib", "--bin",
                        "game_editor_performance"], cwd=work, env=env, check=True)
    failed = []
    for name in FILES:
        binary = target_dir / TARGET / "release" / name
        digest = hashlib.sha256(binary.read_bytes()).hexdigest()
        print(f"{digest}  {name}  {binary.stat().st_size} bytes")
        if args.verify and digest != expected[name]:
            failed.append(name)
    if failed:
        sys.exit("SHA-256 mismatch for " + ", ".join(failed))
    if args.verify:
        print("Both binaries match the release.")


if __name__ == "__main__":
    main()
