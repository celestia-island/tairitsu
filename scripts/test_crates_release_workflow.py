#!/usr/bin/env python3
"""Tests for the shell steps of `crates-release.yml`.

The `verify-version` job decides which version `package-check` audits, and that
decision depends on the event: a tag names its line, a hand-started run passes
its input through, and a `Publish` run that was started by hand on a branch
names the branch — there the tree's own line is the one to audit. These tests
run the job's two `run:` blocks — read from the workflow file, with the
`${{ … }}` expressions substituted the way the runner does — for every event
shape the workflow has, against this repository's own root manifest.

Run with: pytest scripts/test_crates_release_workflow.py -v
"""

from __future__ import annotations

import subprocess
import tempfile
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github" / "workflows" / "crates-release.yml"
SHELL_ENV = {"PATH": "/usr/bin:/bin"}


def _jobs() -> dict:
    doc = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
    return doc["jobs"]


def _step(job: str, name_prefix: str) -> dict:
    return next(s for s in _jobs()[job]["steps"] if s.get("name", "").startswith(name_prefix))


def _triggers() -> dict:
    doc = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
    on = doc.get(True) if True in doc else doc.get("on")
    return on if isinstance(on, dict) else {}


def _root_version() -> str:
    return next(
        line.split('"')[1] for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines() if line.startswith("version")
    )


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


@pytest.mark.parametrize(("event", "requested"), [("push", "v{root}"), ("workflow_dispatch", "{root}"), ("workflow_dispatch", "v{root}")])
def test_the_tag_or_the_hand_started_input_names_the_line(event: str, requested: str):
    line = _root_version()
    version = _resolve(event, requested.format(root=line))
    assert version == line
    assert _compare(version) == 0


@pytest.mark.parametrize(("event", "requested"), [("push", "v0.0.1"), ("workflow_dispatch", "0.0.1")])
def test_a_line_the_manifest_does_not_declare_is_refused(event: str, requested: str):
    # The tag (or the input) wins over the manifest: a mismatch is the job's
    # refusal, never silently replaced by what the tree declares.
    version = _resolve(event, requested)
    assert version == "0.0.1"
    assert _compare(version) == 1


def test_a_publish_run_started_by_the_tag_is_audited_at_that_tag():
    line = _root_version()
    version = _resolve("workflow_run", "v" + line)
    assert version == line
    assert _compare(version) == 0


def test_a_publish_run_started_on_a_branch_audits_the_trees_own_line():
    # `workflow_run.head_branch` is the branch there ("master"), not a
    # version. Mutation: treat any string as a version and the job refuses
    # every hand-started Publish run.
    line = _root_version()
    version = _resolve("workflow_run", "master")
    assert version == line
    assert _compare(version) == 0


def test_a_publish_run_for_another_tag_keeps_that_tag():
    line = _root_version()
    version = _resolve("workflow_run", "v0.0.1")
    assert version == "0.0.1", "an older tag's run must not be re-pointed at the tree's line"
    if line != "0.0.1":
        assert _compare(version) == 1


def test_the_package_check_waits_for_publish():
    # Mutation: drop the `if` and the package check runs on the tag push
    # again, before the registry holds the line.
    job = _jobs()["package-check"]
    assert job["if"] == "github.event_name != 'push'"
    assert job["needs"] == "verify-version"
    publish = yaml.safe_load((ROOT / ".github" / "workflows" / "npm-release.yml").read_text(encoding="utf-8"))["name"]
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
