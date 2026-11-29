#!/usr/bin/env python3
"""Tests for the shell steps of `crates-release.yml`.

The `verify-version` job decides which version `package-check` audits, and that
decision depends on the event: a tag names its line, a hand-started run passes
its input through, and a `Publish` run that was started by hand on a branch
names the branch — there the tree's own line is the one to audit. `SHAPES` is
every event the workflow has, one row each; the two `run:` blocks are read from
the workflow file, the `${{ … }}` expressions are substituted the way the runner
does, and the blocks run against this repository's own root manifest.

The crate rule exists in three places — `publish_crates.py`, the `PACKAGES`
list in `npm-release.yml`, and the audit script — and one test keeps them equal.

Run with: pytest scripts/test_crates_release_workflow.py -v
"""

from __future__ import annotations

import re
import subprocess
import sys
import tempfile
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github" / "workflows" / "crates-release.yml"
PUBLISH_WORKFLOW = ROOT / ".github" / "workflows" / "npm-release.yml"
SHELL_ENV = {"PATH": "/usr/bin:/bin"}

_ROOT_VERSION = next(
    line.split('"')[1] for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines() if line.startswith("version")
)

# event, REQUESTED as the job's env computes it, the version the job must resolve, compare exit code
SHAPES = [
    # A tag names its line; the `v` goes.
    ("push", "v" + _ROOT_VERSION, _ROOT_VERSION, 0),
    # A tag that is not the line is refused: the tag wins over the manifest.
    ("push", "v0.0.1", "0.0.1", 1),
    # A hand-started run passes its input through, with or without the `v`.
    ("workflow_dispatch", _ROOT_VERSION, _ROOT_VERSION, 0),
    ("workflow_dispatch", "v" + _ROOT_VERSION, _ROOT_VERSION, 0),
    # … and another line is refused by the comparison.
    ("workflow_dispatch", "0.0.1", "0.0.1", 1),
    # Publish started by the tag: `head_branch` is the tag.
    ("workflow_run", "v" + _ROOT_VERSION, _ROOT_VERSION, 0),
    # Publish for an older tag than this checkout: the tag is kept, not re-pointed.
    ("workflow_run", "v0.0.1", "0.0.1", 1),
    # Publish started by hand on a branch: `head_branch` is the branch, not a
    # version — the tree's own line is what gets audited.
    ("workflow_run", "master", _ROOT_VERSION, 0),
]
SHAPE_IDS = [
    "tag-push",
    "tag-not-the-line",
    "hand-started",
    "hand-started-with-v",
    "hand-started-other-line",
    "publish-by-the-tag",
    "publish-older-tag",
    "publish-on-a-branch",
]


def _jobs() -> dict:
    doc = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
    return doc["jobs"]


def _step(job: str, name_prefix: str) -> dict:
    return next(s for s in _jobs()[job]["steps"] if s.get("name", "").startswith(name_prefix))


def _triggers() -> dict:
    doc = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
    on = doc.get(True) if True in doc else doc.get("on")
    return on if isinstance(on, dict) else {}


def _resolve(event: str, requested: str) -> str:
    """Run the job's first `run:` block for `event` with `REQUESTED=requested`; return the resolved version."""
    run = _step("verify-version", "Resolve")["run"].replace("${{ github.event_name }}", event)
    with tempfile.NamedTemporaryFile("r", suffix=".out") as out:
        proc = subprocess.run(
            ["bash", "-euo", "pipefail", "-c", run], cwd=ROOT,
            env={**SHELL_ENV, "REQUESTED": requested, "GITHUB_OUTPUT": out.name},
            capture_output=True, text=True,
        )
        assert proc.returncode == 0, proc.stderr
        return next(line.split("=", 1)[1] for line in Path(out.name).read_text().splitlines() if line.startswith("version="))


def _compare(version: str) -> int:
    """Run the job's second `run:` block with the resolved version; return its exit code."""
    run = _step("verify-version", "Compare")["run"].replace("${{ steps.version.outputs.version }}", version)
    return subprocess.run(["bash", "-euo", "pipefail", "-c", run], cwd=ROOT, env=SHELL_ENV, capture_output=True, text=True).returncode


@pytest.mark.parametrize(("event", "requested", "version", "compare_rc"), SHAPES, ids=SHAPE_IDS)
def test_every_event_shape_resolves_the_version_it_must(event: str, requested: str, version: str, compare_rc: int):
    resolved = _resolve(event, requested)
    assert resolved == version
    assert _compare(resolved) == compare_rc


def test_the_package_check_waits_for_publish():
    # Mutation: drop the `if` and the package check runs on the tag push
    # again, before the registry holds the line.
    job = _jobs()["package-check"]
    assert job["if"] == "github.event_name != 'push'"
    assert job["needs"] == "verify-version"
    publish = yaml.safe_load(PUBLISH_WORKFLOW.read_text(encoding="utf-8"))["name"]
    assert _triggers()["workflow_run"] == {"workflows": [publish], "types": ["completed"]}


def test_no_job_publishes():
    # Publishing has one owner (`npm-release.yml`). Mutation: a `publish` job with
    # a `cargo publish`, a `CRATES_IO_API_TOKEN` or an environment reappears here.
    # The steps are what counts — the header comment tells the history in words.
    jobs = _jobs()
    assert set(jobs) == {"verify-version", "package-check"}

    for name, job in jobs.items():
        assert "environment" not in job, name

        for step in job["steps"]:
            text = yaml.safe_dump(step)
            assert "cargo publish" not in text and "CRATES_IO_API_TOKEN" not in text and "secrets." not in text, (name, step.get("name"))


def test_the_crate_rule_has_not_drifted_between_its_three_copies():
    # The rule "which crates are published" lives three times: in
    # `publish_crates.py`, in the `PACKAGES` list of `npm-release.yml`, and in
    # the audit script. Mutation: add or drop a crate in one copy only and the
    # publish, its own pre-check and the audit stop talking about the same set.
    sys.path.insert(0, str(ROOT / "scripts"))
    import audit_crates_published as audit  # noqa: E402  (imports scripts/ via sys.path above)
    import publish_crates  # noqa: E402

    listed = re.findall(r"'([a-z0-9-]+):packages/", PUBLISH_WORKFLOW.read_text(encoding="utf-8"))
    published = set(publish_crates.get_workspace_packages())
    audited = set(audit.publishable_crates(audit.cargo_metadata(ROOT)))

    assert audited == published == set(listed)
    assert len(listed) == len(set(listed)), "a crate listed twice in PACKAGES"
