#!/usr/bin/env python3
"""Validate the read-only rules.db before packaging or release uploads."""

import sqlite3
import sys
from pathlib import Path


REQUIRED_TABLES = {
    "region",
    "scene",
    "metric",
    "doc",
    "metric_page",
    "source_link",
    "metric_fts",
}
EXPECTED_COUNTS = {
    "region": 28,
    "scene": 74,
    "metric": 86,
    "doc": 30,
    "metric_page": 159,
    "source_link": 16,
    "metric_fts": 86,
}


def fail(message: str) -> None:
    print(f"validate-db: {message}", file=sys.stderr)
    raise SystemExit(1)


def main() -> int:
    if len(sys.argv) != 2:
        fail("usage: validate-db.py <rules.db>")

    path = Path(sys.argv[1])
    if not path.is_file():
        fail(f"database not found: {path}")
    if path.stat().st_size == 0:
        fail(f"database is empty: {path}")

    try:
        uri = f"file:{path.resolve().as_posix()}?mode=ro"
        db = sqlite3.connect(uri, uri=True)
    except sqlite3.Error as exc:
        fail(f"cannot open {path}: {exc}")

    try:
        check = db.execute("PRAGMA quick_check").fetchall()
        if [row[0] for row in check] != ["ok"]:
            fail(f"PRAGMA quick_check failed: {check}")

        tables = {
            row[0]
            for row in db.execute(
                "SELECT name FROM sqlite_master WHERE type IN ('table', 'view')"
            )
        }
        missing = sorted(REQUIRED_TABLES - tables)
        if missing:
            fail(f"missing required tables: {', '.join(missing)}")

        counts = {
            table: db.execute(f'SELECT COUNT(*) FROM "{table}"').fetchone()[0]
            for table in sorted(EXPECTED_COUNTS)
        }
        wrong = {
            table: (counts[table], expected)
            for table, expected in EXPECTED_COUNTS.items()
            if counts[table] != expected
        }
        if wrong:
            details = ", ".join(
                f"{table}={actual} (expected {expected})"
                for table, (actual, expected) in sorted(wrong.items())
            )
            fail(f"unexpected table counts: {details}")

        energies = {
            row[0]: row[1]
            for row in db.execute(
                "SELECT energy, COUNT(*) FROM region GROUP BY energy ORDER BY energy"
            )
        }
        if energies != {"pv": 14, "wind": 14}:
            fail(f"unexpected region energy split: {energies}")

        fts_count = db.execute("SELECT COUNT(*) FROM metric_fts_docsize").fetchone()[0]
        if fts_count != EXPECTED_COUNTS["metric_fts"]:
            fail(
                "metric_fts_docsize count mismatch: "
                f"{fts_count} != {EXPECTED_COUNTS['metric_fts']}"
            )

        hit = db.execute(
            "SELECT rowid FROM metric_fts WHERE metric_fts MATCH '\"光伏\"*' LIMIT 1"
        ).fetchone()
        if hit is None:
            fail("FTS smoke query returned no rows")
    except sqlite3.Error as exc:
        fail(f"SQLite validation error: {exc}")
    finally:
        db.close()

    print(f"validate-db: ok ({path}, {path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
