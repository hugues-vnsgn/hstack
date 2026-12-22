import os
import re
from pathlib import Path

from factory.config import default_hstack_home

# A web address or a path after a placeholder, such as `<repo>/tmp/x`, is never a local path.
_KEEP = r"""(?P<keep>(?:(?i:https?)://|<[\w.-]+>/)[^\s"'`<>()\[\]{}|,;*]*)"""
# A slash after any of these continues a repo path, such as `src/tmp/x` or `**/tmp/x`. A `*` that
# a later `*` closes is Markdown emphasis around a whole path instead.
_START = r"(?<![0-9A-Za-z_./\\%@)\]}])(?:(?<!\*)|(?<=\*)(?=[^\s*]*[^\s*/]\*))"
_PREFIX = r"(?:file://(?:localhost)?|-[A-Z]|/System/Volumes/Data|/mnt/[a-z])?"
_END = r"(?!\.?[\w-])"
_CHILD = r"/[.@+-]?\w"
# A space stays inside the path only when the next word is a folder, as in `Application Support/`.
_REST = r"""(?:(?:\\[ ]|[^\s"'`<>|*:;,]|[ ](?=[^\s/"'`:]+/))+(?<![.!?)\]}]))?"""


def hide_private_paths(text: str, hstack_home: Path | None = None) -> str:
    homes = _spellings(Path.home()) + _spellings(hstack_home or default_hstack_home())
    temps = ["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"]
    temps += _spellings(Path(os.environ.get("TMPDIR", "")))
    rooted = "|".join(
        [
            r"/(?:Users|home)/\w",
            rf"/root{_END}",
            *(re.escape(home) + _END for home in homes),
            *(re.escape(temp) + _CHILD for temp in temps),
        ]
    )
    private = "|".join(
        [
            rf"{_START}{_PREFIX}(?:{rooted})",
            r"(?<![0-9A-Za-z_])[A-Za-z]:[\\/]+(?i:Users)[\\/]+\w",
            rf"{_START}~{_CHILD}",
            rf"\$(?:HOME|\{{HOME\}}){_CHILD}",
        ]
    )
    return re.sub(
        rf"{_KEEP}|(?:{private}){_REST}", lambda match: match["keep"] or "[path]", text
    )


def _spellings(path: Path) -> list[str]:
    path = path.expanduser()
    if not path.is_absolute():
        return []
    return [str(p) for p in dict.fromkeys((path, path.resolve())) if p != Path(p.anchor)]
