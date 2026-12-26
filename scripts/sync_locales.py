#!/usr/bin/env python3
"""Generate locales/ui.yml directly from PortView's original locale JSON files.

Usage:
    python3 -I scripts/sync_locales.py <portview_src_locales_dir> <output_ui_yml>
"""

import json
import re
import sys
from pathlib import Path

PLACEHOLDER = re.compile(r"\{([a-zA-Z_][a-zA-Z0-9_]*)\}")


def convert_placeholders(value: str) -> str:
    # Preserve WebView's "%{...}" if ever present while converting Vue-i18n "{name}".
    return PLACEHOLDER.sub(lambda m: "%{" + m.group(1) + "}", value)


def yaml_string(value: str) -> str:
    # JSON string escaping is valid double-quoted YAML scalar syntax, and keeps
    # trailing spaces (such as en statusBar.sessionTotal == "Total ") intact.
    return json.dumps(value, ensure_ascii=False)


def emit_node(node, indent: int, lines: list[str]) -> None:
    pad = " " * indent
    for key, value in node.items():
        if isinstance(value, dict) and set(value.keys()) == {"zh", "en"}:
            lines.append(f"{pad}{key}:")
            lines.append(f"{pad}  zh: {yaml_string(value['zh'])}")
            lines.append(f"{pad}  en: {yaml_string(value['en'])}")
        elif isinstance(value, dict):
            lines.append(f"{pad}{key}:")
            emit_node(value, indent + 2, lines)
        else:
            raise AssertionError(f"Unexpected scalar at {key}: {value!r}")


def build_tree(zh: dict, en: dict, path: str = "") -> dict:
    out = {}
    keys = list(zh.keys())
    if set(keys) != set(en.keys()):
        raise AssertionError(f"Locale key mismatch at {path or '<root>'}")
    for key in keys:
        zv = zh[key]
        ev = en[key]
        full = f"{path}.{key}" if path else key
        if isinstance(zv, dict):
            if not isinstance(ev, dict):
                raise AssertionError(f"Type mismatch at {full}")
            out[key] = build_tree(zv, ev, full)
        else:
            if not isinstance(ev, str):
                raise AssertionError(f"Type mismatch at {full}")
            out[key] = {"zh": convert_placeholders(str(zv)), "en": convert_placeholders(ev)}
    return out


def main() -> None:
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    src = Path(sys.argv[1])
    dst = Path(sys.argv[2])
    zh = json.loads((src / "zh-CN.json").read_text(encoding="utf-8"))
    en = json.loads((src / "en-US.json").read_text(encoding="utf-8"))
    tree = build_tree(zh, en)
    lines = ["_version: 2"]
    emit_node(tree, 0, lines)
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Wrote {dst} ({len(lines) - 1} YAML lines)")


if __name__ == "__main__":
    main()
