#!/usr/bin/env python3
"""Isolated localhost lifecycle regression against a built FPK; no NAS management.

Run: python3 -I scripts/test-package-lifecycle.py /absolute/path/agker-VERSION-x86.fpk
Only this script's temporary home/var/app are writable; no Node downloads or APIs.
"""
import fcntl
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parent.parent
package = Path(sys.argv[1]).resolve()


def reserve_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


with tempfile.TemporaryDirectory(prefix='agker-lifecycle-') as temporary:
    base = Path(temporary)
    stage = base / 'unpacked'
    stage.mkdir()
    subprocess.run([sys.executable, '-I', str(root / 'scripts/check-package.py'), str(package), str(stage)], check=True)
    cmd = stage / 'outer/cmd'
    app = stage / 'app'
    var, home = base / 'var', base / 'home'
    env = {k: os.environ[k] for k in ('PATH', 'LANG') if k in os.environ}
    env.update(TRIM_APPDEST=str(app), TRIM_PKGVAR=str(var), TRIM_PKGHOME=str(home),
               AGKER_NODE_DOWNLOAD='0', AGKER_HOST='127.0.0.1', launcher_port=str(reserve_port()))

    def hook(name, *args, success=True, override=None):
        result = subprocess.run(['bash', str(cmd / name), *args], env=override or env,
                                capture_output=True, text=True, timeout=40)
        if success and result.returncode:
            raise AssertionError(f'{name}: exit={result.returncode}\n{result.stdout}\n{result.stderr}')
        if not success and result.returncode == 0:
            raise AssertionError(f'{name}: expected rejection')
        return result

    cleanup_envs = [env]
    try:
        hook('install_init')
        assert not var.exists(), 'preinstall must not create user data'
        hook('install_callback')
        assert env['launcher_port'] in (app / 'ui/config').read_text()
        (var / 'data/npm-global/bin').mkdir(parents=True)
        sentinel = var / 'data/npm-global/bin/fixture'
        sentinel.write_text('installed-agent-must-survive')
        hook('main', 'start')
        hook('main', 'status')
        hook('main', 'start')  # idempotent healthy start
        hook('main', 'stop')
        db = var / 'data/agker.db'
        with sqlite3.connect(db) as conn:
            conn.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('lifecycle-fixture','retained')")
        old_port = (var / 'port').read_text()
        hook('upgrade_init')
        backups = list((var / 'upgrade-backups').glob('pre-upgrade-*/agker.db'))
        assert len(backups) == 1
        with sqlite3.connect(backups[0]) as conn:
            assert conn.execute("SELECT value FROM settings WHERE key='lifecycle-fixture'").fetchone() == ('retained',)
        altered = dict(env, launcher_port=str(reserve_port()))
        hook('upgrade_callback', override=altered)
        assert (var / 'port').read_text() == old_port
        assert old_port.strip() in (app / 'ui/config').read_text(), 'entry must retain saved port, not wizard default'
        hook('main', 'start')
        hook('main', 'stop')
        with sqlite3.connect(db) as conn:
            assert conn.execute("SELECT value FROM settings WHERE key='lifecycle-fixture'").fetchone() == ('retained',)
        assert sentinel.read_text() == 'installed-agent-must-survive'
        # An active lock with a missing PID must fail closed, not copy a live DB.
        with (db.parent / '.gateway.lock').open('a') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            hook('upgrade_init', success=False)
        # Stale/recycled PID belonging to another executable is never signalled.
        unrelated = subprocess.Popen(['sleep', '30'])
        try:
            (var / 'agker.pid').write_text(str(unrelated.pid) + '\n')
            hook('main', 'stop')
            assert unrelated.poll() is None
        finally:
            unrelated.terminate()
            unrelated.wait(timeout=5)
        # Existing flat layout is reused in place, not silently migrated/copied.
        flat = base / 'flat'
        flat.mkdir()
        flat_db = flat / 'agker.db'
        shutil.copy2(db, flat_db)
        flat_env = dict(env, TRIM_PKGVAR=str(flat), launcher_port=str(reserve_port()))
        cleanup_envs.append(flat_env)
        hook('install_callback', override=flat_env)
        hook('main', 'start', override=flat_env)
        hook('main', 'stop', override=flat_env)
        assert not (flat / 'data/agker.db').exists()
        # Two populated layouts must not pick one silently.
        (flat / 'data').mkdir()
        shutil.copy2(flat_db, flat / 'data/agker.db')
        hook('upgrade_callback', success=False, override=flat_env)
        for name in ('uninstall_init', 'uninstall_callback'):
            hook(name)
        assert db.is_file() and sentinel.is_file(), 'uninstall hooks must never delete persistent data'
        print('PASS lifecycle: preinstall, start/status, idempotence, stop, data/npm preservation, backup, saved-port entry, busy-lock rejection, stale-PID protection, flat reuse, conflict rejection, uninstall retention')
        restart_env = {k: os.environ[k] for k in ('PATH', 'LANG') if k in os.environ}
        restart_env.update(AGKER_TEST_FIXTURE_CLI='1', AGKER_TEST_BINARY=str(app / 'server/bin/agker'),
                           AGKER_TEST_PUBLIC=str(app / 'server/dist'), AGKER_NODE_DOWNLOAD='0')
        subprocess.run(['node', str(root / 'tests/restart-recovery.mjs')], env=restart_env, check=True, timeout=45)
        print('PASS packaged binary: isolated forced-restart recovery (fixture, not daemon reattachment)')
    finally:
        # Kill only the process started with our own temp paths/PID file.
        for cleanup_env in cleanup_envs:
            subprocess.run(['bash', str(cmd / 'main'), 'stop'], env=cleanup_env, capture_output=True, timeout=30)
