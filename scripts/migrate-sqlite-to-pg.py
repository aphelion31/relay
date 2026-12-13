#!/usr/bin/env python3
# Purpose: Copy a legacy Relay SQLite channel into PostgreSQL without modifying the source.
# Caller: Operators migrating a legacy DOKU channel.
# Dependencies: Python 3, sqlite3 and psycopg 3 (pip install psycopg[binary]).
# Main functions: main.
# Side effects: Inserts missing rows into one existing PostgreSQL channel schema.

import argparse
import pathlib
import re
import sqlite3
import sys


def main():
    parser = argparse.ArgumentParser(description="Copy a legacy Relay SQLite channel into an initialized PostgreSQL schema")
    parser.add_argument("sqlite_file", type=pathlib.Path)
    parser.add_argument("--channel", required=True, help="Destination schema, e.g. doku_sandbox")
    parser.add_argument("--database-url", required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9_]{1,63}", args.channel):
        parser.error("Invalid channel schema")
    try:
        import psycopg
        from psycopg import sql
    except ImportError:
        sys.exit("Install psycopg 3: pip install 'psycopg[binary]'")
    uri = args.sqlite_file.resolve(strict=True).as_uri() + "?mode=ro"
    tables = ("destinations", "destination_versions", "events", "deliveries")
    booleans = {"active", "has_bearer", "cancel_after_attempt"}
    counts = {}
    try:
        with sqlite3.connect(uri, uri=True) as source, psycopg.connect(args.database_url) as target:
            with target.cursor() as cur:
                for table in tables:
                    cols = [row[1] for row in source.execute(f'PRAGMA table_info("{table}")')]
                    if not cols:
                        raise ValueError(f"Missing legacy table: {table}")
                    cur.execute("SELECT column_name FROM information_schema.columns WHERE table_schema = %s AND table_name = %s", (args.channel, table))
                    available = {row[0] for row in cur.fetchall()}
                    if not available or not set(cols) <= available:
                        raise ValueError(f"Incompatible destination table: {table}")
                    query = sql.SQL("INSERT INTO {}.{} ({}) VALUES ({}) ON CONFLICT DO NOTHING").format(
                        sql.Identifier(args.channel), sql.Identifier(table),
                        sql.SQL(", ").join(map(sql.Identifier, cols)),
                        sql.SQL(", ").join(sql.Placeholder() for _ in cols),
                    )
                    inserted = 0
                    for row in source.execute(f'SELECT * FROM "{table}"'):
                        values = [bool(value) if name in booleans and value is not None else value for name, value in zip(cols, row)]
                        cur.execute(query, values)
                        inserted += cur.rowcount
                    counts[table] = inserted
        for table, count in counts.items():
            print(f"{table}: {count}")
    except (sqlite3.Error, psycopg.Error, OSError, ValueError) as exc:
        # Database exceptions can contain values or connection details.
        sys.exit(f"Migration failed ({type(exc).__name__}); no rows committed")


if __name__ == "__main__":
    main()
