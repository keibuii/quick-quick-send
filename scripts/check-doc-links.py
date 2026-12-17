#!/usr/bin/env python3
"""Check that relative Markdown links and #anchors resolve (GitHub-style anchors).

Usage: python3 scripts/check-doc-links.py  (from the repo root); exits 1 on broken links.
"""

import os
import re
import sys

SKIP_DIRS = {".git", "target", "node_modules"}


def anchors(path: str) -> set[str]:
    out, in_code = set(), False
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("```"):
                in_code = not in_code
            m = None if in_code else re.match(r"^(#+)\s+(.*)", line)
            if m:
                text = re.sub(r"[^\w\- ]", "", m.group(2).strip().lower())
                out.add(text.replace(" ", "-"))
    return out


def main() -> int:
    broken = []
    for root, dirs, files in os.walk("."):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        for name in files:
            if not name.endswith(".md"):
                continue
            path = os.path.join(root, name)
            with open(path, encoding="utf-8") as f:
                text = re.sub(r"```.*?```", "", f.read(), flags=re.S)
            for link in re.findall(r"\]\(([^)\s]+)\)", text):
                if re.match(r"^[a-z]+:", link):
                    continue
                target, _, anchor = link.partition("#")
                target_path = os.path.normpath(os.path.join(root, target)) if target else path
                if not os.path.exists(target_path):
                    broken.append(f"{path}: {link} (missing file)")
                elif anchor and target_path.endswith(".md") and anchor not in anchors(target_path):
                    broken.append(f"{path}: {link} (missing anchor)")
    for b in broken:
        print(b)
    print("all links ok" if not broken else f"{len(broken)} broken link(s)")
    return 1 if broken else 0


if __name__ == "__main__":
    sys.exit(main())
