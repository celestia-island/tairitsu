#!/usr/bin/env python3
"""Tests for audit_crates_published.py — the post-publish family audit.

The audit is a gate: a green run must mean every crate of the line is on
crates.io and packageable, and anything it cannot decide must be red. Each
test pins one of those readings; the mutation that turns it red is named in
the test.

Run with: pytest scripts/test_audit_crates_published.py -v
"""

from __future__ import annotations

import io
import subprocess
import sys
import urllib.error
from pathlib import Path

import pytest

scripts_dir = Path(__file__).parent
sys.path.insert(0, str(scripts_dir))

import audit_crates_published as audit  # noqa: E402  (imports scripts/ via sys.path above)

LINE = "0.6.0"
FAMILY = ["tairitsu", "tairitsu-macros", "tairitsu-web"]


def publishable_fixture(version: str = LINE) -> dict:
    """A workspace with the three publishable crates and nothing else.

    Every audit test runs on this: a mutation of the selection rule must red the
    test that reads the rule, not nine that merely share a fixture with it.
    """
    return {
        "packages": [
            {"name": "tairitsu", "version": version, "manifest_path": "/w/packages/runtime/Cargo.toml"},
            {"name": "tairitsu-macros", "version": version, "manifest_path": "/w/packages/macros/Cargo.toml"},
            {"name": "tairitsu-web", "version": version, "manifest_path": "/w/packages/web/Cargo.toml"},
        ]
    }


def metadata_fixture(version: str = LINE) -> dict:
    """The three publishable crates plus three the Publish workflow skips."""
    return {
        "packages": [
            {"name": "tairitsu", "version": version, "manifest_path": "/w/packages/runtime/Cargo.toml"},
            {"name": "tairitsu-macros", "version": version, "manifest_path": "/w/packages/macros/Cargo.toml"},
            {"name": "tairitsu-web", "version": version, "manifest_path": "/w/packages/web/Cargo.toml"},
            {"name": "tairitsu-internal", "version": LINE, "publish": [], "manifest_path": "/w/packages/internal/Cargo.toml"},
            {"name": "tairitsu-example", "version": LINE, "manifest_path": "/w/examples/demo/Cargo.toml"},
            {"name": "other-crate", "version": LINE, "manifest_path": "/w/packages/other/Cargo.toml"},
        ]
    }


def empty_metadata() -> dict:
    return {"packages": [{"name": "other-crate", "version": LINE, "manifest_path": "/w/packages/other/Cargo.toml"}]}


class Response:
    def __init__(self, status: int) -> None:
        self.status = status

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


class Registry:
    """crates.io with a fixed set of (crate, version) pairs; records what was asked."""

    def __init__(self, published=(), status: int = 404, unreachable: bool = False) -> None:
        self.published = set(published)
        self.status = status
        self.unreachable = unreachable
        self.asked: list[tuple[str, str]] = []

    def __call__(self, request, timeout=None):
        name, version = request.full_url.rsplit("/", 2)[-2:]
        self.asked.append((name, version))

        if self.unreachable:
            raise urllib.error.URLError("connection refused")

        if (name, version) in self.published:
            return Response(200)

        raise urllib.error.HTTPError(request.full_url, self.status, "Not Found", {}, io.BytesIO())


class Packer:
    """Stands in for `cargo package`; records the crates it was asked to package."""

    def __init__(self, problems=()) -> None:
        self.problems = dict(problems)
        self.packaged: list[str] = []

    def __call__(self, root, name):
        self.packaged.append(name)
        return self.problems.get(name, [])


def everything_published() -> Registry:
    return Registry((name, LINE) for name in FAMILY)


@pytest.fixture
def root(tmp_path):
    (tmp_path / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{LINE}"\n', encoding="utf-8")
    return tmp_path


# ── the crate set ────────────────────────────────────────────────────────────


def test_the_crate_set_is_the_publish_workflows():
    # Mutation: drop the `publish == []` filter and `tairitsu-internal` appears;
    # drop the examples filter and `tairitsu-example` appears; drop the prefix and
    # `other-crate` appears.
    assert sorted(audit.publishable_crates(metadata_fixture())) == FAMILY


def test_a_missing_cargo_binary_cannot_be_decided(tmp_path, capsys, monkeypatch):
    # Mutation: let FileNotFoundError reach main's OSError arm and the run says
    # "crates.io could not be asked" about a missing toolchain.
    def no_cargo(*a, **k):
        raise FileNotFoundError(2, "No such file or directory", "cargo")

    monkeypatch.setattr(audit.subprocess, "run", no_cargo)
    assert audit.main([str(tmp_path), "--version", LINE, "--registry-only"]) == 2
    assert "cannot decide: `cargo` was not found on PATH" in capsys.readouterr().err


def test_cargo_metadata_without_a_json_document_cannot_be_decided(tmp_path, monkeypatch):
    # Mutation: let the decode error escape (a traceback, exit 1 — "problems
    # found") or return an empty dict (which the next test turns into a
    # refusal); neither says what happened. Exit 2 does.
    monkeypatch.setattr(audit.subprocess, "run", lambda *a, **k: subprocess.CompletedProcess(a[0], 0, stdout="warning: something\n", stderr=""))
    with pytest.raises(SystemExit) as exc:
        audit.cargo_metadata(tmp_path)
    assert exc.value.code == 2


def test_a_failing_cargo_metadata_cannot_be_decided(tmp_path, monkeypatch):
    # Mutation: a non-zero exit read as "no crates" (an empty package list) and
    # the refusal comes from the wrong guard, with the wrong message; or as a
    # pass. Exit 2, here, is the one that says what happened.
    monkeypatch.setattr(audit.subprocess, "run", lambda *a, **k: subprocess.CompletedProcess(a[0], 101, stdout="", stderr="error: could not find Cargo.toml"))
    with pytest.raises(SystemExit) as exc:
        audit.cargo_metadata(tmp_path)
    assert exc.value.code == 2


@pytest.mark.parametrize("manifest", [b"\xff\xfe[workspace.package]\nversion = \"0.6.0\"\n", b'[workspace.package]\nversion = "0.6.0\n'])
def test_a_root_manifest_that_cannot_be_read_cannot_be_decided(tmp_path, capsys, manifest):
    # The line is read before cargo is asked, so this is our message, not
    # cargo's. Mutation: let the decode or parse error escape as a traceback
    # (exit 1, "problems found"); or read it after cargo and the arm is dead.
    (tmp_path / "Cargo.toml").write_bytes(manifest)
    assert audit.main([str(tmp_path), "--registry-only"]) == 2
    assert "cannot decide: the root manifest could not be read" in capsys.readouterr().err


def test_a_root_manifest_cargo_rejects_cannot_be_decided(tmp_path, capsys):
    # With a version given the manifest is not read by the audit; cargo is
    # asked first and refuses. Exit 2 either way, with cargo's own words.
    (tmp_path / "Cargo.toml").write_text('[workspace.package]\nversion = "0.6.0\n', encoding="utf-8")
    assert audit.main([str(tmp_path), "--version", LINE, "--registry-only"]) == 2


def test_zero_publishable_crates_cannot_be_a_pass(root):
    # Mutation: return an empty problem list for an empty crate set and this
    # passes silently — the audit would be green on a checkout that is not a
    # workspace.
    with pytest.raises(SystemExit) as exc:
        audit.audit(root, LINE, metadata=empty_metadata(), urlopen=everything_published(), packer=Packer())
    assert exc.value.code == 2


# ── registry ─────────────────────────────────────────────────────────────────


def test_a_complete_line_passes_and_packages_every_crate(root):
    registry = everything_published()
    packer = Packer()
    result = audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=registry, packer=packer)
    assert result.problems == []
    assert result.line == LINE
    assert sorted(packer.packaged) == FAMILY
    assert sorted(registry.asked) == [(name, LINE) for name in FAMILY]


def test_a_missing_crate_is_named_and_packaging_is_skipped(root):
    # Mutation: read a 404 as "published" and the missing macros crate passes.
    registry = Registry((name, LINE) for name in FAMILY if name != "tairitsu-macros")
    packer = Packer()
    result = audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=registry, packer=packer)
    assert result.problems == ["tairitsu-macros 0.6.0: not on crates.io"]
    assert packer.packaged == [], "every dependent would fail for that same missing crate"


def test_every_missing_crate_is_reported_not_only_the_first(root):
    registry = Registry([("tairitsu", LINE)])
    result = audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=registry, packer=Packer())
    assert result.problems == ["tairitsu-macros 0.6.0: not on crates.io", "tairitsu-web 0.6.0: not on crates.io"]


# The ten crates of the real line, so that a 404 read as "published" for one
# named crate — any one — is red, not only for the three of the fixture.
TEN = [
    "tairitsu", "tairitsu-macros", "tairitsu-browser-worlds", "tairitsu-vdom", "tairitsu-style",
    "tairitsu-hooks", "tairitsu-browser-wit-resolver", "tairitsu-ssr", "tairitsu-packager", "tairitsu-web",
]


@pytest.mark.parametrize("missing", TEN)
def test_whichever_crate_of_the_line_is_missing_it_is_named(tmp_path, missing):
    metadata = {"packages": [{"name": n, "version": LINE, "manifest_path": f"/w/packages/{n}/Cargo.toml"} for n in TEN]}
    registry = Registry((n, LINE) for n in TEN if n != missing)
    result = audit.audit(tmp_path, LINE, metadata=metadata, urlopen=registry, packer=Packer())
    assert result.problems == [f"{missing} {LINE}: not on crates.io"]
    assert registry.asked == [(n, LINE) for n in sorted(TEN)]


def test_an_unreachable_registry_is_not_an_answer(root):
    # Mutation: catch URLError and return True, or False, and the audit either
    # passes or fails on a transport blip. Neither is an answer; it must raise.
    registry = Registry(unreachable=True)
    with pytest.raises(urllib.error.URLError):
        audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=registry, packer=Packer())


def test_crate_is_published_distinguishes_404_from_every_other_status():
    request = audit.urllib.request.Request(audit.API.format(name="tairitsu", version=LINE))
    assert audit.crate_is_published("tairitsu", LINE, urlopen=Registry([("tairitsu", LINE)])) is True
    assert audit.crate_is_published("tairitsu", LINE, urlopen=Registry()) is False


@pytest.mark.parametrize("status", [301, 302, 429, 500, 503])
def test_any_other_status_is_raised_never_read_as_an_answer(status):
    # Mutation: read a 3xx (or a rate limit, or a 5xx) as "published" and a
    # redirect without a location or a failing registry passes the audit;
    # read it as "not published" and a blip fails a good release. Only 200 and
    # 404 are answers; everything else is "could not ask".
    with pytest.raises(urllib.error.HTTPError) as exc:
        audit.crate_is_published("tairitsu", LINE, urlopen=Registry(status=status))
    assert exc.value.code == status


def test_a_transport_that_answers_with_another_status_has_not_answered():
    # `urlopen` itself raises for a non-200; a transport that hands back
    # another status (a proxy's 204) is the same "could not ask". Mutation:
    # return True, or False, for any answered response and this passes or
    # fails a release on a status that says nothing.
    def answers_204(request, timeout=None):
        return Response(204)

    with pytest.raises(urllib.error.HTTPError) as exc:
        audit.crate_is_published("tairitsu", LINE, urlopen=answers_204)
    assert exc.value.code == 204


# ── the line ─────────────────────────────────────────────────────────────────


def test_the_workspace_version_must_equal_the_released_line(tmp_path):
    # Mutation: drop the comparison and a checkout that already moved on to the
    # next version audits as if it still were the released one.
    (tmp_path / "Cargo.toml").write_text('[workspace.package]\nversion = "0.6.1"\n', encoding="utf-8")
    packer = Packer()
    result = audit.audit(tmp_path, LINE, metadata=publishable_fixture("0.6.1"), urlopen=everything_published(), packer=packer)
    assert result.problems == [f"{name}: the workspace declares 0.6.1, the audited line is 0.6.0" for name in FAMILY]
    assert packer.packaged == []


def test_registry_only_asks_the_registry_and_nothing_else(tmp_path):
    (tmp_path / "Cargo.toml").write_text('[workspace.package]\nversion = "0.6.1"\n', encoding="utf-8")
    registry = everything_published()
    packer = Packer()
    result = audit.audit(tmp_path, LINE, registry_only=True, metadata=publishable_fixture("0.6.1"), urlopen=registry, packer=packer)
    assert result.problems == []
    assert packer.packaged == []
    assert sorted(registry.asked) == [(name, LINE) for name in FAMILY]


def test_a_leading_v_on_the_version_is_dropped(root):
    registry = everything_published()
    result = audit.audit(root, "v" + LINE, metadata=publishable_fixture(), urlopen=registry, packer=Packer())
    assert result.problems == []
    assert {version for _name, version in registry.asked} == {LINE}


def test_only_one_leading_v_is_dropped(root):
    # `removeprefix`, not `lstrip`: a doubled `v` is a typo to report, not to
    # silently accept as the line.
    registry = Registry()
    result = audit.audit(root, "vv" + LINE, metadata=publishable_fixture(), urlopen=registry, packer=Packer())
    assert {version for _name, version in registry.asked} == {"v" + LINE}
    assert result.problems[0].startswith("tairitsu: the workspace declares 0.6.0, the audited line is v0.6.0")


def test_without_a_version_the_workspace_line_is_audited(root):
    registry = everything_published()
    result = audit.audit(root, None, metadata=publishable_fixture(), urlopen=registry, packer=Packer())
    assert result.line == LINE
    assert {version for _name, version in registry.asked} == {LINE}


def test_the_workspace_line_wins_over_a_root_package_line(tmp_path):
    # A root that declares both tables is audited on the workspace line the
    # members inherit. Mutation: the `[package]` version preferred and the
    # audit follows the root crate alone.
    (tmp_path / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n\n[workspace.package]\nversion = "0.6.0"\n', encoding="utf-8")
    assert audit.workspace_version(tmp_path) == "0.6.0"


def test_without_any_version_there_is_nothing_to_audit(tmp_path):
    (tmp_path / "Cargo.toml").write_text("[workspace]\nmembers = []\n", encoding="utf-8")
    with pytest.raises(SystemExit) as exc:
        audit.audit(tmp_path, None, metadata=publishable_fixture(), urlopen=everything_published(), packer=Packer())
    assert exc.value.code == 2


# ── the subset and the packaging ─────────────────────────────────────────────


def test_a_requested_crate_outside_the_family_is_a_problem(root):
    packer = Packer()
    result = audit.audit(root, LINE, ["tairitsu", "nope"], metadata=publishable_fixture(), urlopen=everything_published(), packer=packer)
    assert result.problems == ["nope: not a publishable crate of this workspace"]
    assert packer.packaged == ["tairitsu"], "the crates that do exist are still audited"


def test_a_subset_is_audited_as_given_and_says_it_is_one(root, capsys, monkeypatch):
    # Mutation: a subset that reports like the whole line and a green run of
    # one crate reads as a green line of three.
    registry = everything_published()
    result = audit.audit(root, LINE, ["tairitsu-web"], metadata=publishable_fixture(), urlopen=registry, packer=Packer())
    assert result.problems == []
    assert registry.asked == [("tairitsu-web", LINE)]
    assert result.subset is True and result.publishable == 3

    monkeypatch.setattr(audit, "audit", lambda *a, **k: result)
    assert audit.main(["--version", LINE]) == 0
    assert "all 1 audited crate(s) of line 0.6.0 are on crates.io and package — the requested subset; 2 publishable crate(s) not audited" in capsys.readouterr().out


def test_a_subset_is_still_compared_with_the_line(tmp_path):
    # `--crates` narrows which crates are looked at, not whether they are
    # compared with the audited line. Mutation: skip the comparison for a
    # subset and a workspace that has moved on reports a clean subset.
    (tmp_path / "Cargo.toml").write_text('[workspace.package]\nversion = "0.6.1"\n', encoding="utf-8")
    packer = Packer()
    result = audit.audit(tmp_path, LINE, ["tairitsu-web"], metadata=publishable_fixture("0.6.1"), urlopen=everything_published(), packer=packer)
    assert result.problems == ["tairitsu-web: the workspace declares 0.6.1, the audited line is 0.6.0"]
    assert packer.packaged == []


def test_the_whole_line_is_not_reported_as_a_subset(root):
    result = audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=everything_published(), packer=Packer())
    assert result.subset is False and result.publishable == 3


def test_a_packaging_failure_is_a_problem(root):
    packer = Packer({"tairitsu-web": ["tairitsu-web: `cargo package -p tairitsu-web --list` exited 101 — nope"]})
    result = audit.audit(root, LINE, metadata=publishable_fixture(), urlopen=everything_published(), packer=packer)
    assert result.problems == ["tairitsu-web: `cargo package -p tairitsu-web --list` exited 101 — nope"]


# ── main ─────────────────────────────────────────────────────────────────────


def test_main_reports_each_problem_and_exits_1(capsys, monkeypatch):
    monkeypatch.setattr(audit, "audit", lambda *a, **k: audit.AuditResult(LINE, FAMILY, ["tairitsu 0.6.0: not on crates.io"]))
    assert audit.main(["--version", LINE]) == 1
    assert "1 problem(s) with the released line 0.6.0" in capsys.readouterr().out


def test_main_passes_only_on_a_complete_line(capsys, monkeypatch):
    monkeypatch.setattr(audit, "audit", lambda *a, **k: audit.AuditResult(LINE, FAMILY, []))
    assert audit.main(["--version", LINE]) == 0
    assert "all 3 audited crate(s) of line 0.6.0 are on crates.io and package" in capsys.readouterr().out


def test_main_turns_a_status_that_is_not_an_answer_into_2(capsys, monkeypatch):
    # A 429 or a 5xx from crates.io is raised by `crate_is_published`; `main`
    # must read it as "could not ask" (exit 2), never as "problems found" (1)
    # or as a pass (0).
    def too_many(request, timeout=None):
        raise urllib.error.HTTPError(request.full_url, 429, "Too Many Requests", {}, io.BytesIO())

    monkeypatch.setattr(audit, "cargo_metadata", lambda root: publishable_fixture())
    monkeypatch.setattr(audit.urllib.request, "urlopen", too_many)
    monkeypatch.setattr(audit, "package_crate", lambda root, name: [])
    assert audit.main(["--version", LINE]) == 2
    assert "cannot decide" in capsys.readouterr().err


def test_main_cannot_decide_is_2_never_0(capsys, monkeypatch):
    # Mutation: return 0 from these arms and an undecided audit is green.
    def undecided(*a, **k):
        raise SystemExit(2)

    def unreachable(*a, **k):
        raise urllib.error.URLError("connection refused")

    monkeypatch.setattr(audit, "audit", undecided)
    assert audit.main(["--version", LINE]) == 2
    monkeypatch.setattr(audit, "audit", unreachable)
    assert audit.main(["--version", LINE]) == 2
    assert "cannot decide" in capsys.readouterr().err


def test_package_crate_runs_both_commands_and_reports_the_failure(tmp_path, monkeypatch):
    # Mutation: drop `--no-verify` and only a message about it goes missing —
    # so the two commands are pinned here, in order, as well as the report.
    commands = []

    def fake_run(command, cwd, capture_output, text):
        commands.append(command)
        assert cwd == str(tmp_path)

        if "--list" in command:
            return subprocess.CompletedProcess(command, 0, stdout="", stderr="")

        class Result:
            returncode = 101
            stdout = ""
            stderr = "warning: unused\nerror: failed to prepare local package for uploading\nCaused by:\n  boom"

        return Result()

    monkeypatch.setattr(audit.subprocess, "run", fake_run)
    problems = audit.package_crate(tmp_path, "tairitsu")
    assert commands == [["cargo", "package", "-p", "tairitsu", "--list"], ["cargo", "package", "-p", "tairitsu", "--no-verify"]]
    assert problems == ["tairitsu: `cargo package -p tairitsu --no-verify` exited 101 — error: failed to prepare local package for uploading"]


def test_package_crate_echoes_what_cargo_said(tmp_path, capsys, monkeypatch):
    # Mutation: capture and drop the output and an hour-long job logs nothing
    # until it ends — the old job streamed, the audit must not go silent.
    def fake_run(command, cwd, capture_output, text):
        return subprocess.CompletedProcess(command, 0, stdout=f"Packaged 3 files for {command[3]}\n", stderr="")

    monkeypatch.setattr(audit.subprocess, "run", fake_run)
    assert audit.package_crate(tmp_path, "tairitsu") == []
    assert capsys.readouterr().out.count("Packaged 3 files for tairitsu") == 2


def test_package_crate_is_quiet_when_both_commands_succeed(tmp_path, monkeypatch):
    commands = []

    def fake_run(command, cwd, capture_output, text):
        commands.append(command)
        return subprocess.CompletedProcess(command, 0, stdout="", stderr="")

    monkeypatch.setattr(audit.subprocess, "run", fake_run)
    assert audit.package_crate(tmp_path, "tairitsu-web") == []
    assert [c[-1] for c in commands] == ["--list", "--no-verify"]