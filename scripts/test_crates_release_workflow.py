#!/usr/bin/env python3
"""Tests for the shell steps of `crates-release.yml`.

The `verify-version` job decides which version `package-check` audits, and that
decision depends on the event: a tag names its line, a hand-started run passes
its input through, and a `Publish` run that was started by hand on a branch
names the branch — there the tree's own line is the one to audit. `SHAPES` is
every event the workflow has, one row each; the two `run:` blocks are read from
the workflow file, the `${{ … }}` expressions are substituted the way the runner
does, and the blocks run against this repository's own root manifest.

The crate rule exists in four places — `publish_crates.py`, the `PACKAGES`
list and the `check-exists` step of `npm-release.yml`, and the audit script —
and one test keeps them equal. The wiring between the steps (which expression
feeds which `env:` key, what each checkout fetches, what the run line passes) is
pinned by text: nothing else in the repository reads it. The hand-started lane
has no subset input, so a green run always means the whole line.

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

def _root_version() -> str:
    """The root's `[workspace.package] version`, read as TOML the way the job's compare step does."""
    import tomllib

    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


_ROOT_VERSION = _root_version()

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
    # Publish for a tag that is not a version at all (its own verify refused it):
    # nothing is named, and the audit refuses — it does not audit the tree's line.
    ("workflow_run", "vnot-a-version", None, None),
    # Publish started by hand on a branch (its own tag check failed): `head_branch`
    # is the branch, not a version — refused, nothing to audit.
    ("workflow_run", "master", None, None),
]
SHAPE_IDS = [
    "tag-push",
    "tag-not-the-line",
    "hand-started",
    "hand-started-with-v",
    "hand-started-other-line",
    "publish-by-the-tag",
    "publish-older-tag",
    "publish-tag-not-a-version",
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


def _resolve(event: str, requested: str) -> tuple[int, str]:
    """Run the job's first `run:` block for `event` with `REQUESTED=requested`.

    Returns `(exit code, resolved version)`; a refused run is `(1, "")`.
    """
    run = _step("verify-version", "Resolve")["run"].replace("${{ github.event_name }}", event)
    with tempfile.NamedTemporaryFile("r", suffix=".out") as out:
        proc = subprocess.run(
            ["bash", "-euo", "pipefail", "-c", run], cwd=ROOT,
            env={**SHELL_ENV, "REQUESTED": requested, "GITHUB_OUTPUT": out.name},
            capture_output=True, text=True,
        )
        version = next((line.split("=", 1)[1] for line in Path(out.name).read_text().splitlines() if line.startswith("version=")), "")
        return proc.returncode, version


def _compare(version: str) -> int:
    """Run the job's second `run:` block with the resolved version; return its exit code."""
    run = _step("verify-version", "Compare")["run"].replace("${{ steps.version.outputs.version }}", version)
    return subprocess.run(["bash", "-euo", "pipefail", "-c", run], cwd=ROOT, env=SHELL_ENV, capture_output=True, text=True).returncode


@pytest.mark.parametrize(("event", "requested", "version", "compare_rc"), SHAPES, ids=SHAPE_IDS)
def test_every_event_shape_resolves_or_refuses_as_it_must(event: str, requested: str, version, compare_rc):
    rc, resolved = _resolve(event, requested)

    if version is None:
        # A Publish run that names no version is refused before any comparison.
        assert rc == 1 and resolved == ""
        return

    assert rc == 0, resolved
    assert resolved == version
    assert _compare(resolved) == compare_rc


def test_a_refused_publish_run_says_which_branch_it_ran_for():
    # The refusal names what the Publish run was for, so the red run is readable.
    run = _step("verify-version", "Resolve")["run"].replace("${{ github.event_name }}", "workflow_run")
    proc = subprocess.run(["bash", "-euo", "pipefail", "-c", run], cwd=ROOT, env={**SHELL_ENV, "REQUESTED": "master", "GITHUB_OUTPUT": "/dev/null"}, capture_output=True, text=True)
    assert proc.returncode == 1
    assert "::error::the Publish run names no version (head_branch is 'master'); nothing to audit" in proc.stdout


def test_the_package_check_waits_for_publish():
    # Mutation: drop the `if` and the package check runs on the tag push
    # again, before the registry holds the line.
    job = _jobs()["package-check"]
    assert job["if"] == "github.event_name != 'push'"
    needs = job["needs"] if isinstance(job["needs"], list) else [job["needs"]]
    assert needs == ["verify-version"]
    # Ten crates, `--list` and `--no-verify` each, after a toolchain install on a
    # cold runner: measured at 35 s to 5 min; a shorter budget would cut runs short.
    assert job["timeout-minutes"] == 60
    publish = yaml.safe_load(PUBLISH_WORKFLOW.read_text(encoding="utf-8"))["name"]
    assert _triggers()["workflow_run"] == {"workflows": [publish], "types": ["completed"]}


def test_the_verified_version_is_what_the_audit_step_receives():
    # The producing end: the job's output is the resolve step's, and the resolve
    # step is the one with `id: version`. Mutation: point the output at another
    # step and `VERSION` is empty, the audit runs without `--version`, and it
    # falls back to the tree's line — the behaviour this change removes.
    job = _jobs()["verify-version"]
    assert job["outputs"] == {"version": "${{ steps.version.outputs.version }}"}
    resolve = _step("verify-version", "Resolve")
    assert resolve["id"] == "version"
    assert "GITHUB_OUTPUT" in resolve["run"]


def test_no_step_or_job_can_be_made_non_fatal():
    # Mutation: `continue-on-error: true` on the comparison and a wrong version
    # stops being red; nothing else in the repository would notice.
    for name, job in _jobs().items():
        assert "continue-on-error" not in job, name
        for step in job["steps"]:
            assert "continue-on-error" not in step, (name, step.get("name"))


def test_the_comparison_reads_the_workspace_line_not_the_first_version_line(tmp_path):
    # The root manifest carries one `version =` line today, so the TOML read and
    # the old positional read agree on this tree. A manifest whose first
    # `version =` line is not the workspace's tells them apart.
    (tmp_path / "Cargo.toml").write_text(
        '[workspace.metadata.old]\nversion = "0.0.1"\n\n[workspace.package]\nversion = "0.6.0"\n', encoding="utf-8"
    )
    compare = _step("verify-version", "Compare")["run"].replace("${{ steps.version.outputs.version }}", "0.6.0")
    proc = subprocess.run(["bash", "-euo", "pipefail", "-c", compare], cwd=tmp_path, env=SHELL_ENV, capture_output=True, text=True)
    assert proc.returncode == 0, proc.stdout + proc.stderr
    assert "Released line: 0.6.0" in proc.stdout
    # The fixture discriminates: the old positional read answers something else.
    positional = subprocess.run(["bash", "-c", "grep -oP '^\\s*version\\s*=\\s*\"\\K[^\"]+' Cargo.toml | head -1"], cwd=tmp_path, env=SHELL_ENV, capture_output=True, text=True)
    assert positional.stdout.strip() == "0.0.1"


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


def test_the_crate_rule_has_not_drifted_between_its_four_copies():
    # The rule "which crates are published" is written four times: in
    # `publish_crates.py`, in the `PACKAGES` list of `npm-release.yml`, in the
    # `check-exists` step of `npm-release.yml`, and in the audit script.
    # Mutation: add or drop
    # a crate in one copy only and the publish, its own pre-check and the audit
    # stop talking about the same set.
    sys.path.insert(0, str(ROOT / "scripts"))
    import audit_crates_published as audit  # noqa: E402  (imports scripts/ via sys.path above)
    import publish_crates  # noqa: E402

    listed = re.findall(r"'([a-z0-9-]+):packages/", PUBLISH_WORKFLOW.read_text(encoding="utf-8"))
    published = set(publish_crates.get_workspace_packages())
    audited = set(audit.publishable_crates(audit.cargo_metadata(ROOT)))
    # The `check-exists` step prints its own list: run its embedded program.
    check_exists = next(
        s for s in yaml.safe_load(PUBLISH_WORKFLOW.read_text(encoding="utf-8"))["jobs"]["publish-crates"]["steps"]
        if s.get("id") == "check-exists"
    )["run"]
    body = check_exists.split("<<'PY'\n", 1)[1].split("\nPY\n", 1)[0] + "\n"
    prechecked = subprocess.run([sys.executable, "-"], input=body, cwd=ROOT, capture_output=True, text=True, check=True).stdout.split()

    assert audited == published == set(listed) == set(prechecked)
    assert len(listed) == len(set(listed)), "a crate listed twice in PACKAGES"


# ── the wiring between the steps ─────────────────────────────────────────────


def _env_of(job: str, name_prefix: str) -> dict:
    return _step(job, name_prefix)["env"]


def test_the_requested_version_comes_from_the_right_place_for_each_event():
    # Mutation: `github.ref_name` -> `github.ref` (a tag push then resolves
    # `refs/tags/v0.6.0` and the comparison refuses every tag), or an arm
    # dropped (a dispatch's input or a Publish run's tag no longer arrives).
    assert _env_of("verify-version", "Resolve") == {
        "REQUESTED": "${{ github.event_name == 'push' && github.ref_name || github.event_name == 'workflow_dispatch' && inputs.version || github.event.workflow_run.head_branch }}"
    }


def test_both_jobs_check_out_the_commit_the_publish_ran_for():
    # Mutation: `github.ref` alone — on a `workflow_run` that is the default
    # branch, and the audit reads master's manifest instead of the tag's.
    for job in ("verify-version", "package-check"):
        checkout = _jobs()[job]["steps"][0]
        assert checkout["uses"].startswith("actions/checkout"), job
        assert checkout["with"]["ref"] == "${{ github.event.workflow_run.head_sha || github.ref }}", job


def test_the_audit_step_is_fed_by_the_verified_version_only():
    # Mutation: `VERSION` from the dispatch input instead of `verify-version`
    # (a Publish run audits whatever the input says, unchecked), or a `CRATES`
    # binding back (a hand-started subset would read green like the whole line).
    assert _env_of("package-check", "Audit") == {"VERSION": "${{ needs.verify-version.outputs.version }}"}
    run = _step("package-check", "Audit")["run"]
    assert '${VERSION:+--version "$VERSION"}' in run and "--crates" not in run and "--registry-only" not in run


def test_the_hand_started_lane_has_no_subset_to_choose():
    # The audit's claim is about every publishable crate; a `crates` input
    # would let a hand-started run audit two of ten and read green.
    inputs = _triggers()["workflow_dispatch"]["inputs"]
    assert set(inputs) == {"version"}
    assert inputs["version"]["required"] is True
