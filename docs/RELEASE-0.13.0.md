# hStack 0.13.0

## Before you update

- **The ledger stays at version 5.** 0.12.0 and 0.13.0 both use ledger version 5, so an existing 0.12.0 ledger does not move and no backup is made. A ledger from 0.11.1 or older moves to version 5 as in the [0.12.0 notes](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/docs/RELEASE-0.12.0.md); finish or stop open runs first.
- **More folders are refused in a repo config.** `toolchain_path` now refuses the hStack home, the home folder and its parents, and every private folder ([the list and repairs](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/docs/FACTORY.md#what-toolchain_path-refuses)). For `read_only_dirs`, the list of private folders is longer: `~/.gemini`, `~/.docker`, `~/.kube`, `~/.password-store`, `~/.local/share/keyrings` and the credentials in `~/.cargo` are new. A private folder counts even if it does not exist yet, and hStack follows symlinks first. So `~/.cargo`, `~/.local` and `~/.local/share` are refused, and so is a symlink to a private place. Repair `read_only_dirs`: replace `~/.cargo` with `~/.cargo/registry/src` or the exact crate folders under it, and replace `~/.local` or `~/.local/share` with the tool folder inside it, such as `~/.local/share/mise` or `~/.local/share/uv/python`. Repair `toolchain_path` and `tool_dirs`: a parent of a private folder takes the tool folder inside it (`~/.cargo` becomes `~/.cargo/bin`, `~/.local` becomes `~/.local/bin`); a folder refused as a whole (`~/Library`, `~/.config`) has no allowed folder inside it, so the tool must live elsewhere. The config does not load, and `hstack doctor` fails `repo:<repo_id>` with the refused folder.
- **A second `.git` stops a builder.** Before hStack commits or saves the edits of a builder, it looks through the clone for any `.git` folder, file or link except the clone's own `.git`, also in a submodule or a folder that Git ignores. A finding rejects that attempt and names the path in the next brief. A builder that had finished uses a fix round; a stopped builder saves nothing and uses no round. Do not run Git by hand in the clone of a builder that was stopped or failed.
- **`agy` logins made over SSH work.** hStack now picks the login file of `agy` as `agy` 1.6.5 does: `antigravity-oauth-token-unified` when the empty marker `antigravity-oauth-token-unified-session` is beside it, and `antigravity-oauth-token` otherwise. The worker home gets the same files, and a renewed login goes back only to the file it came from. `agy login --no-browser` works (seen with `agy` 1.6.5 on Linux).

## What's new

- **Linux install and support.** The release ships a static Linux program for x86_64 and arm64. It needs no C library. On 2026-12-30, at GitHub, all crate tests, the 65 tests of the attack suite and the 163 scenarios passed with stand-ins on Ubuntu 24.04 x64, Ubuntu 24.04 arm64 and Ubuntu 26.04 x64. In WSL2 with Ubuntu 24.04, on Windows Server 2025 x64, only the 65 tests of the attack suite were run and passed; crate tests, scenarios, `hstack doctor` and real workers are unobserved. Four live runs with real logins on Ubuntu 24.04 arm64 in a virtual machine reached `VERIFIED`. Two opened their pull request. hStack was killed during the build of the third, and `hstack resume` finished it. In the fourth, the `claude` login had run out, and hStack renewed it. Native Windows is not supported yet.
- **Linux cages.** Every worker and every check runs in a private `bubblewrap` view. A worker has no network except one door on `localhost`, named by `HTTPS_PROXY` and `HTTP_PROXY`, that reaches port 443 of other computers and not this computer. Each request, opened or refused, goes to `door.log` inside the attempt folder. A check has no network.
- **Linux logins.** On Linux, `claude` keeps its login in a file. A worker gets a copy without the renewal keys in a home of its own. A live `claude` edit in the cage gave the right answer. The user's login stayed unchanged, the copy was deleted and no token reached the evidence. A changed login and one that had run out both reported `401`. hStack then renews the login outside the cage and starts the worker once more. `agy` uses the same login-file handling as on macOS (picking `-unified` when the marker is present) and renews it in the cage. A renewed login came back to the user's file at `0600`, and the marker stayed untouched. `agy usage` outside answered afterwards.
- **Build tools in your home folder.** `tool_dirs` names folders such as `~/.rustup` or a JDK. Tier 1, format and hidden test commands can read them. A folder in your home also gets a link in the command's own home. `toolchain_path` and `tool_dirs` must not name a private place. See [Name folders with build tools](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/docs/FACTORY.md#name-folders-with-build-tools-tool_dirs).
- **`hstack doctor` on Linux.** Its `sandbox` check tries the cages of a worker and of a check. It names the commands that repair a missing or forbidden `bwrap`. It hides the desktop password store from `agy`, so it finds the login that a worker finds.
- **Login renewal after a retry.** A builder that worked after a login renewal and then stopped because it lacked a tool no longer uses up the one renewal. The next refused login renews again. This is covered by tests on macOS and Linux; it was not seen with a real login.

### The skills

- **`/benny` answers a GitHub issue.** `triage --issue <number>` reads the issue, its comments, other open issues and the newest pull requests and commits, then shows a reply without the Slack marker or ticket line. After you say yes, `post --issue` adds one comment to the issue. A second run finds its comment and posts nothing. It refuses when the issue, the signed-in account or the readers changed. Observed on 2026-12-29 on macOS against a real GitHub issue.
- **In Orca, a worker opens as itself.** In an Orca pane or chat, omp, `agy` and Claude Code workers each get their own Orca terminal, where you can watch them and type to them. `worker.py` still runs code reviews there. hStack now also recognizes an ordinary Orca chat. Observed on 2026-12-31 on macOS with Orca 1.4.327: leads in Claude Code and Antigravity chats opened omp, `agy` and Claude Code workers for small jobs, and one ran a code review. A Claude or Gemini worker has no cost cap there, so the lead sets a deadline. Not seen: a lead in Codex, Cursor or omp, and Windows.

## Update on macOS

Download the new Mac program, check it, and unpack it over the old one:

```sh
cd "$(mktemp -d)" &&
gh release download v0.13.0 --repo hugues-vnsgn/hstack &&
shasum -a 256 -c SHA256SUMS &&
mkdir -p ~/.local/bin &&
tar -xzf hstack-0.13.0-aarch64-apple-darwin.tar.gz -C ~/.local/bin hstack &&
~/.local/bin/hstack --version &&
~/.local/bin/hstack doctor
```

The `--version` command must print `hstack 0.13.0`. Do not download the program with a browser, because macOS may block a copy that a browser saved. For the skills, use the commands in [Get hStack](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/README.md#get-hstack). For omp, remove the old marketplace, add the new clone, and run `omp plugin install hstack@hstack --force`.

## Install on Linux

Run these in order. The file is `hstack-0.13.0-x86_64-unknown-linux-musl.tar.gz` for x86_64 or `hstack-0.13.0-aarch64-unknown-linux-musl.tar.gz` for arm64. If the Python version is installed, [remove it first](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/docs/FACTORY.md#update-from-031). Then download the files with `curl`, check the archive for your processor with `sha256sum`, and unpack it into `~/.local/bin`:

```sh
target="$(uname -m)-unknown-linux-musl"
cd "$(mktemp -d)" &&
curl -fLO "https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/hstack-0.13.0-$target.tar.gz" &&
curl -fLO https://github.com/hugues-vnsgn/hstack/releases/download/v0.13.0/SHA256SUMS &&
grep "  hstack-0.13.0-$target.tar.gz$" SHA256SUMS | sha256sum -c - &&
mkdir -p ~/.local/bin &&
tar -xzf "hstack-0.13.0-$target.tar.gz" -C ~/.local/bin hstack &&
~/.local/bin/hstack --version
```
The last command must print `hstack 0.13.0`. A new login session on Ubuntu finds `hstack` by its short name.

Next install `bubblewrap` and, on Ubuntu 24.04, allow it to make a cage with the three commands that `~/.local/bin/hstack doctor` prints:

```sh
sudo apt update
sudo apt install bubblewrap
# Ubuntu 24.04 only:
sudo apt install apparmor-profiles
sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
```

Log in to `claude` or `agy`, or both, and to `gh`. Over SSH, `agy` logs in with `--no-browser`:

```sh
claude auth login
agy login --no-browser
gh auth login
```
Then run `~/.local/bin/hstack doctor`. Until a repo config exists, `repos` is `FAIL` (`no *.toml repo configs under ~/.hstack/repos`), and `doctor` also checks `claude`, `agy` and `agy_quota:gemini-4-neon-high`; a CLI you did not install, or an `agy` quota that cannot be read, shows `FAIL` there, while `sandbox` and `sqlite_ledger` must show `PASS`, and the final `doctor: FAIL` is expected. For the skills, use the same commands as on macOS. The playbook needs both parts.

## Limits

- **Linux is weaker than macOS in some places.** A worker can start any file that it can read, including one that it made; that program is in the same cage. A worker can make a second `.git` in its workspace; hStack finds it before it commits or saves, but not after a timeout, used budget or failed worker. The `claude` login copy cannot renew itself and does not include `~/.claude.json`. The `agy` login copy can renew itself, and any JSON object that a worker leaves there replaces the owner's login.
- **Still not seen.** Real workers on x64, Ubuntu 26.04 or WSL2. Crate tests, scenarios and `hstack doctor` in WSL2. A merge by `hstack merge` from Linux. A download of a Linux release file. `agy` on a desktop with a password store. A real `agy` renewal under the old file name, and which name a new `agy` login on the Mac writes. Posting `/benny` in a real Slack workspace. The other [0.12.0 known gaps](https://github.com/hugues-vnsgn/hstack/blob/v0.12.0/docs/RELEASE-0.12.0.md#known-gaps) (aside from Linux support, `/benny` reading GitHub issues, and a live fix round) remain.
- **Dependency copies need their full space on ext4.** A copy shares no blocks on ext4, so each attempt needs the full size of every copied folder. The [factory guide](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/docs/FACTORY.md#gradle-and-android-repos) has the measured copy times.
- **`sandbox_allow` on Linux.** All six entries are accepted and need no rule, because the cage gives each check its own `/tmp`, `localhost`, process list and memory namespaces.
- **Static Linux program.** musl does not read `/etc/nsswitch.conf` (it uses `/etc/passwd` and `nscd` for users, and `/etc/hosts` and `/etc/resolv.conf` for names), so a user from a directory service must set `HOME` and `USER`, and `.local` names do not resolve. The [factory guide](https://github.com/hugues-vnsgn/hstack/blob/v0.13.0/docs/FACTORY.md#releasing) lists the system-error wording differences.
