"""Generate Windows RE crate notices from the exact locked Cargo sources."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-pc-windows-msvc"
MIT_EXPRESSIONS = {
    "MIT", "MIT OR Apache-2.0", "Apache-2.0 OR MIT", "Unlicense OR MIT",
    "MIT/Apache-2.0", "0BSD OR MIT OR Apache-2.0", "MIT OR Zlib OR Apache-2.0",
    "(Apache-2.0 OR MIT) AND BSD-3-Clause", "(MIT OR Apache-2.0) AND Unicode-3.0",
}
SUPPLEMENT = {
    "encoding_rs": ("LICENSE-WHATWG", "COPYRIGHT"),
    "unicode-ident": ("LICENSE-UNICODE",),
    "decnumber-sys": ("decnumber/ICU-license.html",),
}

def collect():
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
        "--filter-platform", TARGET,
    ], cwd=ROOT, encoding="utf-8"))
    root = metadata["resolve"]["root"]
    resolved = {n["id"] for n in metadata["resolve"]["nodes"]}
    packages = sorted(
        (p for p in metadata["packages"] if p["id"] in resolved and p["id"] != root),
        key=lambda p: (p["name"].lower(), p["version"]),
    )
    digest = hashlib.sha256((ROOT / "Cargo.lock").read_text(encoding="utf-8").encode("utf-8")).hexdigest()
    out = [
        "CardWirth RE: third-party Rust crate notices",
        f"Cargo.lock SHA-256: {digest}",
        f"Target: {TARGET}",
        "Scope: resolved dependency graph including build-time dependencies.",
        "Cargo.lock line endings are normalized to LF before hashing.",
        "License texts below are reproduced from the locked crate sources.",
        "",
    ]
    for p in packages:
        name, version, expression = p["name"], p["version"], p["license"]
        if not (p["source"] or "").startswith("registry+"):
            raise ValueError(f"Review non-registry package: {name} {version}")
        source = Path(p["manifest_path"]).parent
        if expression in MIT_EXPRESSIONS:
            selected = {
                "(Apache-2.0 OR MIT) AND BSD-3-Clause": "MIT AND BSD-3-Clause",
                "(MIT OR Apache-2.0) AND Unicode-3.0": "MIT AND Unicode-3.0",
            }.get(expression, "MIT")
            choices = ("LICENSE-MIT", "LICENSE-MIT.md", "license-mit", "LICENSE", "LICENSE.txt")
        elif expression in {"Apache-2.0", "ICU", "Zlib"}:
            selected = expression
            choices = (p["license_file"] or "LICENSE",)
        else:
            raise ValueError(f"Review license for {name} {version}: {expression}")
        primary = next((choice for choice in choices if (source / choice).is_file()), None)
        if not primary:
            raise ValueError(f"No license text for {name} {version}")
        required = {
            "(Apache-2.0 OR MIT) AND BSD-3-Clause": "encoding_rs",
            "(MIT OR Apache-2.0) AND Unicode-3.0": "unicode-ident",
            "ICU": "decnumber-sys",
        }.get(expression)
        if required and required != name:
            raise ValueError(f"Review supplemental notices for {name} {version}: {expression}")
        supplemental = sorted(
            p.name for p in source.iterdir()
            if p.is_file() and p.name.upper().startswith(("NOTICE", "COPYRIGHT"))
        )
        files = dict.fromkeys((primary, *SUPPLEMENT.get(name, ()), *supplemental))
        out.extend(("=" * 72, f"{name} {version} | {expression}", f"Selected terms: {selected}", ""))
        if name == "libsqlite3-sys":
            header = (source / "sqlite3/sqlite3.h").read_text(encoding="utf8")
            disclaimer = header.split("*************************************************************************", 1)[0]
            assert "disclaims copyright" in disclaimer
            out.extend(("Bundled SQLite C library: SQLite 3.x, public domain (see https://sqlite.org/copyright.html).",
                        "--- sqlite3/sqlite3.h: copyright disclaimer ---", disclaimer.rstrip(), ""))
        for item in files:
            out.extend((f"--- {item} ---", (source / item).read_text(encoding="utf-8").rstrip("\n"), ""))
    return "\n".join(out).encode("utf-8")

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    path = ROOT / "THIRD-PARTY-NOTICES.txt"
    expected = collect()
    if args.check:
        if path.read_text(encoding="utf-8").encode("utf-8") != expected:
            raise SystemExit("THIRD-PARTY-NOTICES.txt is out of date")
    else:
        path.write_bytes(expected)
