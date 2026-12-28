"""The written forms of a value in a case or an answer. README.md lists them for other languages."""

import base64
import dataclasses
import hashlib
import json
import re
from collections.abc import Iterator, Mapping
from pathlib import Path
from typing import Any

LONG = 20_000
# A bot that looks for secrets in this public repository must not find a fake one whole.
_TOKEN_START = re.compile(
    r"(?<=gh)(?=[pousr]_)|(?<=github)(?=_pat_)|(?<=sk)(?=-)|(?<=AI)(?=za)|(?<=AK)(?=IA)"
    r"|(?<=xo)(?=x[baprs]-)|(?<=ey)(?=J)|(?<=-----BE)(?=GIN)"
)


def read(form: Any) -> Any:
    """Give the value that a form stands for. A list and a plain object hold more forms."""
    if isinstance(form, list):
        return [read(item) for item in form]
    if not isinstance(form, dict):
        return form
    if len(form) == 1:
        ((kind, held),) = form.items()
        if kind == "$bytes":
            return base64.b64decode(held, validate=True)
        if kind == "$wtf8":
            return base64.b64decode(held, validate=True).decode("utf-8", "surrogatepass")
        if kind == "$join":
            return "".join(read(held))
        if kind == "$repeat":
            return read(held[0]) * held[1]
    return {key: read(item) for key, item in form.items()}


def write(value: object) -> Any:
    """Give the form of a value: a text, a number, bytes, a path, a list, a record or a table."""
    if isinstance(value, str):
        return _text(value)
    if value is None or isinstance(value, bool | int | float):
        return value
    if isinstance(value, bytes):
        return {"$bytes": base64.b64encode(value).decode("ascii")}
    if isinstance(value, Path):
        return _text(str(value))
    if dataclasses.is_dataclass(value):
        return {
            field.name: write(getattr(value, field.name)) for field in dataclasses.fields(value)
        }
    if isinstance(value, Mapping):
        return {key: write(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [write(item) for item in value]
    raise TypeError(f"{type(value).__name__} has no form")


def shorten(form: Any) -> Any:
    """Keep only the length and the hash of each long text in a form."""
    if isinstance(form, list):
        return [shorten(item) for item in form]
    if isinstance(form, dict) and not {"$join", "$wtf8"} & form.keys():
        return {key: shorten(item) for key, item in form.items()}
    text = read(form)
    if not isinstance(text, str) or len(text) <= LONG:
        return form
    held = text.encode("utf-8", "surrogatepass")
    return {"$sha256": hashlib.sha256(held).hexdigest(), "characters": len(text)}


def dump(record: Mapping[str, object]) -> str:
    return json.dumps(record, allow_nan=False)


def lines(path: Path) -> Iterator[dict[str, Any]]:
    with path.open(encoding="ascii") as stream:
        for line in stream:
            yield json.loads(line)


def _text(text: str) -> Any:
    try:
        text.encode("utf-8")
    except UnicodeEncodeError:
        held = text.encode("utf-8", "surrogatepass")
        return {"$wtf8": base64.b64encode(held).decode("ascii")}
    parts = [part for part in _TOKEN_START.split(text) if part]
    return {"$join": parts} if len(parts) > 1 else text
