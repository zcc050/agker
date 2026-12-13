#!/usr/bin/env python3
"""Syntax-check HTML script blocks as modules; no browser or JS execution."""
from html.parser import HTMLParser
from pathlib import Path
import subprocess
import sys


class Scripts(HTMLParser):
    def __init__(self):
        super().__init__()
        self.active = False
        self.blocks = []
        self.text = []

    def handle_starttag(self, tag, attrs):
        if tag != "script":
            return
        attrs = dict(attrs)
        self.active = "src" not in attrs and attrs.get("type", "") in (
            "", "module", "text/javascript", "application/javascript"
        )
        self.text = []

    def handle_data(self, data):
        if self.active:
            self.text.append(data)

    def handle_endtag(self, tag):
        if tag == "script" and self.active:
            self.blocks.append("".join(self.text))
            self.active = False


count = 0
for root in sys.argv[1:]:
    for path in sorted(Path(root).rglob("*.html")):
        parser = Scripts()
        parser.feed(path.read_text())
        for block in parser.blocks:
            result = subprocess.run(["node", "--input-type=module", "--check"], input=block, text=True, capture_output=True)
            if result.returncode:
                sys.exit(f"{path}: inline JS syntax error\n{result.stderr}")
            count += 1
print(f"Inline script blocks checked: {count}")
