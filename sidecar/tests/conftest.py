"""Test fixtures.

Points the sidecar at a throw-away data directory so tests never touch the
user's real ~/.voice/ database or audio files.
"""

from __future__ import annotations

import os
import shutil
import tempfile
from pathlib import Path

import pytest


# Pytest imports test modules before session fixtures run.  Set VOICE_DATA at
# conftest import time so any module-level ``from app...`` import can never bind
# paths to the user's real ~/.voice directory.
_TEST_VOICE_DIR = Path(tempfile.mkdtemp(prefix="yawp-tests-"))
os.environ["VOICE_DATA"] = str(_TEST_VOICE_DIR)


@pytest.fixture(scope="session", autouse=True)
def _isolated_voice_dir():
    yield _TEST_VOICE_DIR
    shutil.rmtree(_TEST_VOICE_DIR, ignore_errors=True)


@pytest.fixture(autouse=True)
def _fresh_settings_file():
    """Prevent settings state and backups leaking between tests."""
    for name in ("settings.json", "settings.json.bak", "settings.json.tmp"):
        (_TEST_VOICE_DIR / name).unlink(missing_ok=True)
    try:
        from app import settings

        settings.invalidate_cache()
    except ImportError:
        pass
    yield
    for name in ("settings.json", "settings.json.bak", "settings.json.tmp"):
        (_TEST_VOICE_DIR / name).unlink(missing_ok=True)
    try:
        from app import settings

        settings.invalidate_cache()
    except ImportError:
        pass


@pytest.fixture
def fresh_db(_isolated_voice_dir):
    """Return the db module after pointing it at a fresh DB file. Each test
    that asserts row counts should request this fixture."""
    from app import config, db

    db_path = _isolated_voice_dir / f"notes-{os.urandom(4).hex()}.db"
    config.DB_PATH = db_path
    config.AUDIO_DIR = _isolated_voice_dir / "audio"
    config.AUDIO_DIR.mkdir(exist_ok=True)

    # Drop the thread-local connection cached from any previous test so the
    # next db.cursor() opens against the new DB_PATH.
    cached = getattr(db._local, "conn", None)
    if cached is not None:
        try:
            cached.close()
        except Exception:
            pass
        db._local.conn = None

    db.init_db()
    return db
