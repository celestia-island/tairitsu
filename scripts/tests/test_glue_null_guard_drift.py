#!/usr/bin/env python3
"""The generator template and the glue it emits must not drift.

Why this file exists
--------------------
The five S3 follow-ups of #265 added `if (_callResult === null) return 0n;` to
every non-optional handle mint. The TEMPLATE that emits it lives in
`scripts/generator/code_gen.py`; the emitted files are committed. The mutation
lane measured that reverting the template's branch left both node suites green —
nothing tied the two together, so the next `just glue-gen` would silently undo
the fix. This test regenerates into a temp dir and compares the committed files
BYTE FOR BYTE (not by counting the guard lines: a surgical mutation that only
changes the sentinel text survived a count-based comparison).

MUT:webgl-null-mint-sentinel — changing the template's guard text reds this.

Run with: python3 -m pytest scripts/tests/test_glue_null_guard_drift.py -q
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
GENERATED = REPO / 'packages' / 'browser-glue' / 'src' / 'glue'
GUARD = 'if (_callResult === null) return 0n;'


def test_regenerating_reproduces_the_committed_glue(tmp_path: Path) -> None:
    """A regenerated tree is byte-identical to the committed one."""
    result = subprocess.run(
        [sys.executable, 'scripts/generate_browser_glue.py', '--output-dir', str(tmp_path)],
        cwd = REPO, capture_output = True, text = True, timeout = 600,
    )

    assert result.returncode == 0, f'generation failed: {result.stderr[-2000:]}'

    committed = {file.name: file.read_text(encoding = 'utf-8') for file in GENERATED.glob('*.ts')}
    regenerated = {file.name: file.read_text(encoding = 'utf-8') for file in tmp_path.glob('*.ts')}

    assert committed.keys() == regenerated.keys(), 'the regeneration must produce the same file set'

    drifted = []

    for name in sorted(committed):
        if name == 'index.ts':
            continue  # `generatedAt` is wall-clock, by design

        if committed[name] != regenerated[name]:
            drifted.append(name)

    assert not drifted, (
        f'{drifted}: the committed glue differs from what the template emits — the two have'
        ' drifted, and the next `just glue-gen` would undo a fix (#265 S3). Regenerate and'
        ' commit, or fix the template.'
    )

    assert sum(text.count(GUARD) for text in committed.values()) > 0, (
        'the guard set must not be empty — a zero here means the template lost the branch entirely'
    )
