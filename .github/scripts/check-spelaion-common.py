#!/usr/bin/env python3
"""Checks that the code taken from spelaion-common is that of one of its versions (ADR-043).

`cargo deny` allows the repository by tag, but passes a `rev` too, and a tag whose commit in
Cargo.lock is not the one it names. This fails unless every entry of spelaion-common in
Cargo.lock names one same tag, its commit is the one that tag names in the repository, that
commit is on its `main`, no `[patch]` replaces it, and no Cargo configuration of the repository
has `paths` or `[source]`, which put a folder in its place and leave Cargo.lock as it was.

Needs git, the network and Python 3.11, and no login. Run it from anywhere in the repository.
"""

import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

REPOSITORY = "https://github.com/spelaion-dev/spelaion-common"
SOURCE = re.compile(re.escape(f"git+{REPOSITORY}?tag=") + r"(v\d+\.\d+\.\d+)#([0-9a-f]{40})")
ROOT = Path(__file__).resolve().parents[2]


def git(*arguments: str) -> str:
    return subprocess.run(
        ["git", *arguments], check=True, stdout=subprocess.PIPE, text=True, timeout=120
    ).stdout


def locked(problems: list[str]) -> set[tuple[str, str]]:
    """The tags and commits Cargo.lock names. A crate that a `[patch]` replaced has another
    source, or none when it is a folder, so the shared crates are looked for by name too."""
    versions = set()
    for package in tomllib.loads((ROOT / "Cargo.lock").read_text("utf-8"))["package"]:
        source = package.get("source", "")
        shared = package["name"].startswith("spelaion-") or "spelaion-common" in source.lower()
        if not shared:
            continue
        if version := SOURCE.fullmatch(source):
            versions.add((version[1], version[2]))
        else:
            problems.append(
                f"{package['name']} in Cargo.lock comes from {source or 'a folder'}, "
                f"not from a version tag of {REPOSITORY}"
            )
    if not versions and not problems:
        problems.append("Cargo.lock has no crate of spelaion-common")
    if len(versions) > 1:
        names = ", ".join(f"{tag} at {commit}" for tag, commit in sorted(versions))
        problems.append(f"Cargo.lock takes more than one version of spelaion-common: {names}")
    return versions


def configurations() -> list[Path]:
    """The Cargo configurations of the repository. Cargo reads those of the folder it runs in and
    of every folder above, with or without `.toml`: here, any folder that has a file git tracks.
    Looked for on disk and in any case, for a `.cargo` that is a link, and for Windows."""
    tracked = git("-C", str(ROOT), "ls-files", "-z").split("\0")
    folders = {folder for name in tracked if name for folder in Path(name).parents}
    return sorted(
        file
        for folder in folders
        if (ROOT / folder).is_dir()
        for cargo in (ROOT / folder).iterdir()
        if cargo.name.lower() == ".cargo" and cargo.is_dir()
        for file in cargo.iterdir()
        if file.name.lower() in ("config", "config.toml")
    )


def replaced(problems: list[str]) -> None:
    """What makes Cargo build other code than the one Cargo.lock names: a `[patch]`, in the
    workspace's Cargo.toml or in a configuration, and a configuration's `paths` and `[source]`,
    which leave Cargo.lock as it was. What those two replace is not in the configuration alone,
    so none is allowed; nor is `include`, which reads any of them from a file of any name."""
    for file in [ROOT / "Cargo.toml", *configurations()]:
        name = file.relative_to(ROOT).as_posix()
        table = tomllib.loads(file.read_text("utf-8"))
        for source, crates in table.get("patch", {}).items():
            for key, crate in crates.items():
                package = crate.get("package", key) if isinstance(crate, dict) else key
                if "spelaion-common" in source.lower() or package.startswith("spelaion-"):
                    problems.append(f"[patch] in {name} replaces {package} of {source}")
        if file.name == "Cargo.toml":
            continue
        for key in ("paths", "source", "include"):
            if key in table:
                problems.append(f"{name} has `{key}`, which can replace a crate of spelaion-common")


def published(versions: set[tuple[str, str]], problems: list[str]) -> None:
    """Asks the repository itself which commit each tag names, and what its `main` has."""
    with tempfile.TemporaryDirectory() as folder:
        git("init", "--quiet", "--bare", folder)
        here = ("-C", folder)
        # Only the commits: no file is needed.
        git(*here, "fetch", "--quiet", "--filter=tree:0", REPOSITORY,
            "+refs/heads/main:refs/heads/main", "+refs/tags/*:refs/tags/*")
        on_main = set(git(*here, "rev-list", "refs/heads/main").split())
        tags = dict(
            line.split()
            for line in git(*here, "for-each-ref", "refs/tags", "--format",
                            "%(refname:strip=2) %(if)%(*objectname)%(then)%(*objectname)"
                            "%(else)%(objectname)%(end)").splitlines()
        )
    for tag, commit in sorted(versions):
        if tag not in tags:
            problems.append(f"spelaion-common has no tag {tag}")
        elif tags[tag] != commit:
            problems.append(f"Cargo.lock has {tag} at {commit}, but the tag names {tags[tag]}")
        if commit not in on_main:
            problems.append(f"{commit}, which Cargo.lock has for {tag}, is not on spelaion-common's main")


def main() -> int:
    problems: list[str] = []
    versions = locked(problems)
    replaced(problems)
    if versions:
        published(versions, problems)
    for problem in problems:
        print(f"::error title=spelaion-common::{problem}")
    if not problems:
        ((tag, commit),) = versions
        print(f"spelaion-common is {tag}, commit {commit}, on its main.")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
