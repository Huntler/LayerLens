"""Prints the licences of all crates that end up in the binary: python3 third_party.py Cargo.toml TRIPLE..."""
import json
import subprocess
import sys
from pathlib import Path

NAMES = ("license", "licence", "copying", "notice", "copyright", "unlicense")


def crates(manifest, triple):
    """The packages `layerlens` links on this platform, without build and test dependencies."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", manifest, "--filter-platform", triple]
    data = json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    todo = [p["id"] for p in data["packages"] if p["name"] == "layerlens"]
    seen = set()
    while todo:
        one = todo.pop()
        if one in seen:
            continue
        seen.add(one)
        todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    # Those with a source come from crates.io; ours have none.
    return {(p["name"], p["version"]): p for p in map(packages.get, seen) if p["source"]}


def main():
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    found = {}
    for triple in sys.argv[2:]:
        found.update(crates(sys.argv[1], triple))
    if not found:
        sys.exit("no crates found")
    print(f"LayerLens contains these {len(found)} Rust crates. Crates with the same text are listed together.\n")
    texts = {}
    for (name, version), p in sorted(found.items()):
        print(f"{name} {version}: {p['license'] or 'see its text'} {p['repository'] or ''}".rstrip())
        for f in sorted(Path(p["manifest_path"]).parent.iterdir()):
            if f.is_file() and f.name.lower().startswith(NAMES):
                texts.setdefault(f.read_text(encoding="utf-8", errors="replace").strip(), []).append(f"{name} {version}")
    for text, users in texts.items():
        print("\n" + "=" * 100 + "\n" + ", ".join(dict.fromkeys(users)) + "\n" + "-" * 100 + "\n" + text)


main()
