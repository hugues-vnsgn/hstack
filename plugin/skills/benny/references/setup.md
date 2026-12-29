# Set up benny for a project

Setup adds one or two files to the project, in `.hstack/benny/`. GitHub issues need nothing more than `gh`, signed in by the user. For reports in Slack, the user also creates a machine file and a Slack app. Never put a secret value in any of these files.

| What | Where | Who changes it |
|---|---|---|
| `config.toml` and `routing.toml` | `<project>/.hstack/benny/` | The user |
| Run records, with each report and its verdict | `~/.hstack/benny/<name>/` | `benny.py` adds a folder per run and deletes none |
| The machine file, with the channel, the allowed models and the switches | `~/.hstack/benny/<name>.toml` | The user. `benny.py` only reads it |
| Reports from Slack and how far each one is | `~/.hstack/benny/<name>/reports.sqlite` | `benny.py` |
| Skill, scripts and examples | The installed plugin | A plugin update replaces them |

## 1. Create the config

Create a file only when it is absent. `<skill>` is the folder that holds benny's `SKILL.md`. From the project's root, run:

```sh
mkdir -p .hstack/benny
[ -e .hstack/benny/config.toml ] || cp "<skill>/references/config.example.toml" .hstack/benny/config.toml
```

If `config.toml` was there already, do not change it. Compare it with [the example](config.example.toml), show the user which keys are missing, and let the user decide.

## 2. Fill the required choices

In a new file, ask for or confirm these values:

- `project.name`: a short name, which becomes a folder name.
- `project.ref`: the revision to read, such as `origin/main`.
- `triage.host`, `triage.model` and `triage.effort`: only when this project needs its own. Without them, each session uses the model of the role `judgment and prose`, and that model decides the host. If only one vendor may read the reports, set all three.
- `triage.timeout_minutes`, at most 180, and `triage.max_cost_usd`: the limits of one run.

Tell the user that the chosen model's vendor receives each report and the source files that the model opens. For a GitHub issue it also receives the other open issues and the newest pull requests. For a report from Slack it receives the open tickets when a tracker is set.

## 3. Prepare the routing map

Skip this step unless some reports belong to another team. Without a routing map, triage classifies a report but does not guess a destination.

1. If `.hstack/benny/routing.toml` is absent, copy [the example](routing.example.toml) there.
2. Replace every placeholder. Use stable product areas, code paths, and error signatures.
3. Write each `destination` in words. `benny.py` refuses a Slack mention there.
4. In `config.toml`, set `file = "routing.toml"` under `[routing]`.

## 4. Check it

Run the [check](../SKILL.md#check). It refuses an unknown key, a wrong value, a missing key, or a model that `worker.py` refuses for that host. The message names the key. Fix that key with the user, and run it again until it exits 0. If the user wants answers in GitHub issues, also run `gh auth status`. If it fails, ask the user to run `gh auth login` in their own terminal. Then offer `--live`.

Both files are safe to commit, because they hold no secret. Do not commit them unless the user asks.

## 5. Connect Slack

Do this only when the user wants benny to read and answer reports in Slack. Never ask for the token, and never run a command that prints it. If the user pastes it into the chat, tell them to revoke it in Slack and to install the app again.

1. The user creates the app. At <https://api.slack.com/apps>, they choose **Create New App**, then the option to use a manifest, then their workspace. They paste this manifest:

   ```yaml
   display_information:
     name: Benny
     description: Answers a bug report in its thread
   features:
     bot_user:
       display_name: benny
   oauth_config:
     scopes:
       bot:
         - channels:history
         - groups:history
         - chat:write
   settings:
     org_deploy_enabled: false
     socket_mode_enabled: false
     token_rotation_enabled: false
   ```

   Slack has no scope for one channel or for replies only. The app can read each channel that it is invited to, and `benny.py` holds the rule that it writes only replies. So the user should invite it to one channel.
2. The user installs the app in the workspace. Slack then shows a **Bot User OAuth Token**, which starts with `xoxb-`.
3. The user stores the token, in their own terminal. On macOS this command asks for it, so it never becomes part of a command:

   ```sh
   security add-generic-password -U -a "$USER" -s benny-slack -w
   ```

   On another system, use its key store. `slack.token_command` must then name a command that prints only the token.
4. The user invites the bot in the channel with `/invite @benny`. A private test channel is the best start.
5. Create the machine file, only when it is absent. `<name>` is `project.name` from the config.

   ```sh
   umask 077
   mkdir -p ~/.hstack/benny
   [ -e ~/.hstack/benny/<name>.toml ] || cp "<skill>/references/machine.example.toml" ~/.hstack/benny/<name>.toml
   ```

   In Antigravity, run this with `BypassSandbox: true`, because the sandbox closes `~/.hstack/benny/`. `benny.py` refuses the file if another user of the machine can change it.
6. Ask the user for these values:
   - `slack.team_id` and `slack.channel_id`. In a browser, the address of the channel is `https://app.slack.com/client/<team_id>/<channel_id>`.
   - `allow.models`: which models may receive reports from Slack. Name the vendor of each one to the user. It must name the model that the triage uses, spelled the same. `benny.py` runs each one only on the host of its vendor: `claude-*` on `claude`, `gemini-*` on `antigravity`, and `<provider>/<id>` on `omp`.
   - `[tracker]`, if benny should compare reports with open tickets: the GitHub repository. It needs `gh`, signed in by the user. A ticket quotes the Slack report, so `benny.py` files none in a public repository unless the user sets `public_ok = true`.
7. Leave `slack_reply` and `tracker_write` off. Run the [check](../SKILL.md#check), then [answer one report](../SKILL.md#answer-a-report-in-slack). With `slack_reply` off, `post` shows what it would do.
8. If the user likes the result, they turn on `slack_reply`, and then `tracker_write` if they want tickets. Triage the report again after a change to `tracker_write`, because the reply says what happens to the ticket.
