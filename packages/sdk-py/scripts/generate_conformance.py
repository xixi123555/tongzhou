"""生成跨语言协议序列化对照集：150 个动作的 proto JSON 与规范二进制 hex。

运行：在 packages/sdk-py 下 `uv run python scripts/generate_conformance.py`。
TS/Python/Rust 测试各自从 proto/conformance/ 读取同一批输入并比对二进制输出。
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

from tz.action.v1 import (
    Action,
    ActRequest,
    Click,
    ClipboardGet,
    ClipboardSet,
    Drag,
    ElementQuery,
    Expectation,
    FileTransfer,
    FocusWindow,
    Invoke,
    KeyCombo,
    LaunchApp,
    Precondition,
    RunCommand,
    Scroll,
    SetValue,
    Target,
    TextCondition,
    TypeText,
    WaitCondition,
    WaitFor,
    WindowTitleCondition,
)
from tz.common.v1 import Point

REPO_ROOT = Path(__file__).resolve().parents[3]


def req(name: str, action: Action, *, step: int = 1, **kwargs: object) -> ActRequest:
    return ActRequest(
        session_id="s-1",
        task_id="t-1",
        step=step,
        intent=f"conformance:{name}",
        timeout_ms=5000,
        action=action,
        **kwargs,
    )


def build_requests() -> list[ActRequest]:
    point = Point(x=0.5, y=0.25)
    ref_target = Target(element_ref="e12", snapshot_id="snap-1")
    point_target = Target(point=point)
    query_target = Target(query=ElementQuery(role="button", name="确定", exact=True, window_id="w1"))
    query = ElementQuery(role="button", name="确定", text="确定")
    base = [
        req("click-point", Action(click=Click(target=point_target, button="left", count=1))),
        req(
            "click-ref",
            Action(click=Click(target=ref_target, button="left", count=2, modifiers=["ctrl", "shift"])),
        ),
        req("click-query-right", Action(click=Click(target=query_target, button="right", count=1))),
        req("type-text", Action(type_text=TypeText(target=ref_target, text="你好 world", clear_first=True))),
        req("key-combo", Action(key_combo=KeyCombo(keys=["ctrl", "shift", "s"]))),
        req("scroll", Action(scroll=Scroll(target=point_target, direction="down", amount=-120))),
        req("drag", Action(drag=Drag(from_=point, to=Point(x=0.9, y=0.9), button="left"))),
        req("focus-window", Action(focus_window=FocusWindow(window_id="w1"))),
        req("launch-app", Action(launch_app=LaunchApp(app_id="notepad.exe", args=["C:\\a.txt"]))),
        req(
            "wait-for",
            Action(
                wait_for=WaitFor(
                    condition=WaitCondition(element_appears=query),
                    timeout_ms=3000,
                )
            ),
        ),
        req("clipboard-set", Action(clipboard_set=ClipboardSet(text="复制内容"))),
        req("clipboard-get", Action(clipboard_get=ClipboardGet()), step=2),
        req(
            "file-transfer",
            Action(
                file_transfer=FileTransfer(
                    direction="upload",
                    local_path="C:\\Users\\a\\report.pdf",
                    remote_path="D:\\reports\\report.pdf",
                    file_id="file-1",
                    size=1024,
                )
            ),
        ),
        req(
            "run-command",
            Action(run_command=RunCommand(argv=["ipconfig", "/all"], cwd="C:\\", timeout_ms=10000)),
            step=3,
        ),
        req("set-value", Action(set_value=SetValue(target=ref_target, value="新值"))),
        req("invoke", Action(invoke=Invoke(target=query_target))),
        req(
            "precondition",
            Action(click=Click(target=ref_target, button="left", count=1)),
            precondition=Precondition(foreground_window_title=WindowTitleCondition(contains="设置")),
        ),
        req(
            "expect",
            Action(click=Click(target=ref_target, button="left", count=1)),
            expect=Expectation(element_appears=query, timeout_ms=1500),
        ),
        req(
            "idempotent-dry-run",
            Action(click=Click(target=ref_target, button="left", count=1)),
            idempotency_key="idem-1",
            dry_run=True,
        ),
        req(
            "text-visible",
            Action(click=Click(target=ref_target, button="left", count=1)),
            precondition=Precondition(text_visible=TextCondition(text="正在加载")),
            expect=Expectation(text_appears=TextCondition(text="已完成"), timeout_ms=2000),
        ),
    ]
    # 扩展到 150 条：在 20 个动作模板上变化会话/任务/步数/意图/幂等键/坐标等上下文字段。
    requests = list(base)
    for index in range(130):
        template = copy.deepcopy(base[index % len(base)])
        template.session_id = f"s-{1 + index % 20}"
        template.task_id = f"t-{1 + index % 15}"
        template.step = 1 + index % 50
        template.intent = f"conformance:variant-{index:03d}:{template.intent}"
        if index % 2 == 0:
            template.idempotency_key = f"idem-{index:03d}"
        else:
            template.idempotency_key = ""
        if index % 5 == 0:
            template.timeout_ms = 1000 + (index % 9) * 500
        else:
            template.timeout_ms = 5000
        requests.append(template)
    return requests


def main() -> None:
    requests = build_requests()
    assert len(requests) == 150
    json_items = [json.loads(request.to_json()) for request in requests]
    hex_items = [bytes(request).hex() for request in requests]
    out_dir = REPO_ROOT / "proto" / "conformance"
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "act_requests.json").write_text(
        json.dumps(json_items, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    (out_dir / "act_requests.hex.json").write_text(json.dumps(hex_items, indent=2) + "\n", encoding="utf-8")
    print(f"已生成 {len(requests)} 个对照动作到 {out_dir}")


if __name__ == "__main__":
    main()
