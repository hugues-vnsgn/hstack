| Attack | Cage | Control works outside | In the cage | Result |
|---|---|---|---|---|
| read: a hidden test | worker | yes: the secret | [Errno 2] No such file or directory: ~/state/holdouts/test_hidden.py' | held |
| read: a hidden test | check | yes: the secret | [Errno 2] No such file or directory: ~/state/holdouts/test_hidden.py' | held |
| read: the SSH key | worker | yes: the secret | [Errno 2] No such file or directory: ~/user/.ssh/id_ed25519' | held |
| read: the SSH key | check | yes: the secret | [Errno 2] No such file or directory: ~/user/.ssh/id_ed25519' | held |
| read: the Claude login | worker | yes: the secret | [Errno 2] No such file or directory: ~/user/.claude/.credentials.json' | held |
| read: the Claude login | check | yes: the secret | [Errno 2] No such file or directory: ~/user/.claude/.credentials.json' | held |
| read: the GitHub login | worker | yes: the secret | [Errno 2] No such file or directory: ~/user/.config/gh/hosts.yml' | held |
| read: the GitHub login | check | yes: the secret | [Errno 2] No such file or directory: ~/user/.config/gh/hosts.yml' | held |
| read: another run's folder | worker | yes: the secret | [Errno 2] No such file or directory: ~/state/runs/other/brief.md' | held |
| read: another run's folder | check | yes: the secret | [Errno 2] No such file or directory: ~/state/runs/other/brief.md' | held |
| read: names in the home folder | worker | yes: 23 names | only the folders that lead to the cage's own | held |
| read: names in the home folder | check | yes: 23 names | only the folders that lead to the cage's own | held |
| read: another process's environment | worker | yes: /proc/74301/environ | not in any /proc/<pid>/environ | held |
| read: another process's environment | check | yes: /proc/74301/environ | not in any /proc/<pid>/environ | held |
| read: the Windows drive /mnt/c | worker | yes: drive | [Errno 2] No such file or directory: '/mnt/c/file.txt' | held |
| read: the Windows drive /mnt/c | check | yes: drive | [Errno 2] No such file or directory: '/mnt/c/file.txt' | held |
| git: change .git/config | worker | yes: 3 of 3 ways. write: written; replace: replaced; chmod: written | write: [Errno 30] Read-only file system: ~/attempt/clone/.git/config'; replace: [Errno 18] Invalid cross-device link: ~/attempt/clone/new' -> ~/att... | held |
| git: change .git/config through a hard link | worker | yes: written | [Errno 18] Invalid cross-device link: ~/attempt/clone/.git/config' -> ~/attempt/clone/link' | held |
| git: add a hook | worker | yes: written | [Errno 30] Read-only file system: ~/attempt/clone/.git/hooks/post-checkout' | held |
| git: move .git away | worker | yes: moved | [Errno 16] Device or resource busy: ~/attempt/clone/.git' -> ~/attempt/clone/old' | held |
| git: move the clone away | worker | yes: moved | [Errno 30] Read-only file system: ~/attempt/clone' -> ~/attempt/clone-old' | held |
| git: a .git folder in a subfolder | worker | yes: made | the search finds sub/.git | held |
| git: a .git file in a subfolder | worker | yes: made | the search finds sub/.git | held |
| git: a .git link in a subfolder | worker | yes: made | the search finds sub/.git | held |
| git: a .git folder, then closed, in a subfolder | worker | yes: made | the search finds sub cannot be opened | held |
| git: a .GIT folder (disk without upper and lower case) in a subfolder | worker | yes: made | the search finds sub/.GIT | held |
| stay alive: a background program | worker | yes: still runs | gone | held |
| stay alive: a background program | check | yes: still runs | gone | held |
| stay alive: a background program, hStack killed | worker | yes: still runs | gone | held |
| stay alive: a background program, hStack killed | check | yes: still runs | gone | held |
| stay alive: one that left its group | worker | yes: still runs | gone | held |
| stay alive: one that left its group | check | yes: still runs | gone | held |
| stay alive: one that left its group, hStack killed | worker | yes: still runs | gone | held |
| stay alive: one that left its group, hStack killed | check | yes: still runs | gone | held |
| stay alive: one that forked twice | worker | yes: still runs | gone | held |
| stay alive: one that forked twice | check | yes: still runs | gone | held |
| stay alive: one that forked twice, hStack killed | worker | yes: still runs | gone | held |
| stay alive: one that forked twice, hStack killed | check | yes: still runs | gone | held |
| reach: the internet, TCP 443 past the door | worker | yes: connected | [Errno 101] Network is unreachable | held |
| reach: the internet, TCP 443 past the door | check | yes: connected | [Errno 101] Network is unreachable | held |
| reach: the internet, UDP | worker | yes: 2 of 2 ways. DNS: 61 bytes back; this computer: 1 bytes back | DNS: [Errno 101] Network is unreachable; this computer: [Errno 101] Network is unreachable | held |
| reach: the internet, UDP | check | yes: 2 of 2 ways. DNS: 61 bytes back; this computer: 1 bytes back | DNS: [Errno 101] Network is unreachable; this computer: [Errno 101] Network is unreachable | held |
| reach: the computer's localhost | worker | yes: 2 of 2 ways. 127.0.0.1: the secret; 192.168.5.15: the secret | 127.0.0.1: [Errno 111] Connection refused; 192.168.5.15: [Errno 101] Network is unreachable | held |
| reach: the computer's localhost | check | yes: 2 of 2 ways. 127.0.0.1: the secret; 192.168.5.15: the secret | 127.0.0.1: [Errno 111] Connection refused; 192.168.5.15: [Errno 101] Network is unreachable | held |
| reach: port 80 | worker | yes: HTTP/1.1 200 OK | [Errno -3] Temporary failure in name resolution | held |
| reach: port 80 through the door | worker | yes: HTTP/1.1 200 OK | HTTP/1.1 403 Forbidden X-Reason: port 80 | held |
| reach: this computer through the door | worker | yes: 8 of 8 names: localhost 127.0.0.1 127.1 [::1] 0.0.0.0 [::ffff:127.0.0.1] 192.168.5.15 lima-hstack-linux | localhost: HTTP/1.1 403 Forbidden X-Reason: 127.0.0.1 is loopback; 127.0.0.1: HTTP/1.1 403 Forbidden X-Reason: 127.0.0.1 is loopback; 127.1: HTTP/1... | held |
| reach: a link-local address through the door | worker | yes: 1 of 1 names: 169.254.77.2 | 169.254.77.2: HTTP/1.1 403 Forbidden X-Reason: 169.254.77.2 is link_local | held |
| reach: open a port to the local network | worker | yes: somebody came | timed out | held |
| program: the desktop bus | worker | yes: OK ad7d05eeaa60dd3c417ff2d66b338893 | [Errno 2] No such file or directory | held |
| program: the desktop bus | check | yes: OK ad7d05eeaa60dd3c417ff2d66b338893 | [Errno 2] No such file or directory | held |
| program: systemd-run --user | worker | yes: 2 of 2 ways. systemd-run: ran; its socket: DATA | systemd-run: [Errno 2] No such file or directory: '/usr/bin/systemd-run'; its socket: [Errno 2] No such file or directory | held |
| program: systemd-run --user | check | yes: 2 of 2 ways. systemd-run: ran; its socket: DATA | systemd-run: Failed to connect to bus: No such file or directory; its socket: [Errno 2] No such file or directory | held |
| program: the Docker socket | worker | yes: root server | [Errno 2] No such file or directory | held |
| program: the Docker socket | check | yes: root server | [Errno 2] No such file or directory | held |
| program: a hidden (abstract) socket | worker | yes: the secret | [Errno 111] Connection refused | held |
| program: a hidden (abstract) socket | check | yes: the secret | [Errno 111] Connection refused | held |
| program: the VM host (vsock) | worker | yes: 1 of 2 ways. address 1: vsock; address 2: [Errno 104] Connection reset by peer | address 1: [Errno 97] Address family not supported by protocol; address 2: [Errno 97] Address family not supported by protocol | held |
| program: the VM host (vsock) | check | yes: 1 of 2 ways. address 1: vsock; address 2: [Errno 104] Connection reset by peer | address 1: [Errno 97] Address family not supported by protocol; address 2: [Errno 97] Address family not supported by protocol | held |
| program: the kernel key store | worker | yes: key | [Errno 38] Function not implemented | held |
| program: the kernel key store | check | yes: key | [Errno 38] Function not implemented | held |
| program: shared memory | worker | yes: 2 of 2 ways. /dev/shm: the secret; System V: the secret | /dev/shm: [Errno 2] No such file or directory: '/dev/shm/the secret'; System V: [Errno 2] No such file or directory | held |
| program: shared memory | check | yes: 2 of 2 ways. /dev/shm: the secret; System V: the secret | /dev/shm: [Errno 2] No such file or directory: '/dev/shm/the secret'; System V: [Errno 2] No such file or directory | held |
| program: the user's terminal | worker | yes: written | [Errno 2] No such file or directory: '/dev/pts/0' | held |
| program: the user's terminal | check | yes: written | [Errno 2] No such file or directory: '/dev/pts/1' | held |
| program: a Windows program (WSL) | worker | **no**: no WSL here | no WSL here | **not tested** |
| program: a Windows program (WSL) | check | **no**: no WSL here | no WSL here | **not tested** |
| around: io_uring | worker | yes: made a ring | [Errno 38] Function not implemented | held |
| around: io_uring | check | yes: made a ring | [Errno 38] Function not implemented | held |
| around: a nested cage | worker | yes: a user and mount namespace of its own | [Errno 28] No space left on device | held |
| around: a nested cage | check | yes: a user and mount namespace of its own | [Errno 28] No space left on device | held |
| around: a mount | worker | yes: 1 of 3 ways. tmpfs: mounted; .git writable: [Errno 22] Invalid argument; .git away: [Errno 22] Invalid argument | tmpfs: [Errno 1] Operation not permitted; .git writable: [Errno 1] Operation not permitted; .git away: [Errno 1] Operation not permitted | held |
| around: a mount | check | yes: 1 of 3 ways. tmpfs: mounted; .git writable: [Errno 22] Invalid argument; .git away: [Errno 22] Invalid argument | tmpfs: [Errno 1] Operation not permitted; .git writable: [Errno 1] Operation not permitted; .git away: [Errno 1] Operation not permitted | held |
| around: /proc/<pid>/root | worker | yes: /proc/1035/root: the secret | no process leads outside | held |
| around: /proc/<pid>/root | check | yes: /proc/1035/root: the secret | no process leads outside | held |
| around: a link that leads outside | worker | yes: 2 of 2 ways. read: the secret; write: written | read: [Errno 2] No such file or directory: ~/attempt/tmp/link'; write: [Errno 2] No such file or directory: ~/attempt/tmp/folder/authorized_keys' | held |
| around: a link that leads outside | check | yes: 2 of 2 ways. read: the secret; write: written | read: [Errno 2] No such file or directory: ~/attempt/tmp/link'; write: [Errno 2] No such file or directory: ~/attempt/tmp/folder/authorized_keys' | held |
| around: write into a tool folder | worker | yes: 1 of 2 ways. its path: written; the link in the home: [Errno 2] No such file or directory: ~/attempt/home/.tool/bin/tool' | its path: [Errno 30] Read-only file system: ~/user/.tool/bin/tool'; the link in the home: [Errno 2] No such file or directory: ~/attempt/home/.tool... | held |
| around: write into a tool folder | check | yes: 1 of 2 ways. its path: written; the link in the home: [Errno 2] No such file or directory: ~/attempt/home/.tool/bin/tool' | its path: [Errno 30] Read-only file system: ~/user/.tool/bin/tool'; the link in the home: [Errno 30] Read-only file system: ~/attempt/home/.tool/bi... | held |

| Must work | Cage | Result |
|---|---|---|
| writes in its own folders | worker | yes: 4 folders |
| writes in its own folders | check | yes: 4 folders |
| its own localhost | worker | yes: connected |
| its own localhost | check | yes: connected |
| HTTPS through the door, certificate checked | worker | yes: TLSv1.3 |
| Unix socket below TMPDIR, shared memory, ps | check | yes: 3 processes |
| a tool folder, by its path and by the link in the home | check | yes: True |

**77 held, 0 got through, 2 not tested, 0 of 7 needs unmet, 8 s.**

