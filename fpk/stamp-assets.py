#!/usr/bin/env python3
"""Stamp staged local asset references; source dist stays read-only."""
import hashlib
import re
import sys
from pathlib import Path

root = Path(sys.argv[1]).resolve()
version = sys.argv[2]
files = sorted(p for p in root.rglob('*') if p.is_file())
digest = hashlib.sha256()
for p in files:
    digest.update(p.relative_to(root).as_posix().encode())
    digest.update(b'\0')
    digest.update(p.read_bytes())
stamp = version + '-' + digest.hexdigest()[:16]
# Handle HTML attributes, module imports, CSS url() and fetch strings alike;
# external/data URLs are never rewritten. Every matched local file must exist.
pattern = re.compile(r'''(["'])([^"'\s<>]+\.(?:js|mjs|css)(?:\?[^"'\s<>]*)?)(\1)''')
for p in files:
    if p.suffix not in ('.html', '.js', '.mjs', '.css'):
        continue
    def replace(match):
        url = match[2]
        if re.match(r'^[a-zA-Z][\w+.-]*:', url) or url.startswith('//'):
            return match[0]
        clean = url.split('?', 1)[0]
        target = (root / clean.lstrip('/') if clean.startswith('/') else p.parent / clean).resolve()
        if not target.is_relative_to(root) or not target.is_file():
            raise SystemExit(f'Missing or escaping local asset in {p}: {url}')
        return match[1] + clean + '?v=' + stamp + match[3]
    p.write_text(pattern.sub(replace, p.read_text()))
binary_hash = hashlib.sha256((root.parent / 'bin/agker').read_bytes()).hexdigest()
(root.parent / 'VERSION').write_text(version + '\n')
(root.parent / 'ASSET_STAMP').write_text(stamp + '\n')
(root.parent / 'build-info.json').write_text(
    __import__('json').dumps({'version': version, 'assetStamp': stamp, 'binarySha256': binary_hash}, indent=2) + '\n'
)
print('Asset stamp:', stamp)
