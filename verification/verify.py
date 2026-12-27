"""Kani で教材の実行コードを検証する。生成物は一時ディレクトリに限定する。"""
from html import unescape
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def extract(html, code_id):
    # ソースを選択するタグが消えた場合も、重複した場合も検証を止める。
    (source,) = re.findall(rf'<code id="{code_id}">(.*?)</code>', html, re.S)
    if "<" in source:
        raise ValueError(f"unexpected markup in #{code_id}")
    return unescape(source)


def prepare(work):
    (work / "docs").mkdir()
    (work / "verification").mkdir()
    for path in (
        "docs/api_contract.rs", "docs/layout.rs",
        "verification/contract.rs", "verification/audio.rs",
    ):
        shutil.copyfile(ROOT / path, work / path)
    html = (ROOT / "docs/index.html").read_text(encoding="utf-8")
    for code_id in ("source", "channelMath", "readMono"):
        source = extract(html, code_id)
        if code_id == "readMono":
            # 関数定義に続く教材用の呼び出し例はモジュールの外に置けない。
            source = source.split("\nassert_eq!", 1)[0]
        (work / "verification" / f"{code_id}.rs").write_text(source, encoding="utf-8")


def verify(work, source, harnesses):
    env = dict(os.environ, RUSTFLAGS="--edition=2021 --check-cfg=cfg(test) -Adead_code")
    report = work / f"{Path(source).stem}.json"
    command = ["kani", source, "--output-format", "terse", "-j", "2",
               "-Z", "export-json", "--export-json", str(report)]
    print(" ".join(command), flush=True)
    subprocess.run(command, cwd=work, env=env, check=True)
    data = json.loads(report.read_text(encoding="utf-8"))
    summary = data["summary"]
    code = (work / harnesses).read_text(encoding="utf-8")
    count = code.count("#[kani::proof]")
    covers = code.count("kani::cover!")
    # 絞り込みや条件付きコンパイルで証明が抜けても、成功と見なさない。
    enabled = data["configuration"]["checks"]
    if not all(enabled[k] for k in ("memory_safety", "overflow", "unwinding", "assertion_reach_checks")):
        raise SystemExit("Kani safety or reachability checks are disabled")
    if (not count or data["run_state"] != "COMPLETE"
            or summary["total"] != count or summary["successful"] != count
            or summary["covers_total"] != covers or summary["covers_satisfied"] != covers):
        raise SystemExit(f"Incomplete verification of {harnesses}: {summary}")
    for harness in data["harnesses"]:
        # 標準ライブラリ内部の panic など、到達しない分岐は失敗に含めない。
        checks = harness["checks"]
        if not checks["success"] or checks["success"] + len(checks["unreachable"]) != checks["total"]:
            raise SystemExit(f'Unresolved checks in {harness["name"]}')
    print(f"{harnesses}: {count} proofs, {covers} reachability goals satisfied", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        prepare(work)
        verify(work, "docs/api_contract.rs", "verification/contract.rs")
        verify(work, "verification/audio.rs", "verification/audio.rs")
