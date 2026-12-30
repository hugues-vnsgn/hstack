#!/bin/sh
# Lets a test machine at GitHub start the cage of Linux. These are the commands that `hstack doctor`
# prints, so the tests run under the same rules as at a user. Never add the setting that lets every
# program make a view of its own: the tests would then hide what a user of Ubuntu 24.04 meets.
set -eu
starts() {
  bwrap --ro-bind / / --unshare-user --unshare-net --proc /proc true
}
sudo apt-get update -qq
sudo apt-get install -y -qq bubblewrap >/dev/null
# Ubuntu 26.04 has the profile switched on, and WSL2 has no AppArmor.
if ! starts; then
  sudo apt-get install -y -qq apparmor-profiles >/dev/null
  sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
  sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
  starts
fi
