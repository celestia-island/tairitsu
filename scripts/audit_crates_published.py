#!/usr/bin/env python3
"""Audit a released crates line: every publishable crate is on crates.io and packages.

The package check that used to run on the tag push could not answer that question.
`cargo package` resolves a crate's workspace dependencies against crates.io, so
before the publish it sees either the previous release or nothing: a floor such as
`^0.5.14` was green against the already-published 0.5.25 within a minute of the
`v0.5.26` tag, before anything was uploaded, and a floor only the new release
satisfies (`^0.6.0`) stayed red on `v0.6.0` until the publish landed. Run after
the Publish workflow (`npm-release.yml`), the same commands resolve against the
released line and the audit says whether the family is complete.

The crate set is the Publish workflow's own: a name that starts with the family
prefix, `publish` not `[]`, not under `examples/` (`publish_crates.py` and the
`check-exists` step there select the same set; a test keeps the four equal).

`--registry-only` asks the registry only (the workflow never passes it); a run
of the workflow therefore ends in one of:

Exit codes: 0 — every selected crate of the line is on the registry and packages;
1 — the audit decided and found problems (each one named; when a crate is missing
from the registry, packaging is not attempted and the run is red naming it);
2 — the audit could not decide (no version to audit, no metadata, no publishable
crate, no `cargo`, a registry it could not ask or that answered with anything
but 200 or 404).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

PUBLISHABLE_PREFIX = "tairitsu"
EXCLUDE_PACKAGES: set[str] = set()
API = "https://crates.io/api/v1/crates/{name}/{version}"
USER_AGENT = "tairitsu-ci-audit"
HTTP_TIMEOUT_SECONDS = 20


def workspace_version(root: Path) -> str | None:
    """The root manifest's own line: `[workspace.package].version`, else `[package].version`."""
    data = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))

    workspace = data.get("workspace")
    if isinstance(workspace, dict):
        wp = workspace.get("package")
        if isinstance(wp, dict) and isinstance(wp.get("version"), str):
            return wp["version"]

    pkg = data.get("package")
    if isinstance(pkg, dict) and isinstance(pkg.get("version"), str):
        return pkg["version"]

    return None


def publishable_crates(metadata: dict) -> dict[str, str]:
    """name -> version for every crate the Publish workflow would upload."""
    crates: dict[str, str] = {}

    for pkg in metadata.get("packages", []):
        name = pkg.get("name", "")

        if not name.startswith(PUBLISHABLE_PREFIX) or name in EXCLUDE_PACKAGES:
            continue

        if pkg.get("publish") == []:
            continue

        if "/examples/" in pkg.get("manifest_path", ""):
            continue

        crates[name] = pkg.get("version", "")

    return crates


def cargo_metadata(root: Path) -> dict:
    try:
        result = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--no-deps"],
            cwd=str(root), capture_output=True, text=True,
        )
    except FileNotFoundError:
        print("cannot decide: `cargo` was not found on PATH — the audit needs cargo", file=sys.stderr)
        raise SystemExit(2)

    if result.returncode != 0:
        print(result.stderr, file=sys.stderr)
        raise SystemExit(2)

    try:
        return json.loads(result.stdout)
    except ValueError as exc:  # json.JSONDecodeError is a ValueError
        print(f"cargo metadata printed no JSON document — {exc}", file=sys.stderr)
        raise SystemExit(2)


def crate_is_published(name: str, version: str, urlopen=None) -> bool:
    """Whether crates.io lists `name` at `version`.

    A 404 is the answer "not published". Any other failure — transport error,
    another status — means the registry could not be asked: it is raised, never
    read as either answer.
    """
    request = urllib.request.Request(API.format(name=name, version=version), headers={"User-Agent": USER_AGENT})
    opener = urlopen or urllib.request.urlopen  # resolved per call, so a test can stand in for the transport

    try:
        with opener(request, timeout=HTTP_TIMEOUT_SECONDS) as response:
            if response.status == 200:
                return True
            raise urllib.error.HTTPError(request.full_url, response.status, "unexpected status", {}, None)
    except urllib.error.HTTPError as exc:
        if exc.code == 404:
            return False
        raise


def package_crate(root: Path, name: str) -> list[str]:
    """`cargo package -p <name> --list`, then `--no-verify`: the two commands the old job ran."""
    problems: list[str] = []

    for extra in (["--list"], ["--no-verify"]):
        command = ["cargo", "package", "-p", name, *extra]
        result = subprocess.run(command, cwd=str(root), capture_output=True, text=True)
        # The old job streamed these two commands; the audit echoes what cargo
        # said, so a slow or hung package is visible in the log as it happens
        # per crate, and the hour's budget is not spent in silence.
        sys.stdout.write(result.stdout)
        sys.stderr.write(result.stderr)
        sys.stdout.flush()

        if result.returncode != 0:
            first_error = next(
                (line.strip() for line in result.stderr.splitlines() if line.strip().startswith(("error", "Caused by"))),
                result.stderr.strip().splitlines()[0] if result.stderr.strip() else "no output",
            )
            problems.append(f"{name}: `{' '.join(command)}` exited {result.returncode} — {first_error}")

    return problems


class AuditResult:
    """What the audit looked at and what it found.

    `subset` is true when `--crates` narrowed the audit: the success line then
    says how many publishable crates were not looked at. The workflow never
    passes `--crates`; on its lanes a green run is the whole line.
    """

    def __init__(self, line: str, crates: list[str], problems: list[str], publishable: int | None = None) -> None:
        self.line = line
        self.crates = crates
        self.problems = problems
        self.publishable = publishable if publishable is not None else len(crates)
        self.subset = len(crates) < self.publishable


def audit(
    root: Path,
    version: str | None,
    crates: list[str] | None = None,
    registry_only: bool = False,
    metadata: dict | None = None,
    urlopen=None,
    packer=package_crate,
) -> AuditResult:
    """Audit the released line `version` (the workspace's own when unset).

    Every problem names its crate; an empty `problems` list means the line is
    complete. Exits with 2 when nothing can be decided.
    """
    root = Path(root)
    # The line is read before cargo is asked, so a root manifest that cannot be
    # read is reported as exactly that — not as cargo's complaint about it.
    want = (version or "").removeprefix("v").strip() or workspace_version(root)

    if not want:
        print("no version to audit: pass --version, or declare [workspace.package].version", file=sys.stderr)
        raise SystemExit(2)

    have = publishable_crates(metadata if metadata is not None else cargo_metadata(root))

    if not have:
        # Zero publishable crates is never "nothing to audit": the rule above
        # drifted, or the checkout is not a workspace.
        print("no publishable crate resolved — refusing to read that as a pass", file=sys.stderr)
        raise SystemExit(2)

    selected = sorted(have) if not crates else list(dict.fromkeys(crates))
    unknown = [f"{name}: not a publishable crate of this workspace" for name in selected if name not in have]
    known = [name for name in selected if name in have]

    problems: list[str] = []

    if not registry_only:
        for name in known:
            if have[name] != want:
                problems.append(f"{name}: the workspace declares {have[name]}, the audited line is {want}")

    opener = urlopen or urllib.request.urlopen

    for name in known:
        if not crate_is_published(name, want, opener):
            problems.append(f"{name} {want}: not on crates.io")

    # Packaging resolves against the registry: with a crate of the line
    # missing, every dependent fails for that same reason and says nothing new.
    if not registry_only and not problems:
        for name in known:
            problems.extend(packer(root, name))

    return AuditResult(want, known, problems + unknown, len(have))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("root", nargs="?", default=".", help="workspace root to audit (default: the current directory)")
    parser.add_argument("--version", help="the released line (a leading v is dropped); default: the workspace version")
    parser.add_argument("--crates", help="audit only these crates, space-separated (default: every publishable crate)")
    parser.add_argument("--registry-only", action="store_true", help="only ask crates.io; do not compare with the workspace or package")
    args = parser.parse_args(argv)

    try:
        result = audit(Path(args.root), args.version, args.crates.split() if args.crates else None, args.registry_only)
    except SystemExit as exc:
        return exc.code if isinstance(exc.code, int) else 2
    except (urllib.error.URLError, OSError) as exc:
        print(f"cannot decide: crates.io could not be asked — {exc}", file=sys.stderr)
        return 2
    except ValueError as exc:  # a manifest that is not UTF-8 or not TOML
        print(f"cannot decide: the root manifest could not be read — {exc}", file=sys.stderr)
        return 2

    if result.problems:
        print(f"{len(result.problems)} problem(s) with the released line {result.line}:")
        for problem in result.problems:
            print(f"  - {problem}")
        return 1

    audited = len(result.crates)
    what = "are on crates.io" if args.registry_only else "are on crates.io and package"
    subset = f" — the requested subset; {result.publishable - audited} publishable crate(s) not audited" if result.subset else ""
    print(f"all {audited} audited crate(s) of line {result.line} {what}{subset}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
