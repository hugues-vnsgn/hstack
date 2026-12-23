import os
import re
from pathlib import Path

from factory.config import default_hstack_home

# An HTML tag that can stand without a closing tag right after its text.
_TAG = (
    "a|abbr|b|bdo|blockquote|br|caption|cite|code|dd|del|details|dfn|div|dl|dt|em|figcaption|figure"
    "|h[1-6]|hr|i|img|ins|kbd|li|mark|ol|p|picture|pre|q|rp|rt|ruby|s|samp|small|span|strike|strong"
    "|sub|summary|sup|table|tbody|td|tfoot|th|thead|tr|tt|u|ul|wbr"
)
# A placeholder, such as `<repo>` in `<repo>/tmp/x`, is no such tag and has no closing tag.
_PLACEHOLDER = rf"<(?!(?i:(?:{_TAG})>|(?P<name>[\w.-]+)>[^<]*</(?P=name)>))[\w.-]+>"
# A slash after any of these continues a repo path, such as `src/tmp/x`, and `://` starts a URL.
_START = r"(?<![0-9A-Za-z_./\\%)\]}])(?!(?<=:)//)"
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
    own = [re.escape(home).replace("/", "/+") + _END for home in homes]
    # A web address or a path after a placeholder is no local path, unless it is in our own home.
    placed = rf"{_PLACEHOLDER}(?!{'|'.join(own)})/"
    keep = rf"""(?P<keep>(?:(?i:https?)://|{placed})[^\s"'`<>()\[\]{{}}|,;*]*)"""
    rooted = "|".join(
        [
            r"/+Users/+\w",
            # After `@` these two are import aliases, such as `@/home/page`.
            r"(?<!@)/+home/+\w",
            rf"(?<!@)/+root{_END}",
            *own,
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
    pattern = re.compile(rf"{keep}|(?:{private}){_REST}")

    def hide(seen: str) -> str:
        return pattern.sub(lambda match: match["keep"] or "[path]", seen)

    hidden = hide(text)
    if "\ufffd" not in hidden:
        return hidden
    # An odd character can split a path.
    joined = hidden.replace("\ufffd", "")
    again = hide(joined)
    return hidden if again == joined else again


def _spellings(path: Path) -> list[str]:
    path = path.expanduser()
    if not path.is_absolute():
        return []
    return [str(p) for p in dict.fromkeys((path, path.resolve())) if p != Path(p.anchor)]
