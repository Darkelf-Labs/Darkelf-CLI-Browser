import json
import pathlib
import sys

metadata = json.load(sys.stdin)

lines = [
    "Darkelf CLI 2.0.0 — Rust dependency notices",
    "Generated from the resolved Cargo dependency graph.",
]

for pkg in sorted(
    metadata["packages"],
    key=lambda p: (p["name"], p["version"]),
):
    path = pathlib.Path(pkg["manifest_path"]).parent

    if path == pathlib.Path.cwd():
        continue

    lines += [
        "",
        "=" * 76,
        f"{pkg['name']} {pkg['version']}",
        f"License: {pkg.get('license') or '(see crate license files)'}",
        f"Source: {pkg.get('repository') or pkg.get('source') or 'vendored source'}",
    ]

    files = set()

    for pattern in (
        "LICENSE*",
        "LICENCE*",
        "COPYRIGHT*",
        "NOTICE*",
        "COPYING*",
    ):
        files.update(p for p in path.glob(pattern) if p.is_file())

    if pkg.get("license_file"):
        f = path / pkg["license_file"]
        if f.is_file():
            files.add(f)

    for f in sorted(files):
        lines.extend(["", f.name, f.read_text(encoding="utf-8", errors="replace")])

pathlib.Path("THIRD_PARTY_NOTICES.txt").write_text(
    "\n".join(lines) + "\n",
    encoding="utf-8",
)
