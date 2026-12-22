import os
import re
from collections.abc import Iterator
from pathlib import Path

from factory.config import default_hstack_home
from factory.drivers import Edit, apply_edits, edits_across_odd

# A web address or a path after a placeholder, such as `<repo>/tmp/x`, is never a local path.
_KEEP = r"""(?P<keep>(?:(?i:https?)://|<[\w.-]+>/)[^\s"'`<>()\[\]{}|,;*]*)"""
# A slash after any of these continues a repo path, such as `src/tmp/x`, and `://` starts a URL.
_START = r"(?<![0-9A-Za-z_./\\%@)\]}])(?!(?<=:)//)"
# A slash after `*` continues a glob, unless the same stars close it as Markdown emphasis. In a glob
# the stars differ or the path goes on after them, as in `**/tmp/x*.ts`.
_TEXT = r"[^\n*]*[^\s*/]"
_CLOSED = r"(?!\.?[\w/{*-])"
_NOT_GLOB = (
    rf"(?:(?<!\*)|(?<=\*\*)(?={_TEXT}\*\*++{_CLOSED})|(?<!\*\*)(?<=\*)(?={_TEXT}\*{_CLOSED}))"
)
_PREFIX = r"(?:file://(?:localhost)?|-[A-Z]|/+System/+Volumes/+Data|/+mnt/+[a-z])?"
_END = r"(?!\.?[\w-])"
_CHILD = r"/+[.@+-]?\w"
# A space stays inside the path only when the next word is a folder, as in `Application Support/`.
_REST = r"""(?:(?:\\[ ]|[^\s"'`<>|*:;,]|[ ](?=[^\s/"'`:]+/))+(?<![.!?)\]}]))?"""


def hide_private_paths(text: str, hstack_home: Path | None = None) -> str:
    homes = _spellings(Path.home()) + _spellings(hstack_home or default_hstack_home())
    temps = ["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"]
    temps += _spellings(Path(os.environ.get("TMPDIR", "")))
    rooted = "|".join(
        [
            r"/+(?:Users|home)/+\w",
            rf"/+root{_END}",
            *(re.escape(home).replace("/", "/+") + _END for home in homes),
            *(re.escape(temp).replace("/", "/+") + _CHILD for temp in temps),
        ]
    )
    private = "|".join(
        [
            rf"{_START}{_NOT_GLOB}{_PREFIX}(?:{rooted})",
            r"(?<![0-9A-Za-z_])[A-Za-z]:[\\/]+(?i:Users)[\\/]+\w",
            rf"{_START}~{_CHILD}",
            rf"\$(?:HOME|\{{HOME\}}){_CHILD}",
        ]
    )
    pattern = re.compile(rf"{_KEEP}|(?:{private}){_REST}")

    def edits(seen: str) -> Iterator[Edit]:
        for match in pattern.finditer(seen):
            if match["keep"] is None:
                yield match.start(), match.end(), "[path]"

    return apply_edits(text, [*edits(text), *edits_across_odd(text, edits)])


def _spellings(path: Path) -> list[str]:
    path = path.expanduser()
    if not path.is_absolute():
        return []
    return [str(p) for p in dict.fromkeys((path, path.resolve())) if p != Path(p.anchor)]
