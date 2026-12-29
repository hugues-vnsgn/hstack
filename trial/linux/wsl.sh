#!/bin/bash
# Runs ci.sh in WSL2 as a normal user. Start it as root, in the folder of the checkout.
summary=$PWD/summary.md
useradd -m -s /bin/bash trial
echo "trial ALL=(ALL) NOPASSWD:ALL" >/etc/sudoers.d/trial
loginctl enable-linger trial
cp -r trial/linux /home/trial/linux
chown -R trial /home/trial/linux
cd /home/trial || exit 1
runuser -u trial -- env HOME=/home/trial USER=trial LOGNAME=trial bash linux/ci.sh /home/trial/summary.md
code=$?
cp /home/trial/summary.md "$summary"
exit $code
