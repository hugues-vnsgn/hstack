#!/bin/bash
# Runs the attacks on the cage in a new Ubuntu in WSL2, as a normal user. Start it as root in the
# folder of the checkout. The tests make targets with sudo, and one is the user's own systemd.
set -euo pipefail
apt-get update -qq
apt-get install -y -qq build-essential curl git >/dev/null
useradd --create-home --shell /bin/bash tester
echo 'tester ALL=(ALL) NOPASSWD:ALL' >/etc/sudoers.d/tester
loginctl enable-linger tester
mkdir /home/tester/hstack
# A copy, because a Windows drive keeps no rights of files.
git -c safe.directory='*' archive HEAD | tar -x -C /home/tester/hstack
chown -R tester: /home/tester/hstack
cd /home/tester/hstack
runuser -u tester -- env HOME=/home/tester USER=tester LOGNAME=tester bash -euo pipefail -c '
  sh scripts/linux-cage.sh
  curl --proto "=https" --tlsv1.2 -fsS https://sh.rustup.rs |
    sh -s -- -y -q --profile minimal --default-toolchain 1.100.0
  . ~/.cargo/env
  HSTACK_ATTACKS_MUST_RUN=1 cargo test --locked --package hstack-factory --test linux_attacks
'
