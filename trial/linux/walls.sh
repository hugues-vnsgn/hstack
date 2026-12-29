#!/bin/bash
# Takes one wall away at a time and shows which attacks then get through. An attack that never
# gets through here would prove nothing. "--unshare-user" itself cannot go: bwrap needs it.
cd "$(dirname "$0")" || exit 1
for wall in --unshare-net --unshare-pid --unshare-ipc --disable-userns --die-with-parent pipe \
    "--die-with-parent pipe" git; do
    echo "without $wall:"
    L0_DROP="$wall" python3 attacks.py | grep "GOT THROUGH" | cut -d'|' -f2,3 | sort | uniq
done
echo "without the filter:"
python3 attacks.py --no-filter | grep "GOT THROUGH" | cut -d'|' -f2,3
