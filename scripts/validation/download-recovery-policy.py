"""Exercise the app's queue transition SQL using ordinary SQLite."""
import re
import sqlite3
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2] / 'src-tauri/src/downloads'


def statement(file, name):
    match = re.search(rf'const {name}: &str\s*=\s*"([^"]+)";', (ROOT / file).read_text('utf-8'))
    if not match:
        raise AssertionError(f'missing SQL transition: {name}')
    return match.group(1)


class RecoveryPolicy(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(':memory:')
        self.db.executescript("""
            CREATE TABLE jobs(id INTEGER PRIMARY KEY,status TEXT,cancel_cleanup INTEGER,
                              progress REAL, detail TEXT, updated_at TEXT);
            INSERT INTO jobs VALUES (1,'running',0,72.5,'',''),
                (2,'completed',0,100,'',''), (3,'failed',0,25,'',''),
                (4,'cancelled',0,99,'',''), (5,'deleting',1,12,'','');
        """)

    def tearDown(self):
        self.db.close()

    def job(self, id):
        return self.db.execute('SELECT status,cancel_cleanup,progress FROM jobs WHERE id=?', (id,)).fetchone()

    def test_schedule_stop_is_a_recoverable_pause(self):
        query = statement('scheduler.rs', 'PAUSE_SCHEDULED_JOB')
        self.db.execute(query, (1,))
        self.db.execute(query, (2,))
        self.assertEqual(self.job(1), ('paused', 0, 72.5))
        self.assertEqual(self.job(2), ('completed', 0, 100))

    def test_manual_stop_keeps_progress_unless_user_deletes_explicitly(self):
        query = statement('storage.rs', 'STOP_DOWNLOAD_JOB')
        self.db.execute(query, (0, 'stopped', 1, 0))
        self.db.execute(query, (1, 'delete', 3, 0))
        self.db.execute(query, (0, 'stopped', 5, 0))
        self.assertEqual(self.job(1), ('paused', 0, 72.5))
        self.assertEqual(self.job(3), ('cancelled', 1, 0))
        self.assertEqual(self.job(5), ('deleting', 1, 12))

    def test_explicit_deletion_tombstones_before_worker_cleanup(self):
        query = statement('storage.rs', 'STOP_DOWNLOAD_JOB')
        self.db.execute(query, (0, 'deleting', 1, 1))
        self.assertEqual(self.job(1), ('deleting', 0, 72.5))

    def test_clearing_history_cannot_unlink_a_partial_from_its_task(self):
        self.db.execute(statement('commands.rs', 'CLEAR_COMPLETED_HISTORY'))
        self.assertIsNone(self.job(2))
        self.assertEqual(self.job(3), ('failed', 0, 25))
        self.assertEqual(self.job(4), ('cancelled', 0, 99))


if __name__ == '__main__':
    unittest.main()
