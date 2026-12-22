"""Bounded, durable reconciliation of the manager's local Codekarl inbox."""

from __future__ import annotations

import json
import sqlite3
import uuid
from collections import Counter
from collections.abc import Iterator
from itertools import islice
from typing import NamedTuple, TypedDict, cast

from codekarl_chat import (
    Entry,
    Inbox,
    ProjectSettings,
    Routing,
    is_outstanding,
    load_entry,
    load_routing,
    message_kind,
)

PAGE_SIZE = 50
COMPLETIONS = {"done", "declined", "answer"}

# A rowid in the original messages table is usable for the one-time backfill, but
# SQLite may renumber it during VACUUM. An explicit INTEGER PRIMARY KEY is stable.
SCHEMA = """
BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS reconcile_sequence (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    message TEXT NOT NULL UNIQUE);
INSERT INTO reconcile_sequence(message)
    SELECT id FROM messages WHERE NOT EXISTS (
        SELECT 1 FROM reconcile_sequence WHERE message=messages.id
    ) ORDER BY rowid;
CREATE TRIGGER IF NOT EXISTS reconcile_ingest AFTER INSERT ON messages BEGIN
    INSERT INTO reconcile_sequence(message) VALUES (NEW.id);
END;
CREATE TABLE IF NOT EXISTS reconcile_checkpoint (
    id INTEGER PRIMARY KEY CHECK (id=1), through INTEGER NOT NULL, migration TEXT);
CREATE TABLE IF NOT EXISTS reconcile_handled (seq INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS reconcile_pages (
    token TEXT PRIMARY KEY, parent TEXT, phase TEXT NOT NULL,
    position INTEGER NOT NULL, more INTEGER NOT NULL, delivered TEXT NOT NULL,
    outstanding_count INTEGER NOT NULL);
COMMIT;
"""

JOINED = """
    SELECT s.seq, s.message, m.payload, m.routing, i.state
    FROM reconcile_sequence s JOIN messages m ON m.id=s.message
    LEFT JOIN inbox i ON i.message=s.message AND i.recipient=?
"""
EVIDENCED = """
    SELECT message FROM events WHERE recipient=? AND state='acknowledged'
        AND detail='claimed locally before execution'
    UNION
    SELECT r.message FROM responses r LEFT JOIN messages reply ON reply.id=r.event
    WHERE r.sender=? AND (
        (reply.id IS NULL AND r.state='acknowledged')
        OR (json_extract(reply.payload,'$.verified')=1
            AND json_extract(reply.payload,'$.channel')=? COLLATE NOCASE
            AND json_extract(reply.payload,'$.from')=? COLLATE NOCASE
            AND json_extract(reply.payload,'$.reply_to')=r.message)
    )
"""


class Item(TypedDict):
    message: str
    payload: Entry
    routing: Routing
    outstanding: bool


class Page(TypedDict):
    items: list[Item]
    advance: str | None
    continuation: str | None


class Cursor(NamedTuple):
    parent: str | None
    phase: str
    position: int


class Message(NamedTuple):
    seq: int
    mid: str
    payload: Entry
    routing: Routing
    outstanding: bool


def _message(row: sqlite3.Row) -> Message:
    seq, mid, text, route, state = row
    payload = load_entry(json.loads(text), f"message {mid} payload")
    routing = load_routing(json.loads(route), f"message {mid} routing")
    return Message(
        seq, mid, payload, routing, state is not None and is_outstanding(state, payload, routing)
    )


class Reconciliation:
    def __init__(self, inbox: Inbox, policy: ProjectSettings) -> None:
        self.inbox = inbox
        self.manager = policy["manager"]
        self.channel = policy["channel"].lower()
        with inbox.connect() as db:
            if not db.execute(
                "SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='reconcile_ingest'"
            ).fetchone():
                db.executescript(SCHEMA)
            if db.execute("SELECT 1 FROM reconcile_checkpoint WHERE id=1").fetchone() is None:
                # A lost checkpoint has no proven handled boundary. Keep the
                # ingestion sequence, but invalidate the old progress and tokens.
                db.execute("BEGIN IMMEDIATE")
                restored = db.execute(
                    "INSERT OR IGNORE INTO reconcile_checkpoint(id,through) VALUES (1,0)"
                )
                if restored.rowcount:
                    db.execute("DELETE FROM reconcile_handled")
                    db.execute("DELETE FROM reconcile_pages")

    def _kind(self, message: Message) -> str | None:
        payload = message.payload
        role = message.routing["role"]
        if not payload.get("verified") or payload["channel"].lower() != self.channel:
            return None
        if role in {"owner", "assistant"}:
            return role
        kind = message_kind(payload["text"])
        return kind if role not in {"bridge", "untrusted"} and kind in COMPLETIONS else None

    @staticmethod
    def _checkpoint(db: sqlite3.Connection) -> int:
        return int(db.execute("SELECT through FROM reconcile_checkpoint WHERE id=1").fetchone()[0])

    @staticmethod
    def _cursor(db: sqlite3.Connection, token: str | None) -> Cursor:
        if token is None:
            return Cursor(None, "outstanding", 0)
        row = db.execute(
            "SELECT token,phase,position FROM reconcile_pages WHERE token=? AND more=1",
            (token,),
        ).fetchone()
        if row is None:
            raise ValueError("Unknown reconciliation continuation")
        return Cursor(*row)

    def _items(self, db: sqlite3.Connection, cursor: Cursor) -> Iterator[tuple[str, Message]]:
        # Keep the IDs delivered in the outstanding phase even if an item was finished
        # between pages. It must not reappear when the same traversal reaches its history.
        seen = {
            int(row[0])
            for row in db.execute(
                """WITH RECURSIVE ancestors(token,parent,delivered,outstanding_count) AS (
                       SELECT token,parent,delivered,outstanding_count
                           FROM reconcile_pages WHERE token=?
                       UNION ALL
                       SELECT p.token,p.parent,p.delivered,p.outstanding_count
                           FROM reconcile_pages p JOIN ancestors a ON p.token=a.parent
                   )
                   SELECT entry.value FROM ancestors p, json_each(p.delivered) entry
                   WHERE entry.key < p.outstanding_count""",
                (cursor.parent,),
            )
        }
        if cursor.phase == "outstanding":
            for row in db.execute(
                JOINED + "WHERE i.state IS NOT NULL AND s.seq>? ORDER BY s.seq",
                (self.manager, cursor.position),
            ):
                message = _message(row)
                if message.outstanding and message.seq not in seen:
                    seen.add(message.seq)
                    yield "outstanding", message
        start = cursor.position if cursor.phase == "history" else 0
        for message in self._unhandled(db, max(start, self._checkpoint(db))):
            if message.seq not in seen and (message.outstanding or self._kind(message)):
                yield "history", message

    def _unhandled(
        self, db: sqlite3.Connection, start: int, end: int | None = None
    ) -> Iterator[Message]:
        yield from map(
            _message,
            db.execute(
                JOINED
                + """
                WHERE s.seq>? AND s.seq<=coalesce(?, (SELECT max(seq) FROM reconcile_sequence))
                    AND NOT EXISTS (SELECT 1 FROM reconcile_handled h WHERE h.seq=s.seq)
                ORDER BY s.seq
                """,
                (self.manager, start, end),
            ),
        )

    def page(self, continuation: str | None) -> Page:
        with self.inbox.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            cursor = self._cursor(db, continuation)
            entries = list(islice(self._items(db, cursor), PAGE_SIZE + 1))
            if not entries:
                return {"items": [], "advance": None, "continuation": None}
            more = len(entries) > PAGE_SIZE
            delivered = entries[:PAGE_SIZE]
            token = uuid.uuid4().hex
            phase, last = delivered[-1]
            db.execute(
                "INSERT INTO reconcile_pages VALUES (?,?,?,?,?,?,?)",
                (
                    token,
                    cursor.parent,
                    phase,
                    last.seq,
                    more,
                    json.dumps([message.seq for _, message in delivered]),
                    sum(part == "outstanding" for part, _ in delivered),
                ),
            )
            return {
                "items": [
                    {
                        "message": m.mid,
                        "payload": m.payload,
                        "routing": m.routing,
                        "outstanding": m.outstanding,
                    }
                    for _, m in delivered
                ],
                "advance": token,
                "continuation": token if more else None,
            }

    def _compact(self, db: sqlite3.Connection, upper: int) -> int:
        # Quiet rows have no history obligation. Outstanding-only rows stay
        # discoverable through the independent inbox lifecycle.
        through = self._checkpoint(db)
        if upper <= through:
            return through
        for message in self._unhandled(db, through, upper):
            if self._kind(message):
                upper = message.seq - 1
                break
        db.execute("UPDATE reconcile_checkpoint SET through=? WHERE id=1", (upper,))
        db.execute("DELETE FROM reconcile_handled WHERE seq<=?", (upper,))
        return upper

    def advance(self, token: str) -> dict[str, int]:
        with self.inbox.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            row = db.execute(
                "SELECT delivered FROM reconcile_pages WHERE token=?", (token,)
            ).fetchone()
            if row is None:
                raise ValueError("Unknown reconciliation advance token")
            delivered = cast(list[int], json.loads(row[0]))
            through = self._checkpoint(db)
            db.executemany(
                "INSERT OR IGNORE INTO reconcile_handled VALUES (?)",
                ((seq,) for seq in delivered if seq > through),
            )
            return {"delivered": len(delivered), "checkpoint": self._compact(db, max(delivered))}

    def migrate(self) -> dict[str, object]:
        with self.inbox.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            row = db.execute(
                "SELECT through,migration FROM reconcile_checkpoint WHERE id=1"
            ).fetchone()
            through, previous = row
            if previous is not None:
                return cast(dict[str, object], json.loads(previous))
            result = self._migration_counts(db, through)
            upper = db.execute("SELECT coalesce(max(seq),0) FROM reconcile_sequence").fetchone()[0]
            self._compact(db, upper)
            db.execute(
                "UPDATE reconcile_checkpoint SET migration=? WHERE id=1", (json.dumps(result),)
            )
            return result

    def _migration_counts(self, db: sqlite3.Connection, through: int) -> dict[str, object]:
        proven = {
            row[0]
            for row in db.execute(
                EVIDENCED, (self.manager, self.manager, self.channel, self.manager)
            )
        }
        handled: Counter[str] = Counter()
        retained: Counter[str] = Counter()
        for message in map(_message, db.execute(JOINED + "ORDER BY s.seq", (self.manager,))):
            kind = self._kind(message) or ("outstanding" if message.outstanding else None)
            if kind is None:
                continue
            if message.mid in proven:
                handled[kind] += 1
                if message.seq > through:
                    db.execute("INSERT OR IGNORE INTO reconcile_handled VALUES (?)", (message.seq,))
            else:
                retained[kind] += 1
        return {
            "handled": handled.total(),
            "retained": retained.total(),
            "by_kind": {
                kind: {"handled": handled[kind], "retained": retained[kind]}
                for kind in sorted(handled.keys() | retained.keys())
            },
        }
