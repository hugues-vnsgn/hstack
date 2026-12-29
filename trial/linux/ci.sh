#!/bin/bash
# Prints the system, installs what the cage needs, and runs the attacks. ci.sh <summary.md>
cd "$(dirname "$0")" || exit 1
summary=$1
starts() { bwrap --ro-bind / / --unshare-user --unshare-net --proc /proc true; }

sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq bubblewrap git >/dev/null || exit 1
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "linux-modules-extra-$(uname -r)" \
    >/dev/null 2>&1 || echo "no extra kernel modules"
{
    . /etc/os-release
    echo "### $PRETTY_NAME, $(uname -m), kernel $(uname -r)"
    echo
    echo "$(bwrap --version), $(/usr/bin/python3 --version)"
    echo "AppArmor: $(cat /sys/module/apparmor/parameters/enabled 2>/dev/null || echo none)," \
        "$(sysctl kernel.apparmor_restrict_unprivileged_userns 2>&1)"
    echo "Profiles for bwrap: $(echo /etc/apparmor.d/*bwrap*)"
    if said=$(starts 2>&1); then
        echo "bwrap starts without help."
    else
        echo "bwrap does not start: \`$said\`"
        # Only for bwrap. Never the sysctl that opens the whole system.
        printf 'abi <abi/4.0>,\nprofile hstack-bwrap /usr/bin/bwrap flags=(unconfined) {\n  userns,\n}\n' |
            sudo tee /etc/apparmor.d/hstack-bwrap >/dev/null
        sudo apparmor_parser -r /etc/apparmor.d/hstack-bwrap 2>&1
        starts 2>&1 && echo "With the profile hstack-bwrap it starts."
    fi
    echo
} | tee -a "$summary"
/usr/bin/python3 attacks.py --out "$summary"
code=$?
{
    echo '```'
    /usr/bin/python3 timing.py cost
    /usr/bin/python3 timing.py ps
    /usr/bin/python3 timing.py kill 200
    echo '```'
} 2>&1 | tee -a "$summary"
exit $code
