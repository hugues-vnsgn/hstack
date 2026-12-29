"""What benny remembers about each Slack report, in one SQLite file per project, and the errors its scripts share."""
from __future__ import annotations

from collections.abc import Iterator
from contextlib import closing, contextmanager
from dataclasses import dataclass, fields, replace
from enum import StrEnum
from pathlib import Path
import sqlite3

SCHEMA_VERSION = 1


class Refused(Exception):
    """Nothing was started, because the config, the report or this machine does not fit. Exit code 2."""


class NoVerdict(Exception):
    """The run ended without an answer that can be used. Exit code 1."""


class Unfinished(Exception):
    """Slack or the tracker did not take or show what the run needs. The same command can go on later. Exit code 1."""


class State(StrEnum):
    JUDGED = "judged"
    TICKET_INTENDED = "ticket_intended"
    TICKETED = "ticketed"
    REPLY_INTENDED = "reply_intended"
    REPLIED = "replied"
    UNDO_INTENDED = "undo_intended"
    UNDONE = "undone"


# The only place that allows a change of state. An intent repeats itself when a later run sends again.
MOVES = {
    State.JUDGED: {State.JUDGED, State.TICKET_INTENDED, State.REPLY_INTENDED},
    State.TICKET_INTENDED: {State.TICKET_INTENDED, State.TICKETED, State.JUDGED},
    State.TICKETED: {State.REPLY_INTENDED, State.REPLIED, State.UNDO_INTENDED},  # Another run can reply.
    State.REPLY_INTENDED: {State.REPLY_INTENDED, State.REPLIED, State.UNDO_INTENDED},
    State.UNDO_INTENDED: {State.UNDO_INTENDED, State.UNDONE},
    State.UNDONE: {State.JUDGED},
    State.REPLIED: set(),
}


@dataclass(frozen=True)
class Report:
    """One row. Its key is (team, channel, ts), where ts is the first message of the thread."""
    team: str
    channel: str
    ts: str
    permalink: str
    state: State
    key: str  # Random and hidden in the ticket, so that a later run can find the ticket.
    run: str
    verdict: str  # JSON
    judged_at: int
    ticket_url: str = ""  # Only a ticket that this report created.
    reply_ts: str = ""
    intent_at: int = 0
    certain: int = 1  # 0 while the last write may still land.
    reason: str = ""

    @property
    def verdict_id(self) -> str:
        return Path(self.run).name


COLUMNS = tuple(field.name for field in fields(Report))
STATES = ", ".join(f"'{state}'" for state in State)
CREATE = f"""
CREATE TABLE reports (
  team TEXT NOT NULL,
  channel TEXT NOT NULL,
  ts TEXT NOT NULL CHECK (ts <> ''),
  permalink TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ({STATES})),
  key TEXT NOT NULL UNIQUE,
  run TEXT NOT NULL,
  verdict TEXT NOT NULL,
  judged_at INTEGER NOT NULL,
  ticket_url TEXT NOT NULL,
  reply_ts TEXT NOT NULL,
  intent_at INTEGER NOT NULL,
  certain INTEGER NOT NULL CHECK (certain IN (0, 1)),
  reason TEXT NOT NULL,
  PRIMARY KEY (team, channel, ts)
) STRICT
"""


class Store:
    """Each change is one statement, which SQLite commits before it returns."""

    def __init__(self, folder: Path) -> None:
        self.db = sqlite3.connect(folder / "reports.sqlite", isolation_level=None)
        self.db.execute("BEGIN IMMEDIATE")
        [version] = self.db.execute("PRAGMA user_version").fetchone()
        if version == 0:
            self.db.execute(CREATE)
            self.db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
        self.db.execute("COMMIT")
        if version not in (0, SCHEMA_VERSION):
            self.db.close()
            raise Refused(f"{folder / 'reports.sqlite'} has version {version}, and this hStack knows only "
                          f"{SCHEMA_VERSION}")

    def close(self) -> None:
        self.db.close()

    def get(self, team: str, channel: str, ts: str) -> Report | None:
        found = self._select("WHERE team = ? AND channel = ? AND ts = ?", team, channel, ts)
        return found[0] if found else None

    def all(self) -> list[Report]:
        return self._select("ORDER BY judged_at, team, channel, ts")

    def judge(self, new: Report) -> None:
        """Save a verdict. It replaces an older one only where MOVES allows it."""
        old = self.get(new.team, new.channel, new.ts)
        if old:
            check_move(old.state, State.JUDGED)
        self.db.execute(f"INSERT OR REPLACE INTO reports ({', '.join(COLUMNS)}) "
                        f"VALUES ({', '.join('?' for _ in COLUMNS)})", [getattr(new, name) for name in COLUMNS])

    def move(self, report: Report, state: State, **changes: str | int) -> Report:
        check_move(report.state, state)
        return self._update(report, {"state": state, **changes})

    def note(self, report: Report, reason: str) -> Report:
        return self._update(report, {"reason": reason})

    def _update(self, report: Report, changes: dict[str, str | int]) -> Report:
        done = self.db.execute(
            f"UPDATE reports SET {', '.join(f'{name} = ?' for name in changes)} "
            "WHERE team = ? AND channel = ? AND ts = ? AND state = ?",
            [*changes.values(), report.team, report.channel, report.ts, report.state])
        if done.rowcount != 1:
            raise RuntimeError(f"the report {report.permalink} is no longer {report.state}")
        found = self.get(report.team, report.channel, report.ts)
        assert found
        return found

    def _select(self, rest: str, *values: str) -> list[Report]:
        rows = self.db.execute(f"SELECT {', '.join(COLUMNS)} FROM reports {rest}", values)
        return [replace(found := Report(*row), state=State(found.state)) for row in rows]


def check_move(old: State, new: State) -> None:
    if new not in MOVES[old]:
        raise RuntimeError(f"a report cannot go from {old} to {new}")


@contextmanager
def alone(folder: Path) -> Iterator[None]:
    """One run at a time for the project. The system drops the lock when the process dies."""
    try:
        folder.mkdir(parents=True, exist_ok=True)
        lock = sqlite3.connect(folder / "lock.sqlite", isolation_level=None, timeout=0)
    except (OSError, sqlite3.Error) as error:
        raise Refused(f"cannot use the folder {folder}: {error}") from None
    with closing(lock):
        try:
            lock.execute("BEGIN EXCLUSIVE")
        except sqlite3.Error as error:
            if error.sqlite_errorcode == sqlite3.SQLITE_BUSY:
                raise Refused(f"another benny.py works on the reports in {folder}. Wait until it ends") from None
            raise Refused(f"cannot use the folder {folder}: {error}") from None
        yield


@contextmanager
def open_store(folder: Path) -> Iterator[Store]:
    """The project's reports from Slack, for one run at a time."""
    with alone(folder):
        try:
            store = Store(folder)
        except sqlite3.Error as error:
            raise Refused(f"cannot use the reports in {folder}: {error}") from None
        with closing(store):
            yield store


def read_reports(folder: Path) -> list[Report]:
    """Every report of the project. It takes no lock, so it also answers while a triage runs."""
    file = folder / "reports.sqlite"
    if not file.exists():
        return []
    try:
        with closing(Store(folder)) as store:
            return store.all()
    except sqlite3.Error as error:
        raise Refused(f"cannot read {file}: {error}") from None
