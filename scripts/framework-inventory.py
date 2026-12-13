#!/usr/bin/env python3
"""Read-only framework metrics; counts measure source shape, not feature parity."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

root = Path(__file__).resolve().parent.parent
if len(sys.argv) != 2:
    sys.exit('Usage: python3 -I scripts/framework-inventory.py /path/to/antumi-source')
original = Path(sys.argv[1]).resolve()
if not (original / 'packages/protocol/src/rpc.ts').is_file():
    sys.exit('Expected an Antumi source checkout containing packages/protocol/src/rpc.ts')
print('Inventory roots:', root, original)
for project, base, extensions in (
    ('Antumi', original / 'packages', {'.ts', '.tsx', '.mjs', '.js'}),
    ('Agker', root / 'crates', {'.rs'}),
):
    for module in sorted(base.iterdir()):
        src = module / 'src'
        if not src.is_dir():
            continue
        files = [p for p in src.rglob('*') if p.is_file() and p.suffix in extensions]
        tests = [p for p in files if re.search(r'(?:\.test\.|_tests\.)', p.name)]
        production = [p for p in files if p not in tests]
        sizes = [(len(p.read_text(errors='replace').splitlines()), str(p.relative_to(base))) for p in files]
        print(json.dumps({'project': project, 'module': module.name, 'files': len(files),
                          'lines': sum(n for n, _ in sizes), 'test_files': len(tests),
                          'non_test_named_files': len(production), 'largest': sorted(sizes, reverse=True)[:3]}, ensure_ascii=False))

rpc = original / 'packages/protocol/src/rpc.ts'
mode = None
counts = Counter()
domains = {'requests': set(), 'notifications': set()}
for line in rpc.read_text().splitlines():
    if line.startswith('export const rpcMethods = {'):
        mode = 'requests'
    elif line.startswith('export const rpcNotifications = {'):
        mode = 'notifications'
    elif line.startswith('export type RpcMethod'):
        mode = None
    if mode and (match := re.match(r"  '([^']+)':", line)):
        counts[mode] += 1
        domains[mode].add(match[1].split('.')[0])
print('Antumi rpc.ts:', dict(counts), 'domains=', {k: len(v) for k, v in domains.items()}, 'sha256=', hashlib.sha256(rpc.read_bytes()).hexdigest())
# Match method *arms* only, before each file's test module. Do not count provider
# enum arms, test strings or notifications as callable RPCs.
def braced(source, opening):
    depth = 0
    for index in range(opening, len(source)):
        depth += source[index] == '{'
        depth -= source[index] == '}'
        if depth == 0:
            return source[opening:index + 1]
    return source[opening:]

names = set()
for path in (root / 'crates/agker-web/src').glob('*.rs'):
    if 'test' in path.name:
        continue
    source = path.read_text().split('#[cfg(test)]\nmod ')[0]
    names.update(re.findall(r'if method == "([\w.]+)"', source))
    # Method dispatch is both a `match method {` block and `matches!(method, ...)`
    # lists split over many lines. Scan only those action blocks, not handles(),
    # JSON event names (chat.event) or provider configuration keys (provider.kind).
    for marker in ('match method {', 'matches!(\n        method,', 'matches!(method,'):
        start = source.find(marker)
        while start >= 0:
            opening = source.find('{', start)
            if opening < 0:
                break
            names.update(re.findall(r'"([\w]+\.[\w.]+)"', braced(source, opening)))
            start = source.find(marker, opening + 1)
    for arm in re.findall(r'^\s*((?:"[\w.]+"\s*\|\s*)*"[\w.]+")\s*=>', source, re.M):
        names.update(n for n in re.findall(r'"([\w.]+)"', arm) if '.' in n)
registry = root / 'crates/agker-protocol/src/methods.rs'
registered = re.findall(r'pub const \w+: &str = "([\w.]+)";', registry.read_text()) if registry.exists() else []
names.update(registered)
print('Agker statically declared RPC candidates:', len(names), sorted(names))
print('Agker registry constants:', len(registered), registered)
print('NOTE: candidate names are not contract/handler/feature compatibility; inspect dispatcher and fixtures.')
for project, paths in (('Agker', (root / 'crates/agker-store/src').glob('*.rs')),
                       ('Antumi', [original / 'packages/core/src/task-store.ts'])):
    text = '\n'.join(p.read_text() for p in paths)
    print(project, 'CREATE TABLE names', sorted(set(re.findall(r'CREATE TABLE(?: IF NOT EXISTS)? (\w+)', text))))
for relative in ('crates/agker-agentd/src/lib.rs', 'crates/agker-agentd/src/supervisor.rs', 'crates/agker-protocol/src/lib.rs', 'crates/agker-protocol/src/methods.rs', 'crates/agker-store/src/lib.rs', 'crates/agker-web/src/main.rs', 'dist/index.html'):
    path = root / relative
    print('snapshot', relative, 'sha256=', hashlib.sha256(path.read_bytes()).hexdigest())
