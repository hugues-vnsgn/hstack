import sys
from collections.abc import Sequence


def main(argv: Sequence[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    command = args[0] if args else "<none>"
    print(f"hstack: command {command!r} is not implemented yet", file=sys.stderr)
    return 2
