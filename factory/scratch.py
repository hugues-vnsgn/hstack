"""The temporary folders of one run, recorded so that a later process can remove them.

`kill -9` ends a process before it can clean up. So a run names each folder in its own
`runs/<run_id>` before it makes the folder, and a later process of the run removes what is named
there. The caller holds the repo lock, so only one process at a time works on a run.
"""

import contextlib
import json
import logging
import os
import re
import secrets
import shutil
import tempfile
import time
from collections.abc import Iterable, Iterator
from contextvars import ContextVar
from pathlib import Path
from typing import Literal, get_args

REMOVE_WAIT_S = 10.0

# `hst-` and 8 characters, then a folder with 8 characters, is as long as the
# `hstack-tier1-` folder with 8 characters was. A Unix socket below it has a limit of 103.
Prefix = Literal["hst-", "hstack-holdout-", ".work-"]
_NAME = re.compile(rf"(?:{'|'.join(map(re.escape, get_args(Prefix)))})[0-9a-f]{{8}}")
_LOG = logging.getLogger(__name__)


class RunScratch:
    def __init__(self, hstack_home: Path, run_id: str) -> None:
        run_dir = hstack_home / "runs" / run_id
        self.child = run_dir / "command.child"
        self._record = run_dir / "temporary-folders.json"
        self._folder: Path | None = None
        self._claimed: list[Path] = []

    def folder(self) -> Path:
        if self._folder is None:
            self._folder = self.claim(Path(tempfile.gettempdir()), "hst-")
        return self._folder

    def claim(self, parent: Path, prefix: Prefix) -> Path:
        recorded = self._recorded()
        while True:
            folder = parent / f"{prefix}{secrets.token_hex(4)}"
            self._save([*recorded, folder])
            try:
                folder.mkdir(mode=0o700)
            except FileExistsError:
                continue
            self._claimed.append(folder)
            return folder

    def discard(self, folders: Iterable[Path]) -> None:
        gone: set[Path] = set()
        for folder in folders:
            if _remove(folder):
                gone.add(folder)
            else:
                _LOG.warning("cannot remove the temporary folder %s", folder)
        self._save([folder for folder in self._recorded() if folder not in gone])

    def discard_claimed(self) -> None:
        if self._claimed:
            self.discard(self._claimed)

    def discard_recorded(self) -> None:
        if recorded := self._recorded():
            self.discard(recorded)

    def _recorded(self) -> list[Path]:
        try:
            raw = json.loads(self._record.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return []
        items = raw if isinstance(raw, list) else []
        paths = [Path(item) for item in items if isinstance(item, str)]
        return [path for path in paths if path.is_absolute() and _NAME.fullmatch(path.name)]

    def _save(self, folders: list[Path]) -> None:
        if folders:
            _write(self._record, json.dumps([str(folder) for folder in folders]))
        else:
            self._record.unlink(missing_ok=True)


_ACTIVE: ContextVar[RunScratch | None] = ContextVar("run_scratch", default=None)


@contextlib.contextmanager
def run_scratch(hstack_home: Path, run_id: str) -> Iterator[None]:
    """Give the run its own temporary folder, and remove what this process made at the end."""
    scratch = RunScratch(hstack_home, run_id)
    token = _ACTIVE.set(scratch)
    try:
        yield
    finally:
        _ACTIVE.reset(token)
        scratch.discard_claimed()


def run_folder() -> Path | None:
    """The folder that holds the temporary folders of the active run, or None outside a run."""
    active = _ACTIVE.get()
    return None if active is None else active.folder()


@contextlib.contextmanager
def recorded_folder(parent: Path, prefix: Prefix) -> Iterator[Path]:
    """A folder outside the folder of the active run, that only this run records."""
    active = _ACTIVE.get()
    if active is None:
        raise RuntimeError(f"a {prefix} folder needs an active run")
    folder = active.claim(parent, prefix)
    try:
        yield folder
    finally:
        active.discard([folder])


def record_command(pid: int, name: str) -> None:
    """Name the running command of the active run, so that a later process can stop it."""
    active = _ACTIVE.get()
    if active is not None:
        _write(active.child, json.dumps({"pid": pid, "cli": name, "started": time.time()}))


def beat_command() -> None:
    """Record that hStack still waits for the running command of the active run."""
    active = _ACTIVE.get()
    if active is not None:
        with contextlib.suppress(OSError):
            os.utime(active.child)


def forget_command() -> None:
    active = _ACTIVE.get()
    if active is not None:
        active.child.unlink(missing_ok=True)


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.tmp")
    temporary.write_text(text + "\n", encoding="utf-8")
    os.replace(temporary, path)


def _remove(folder: Path) -> bool:
    """Remove a folder. Try again for a while, because a stopped process can still write to it."""
    deadline = time.monotonic() + REMOVE_WAIT_S
    # A link is not the folder that the run made, so it stays.
    while os.path.lexists(folder) and not os.path.islink(folder):
        shutil.rmtree(folder, ignore_errors=True)
        if not os.path.lexists(folder):
            break
        if time.monotonic() >= deadline:
            return False
        _make_writable(folder)
        time.sleep(0.05)
    return True


def _make_writable(folder: Path) -> None:
    # Some tools write-protect their folders, for example the module cache of Go.
    for root, names, _ in os.walk(folder):
        for name in names:
            path = os.path.join(root, name)
            if not os.path.islink(path):
                with contextlib.suppress(OSError):
                    os.chmod(path, 0o700)
