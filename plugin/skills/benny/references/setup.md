# Set up benny for a project

Setup adds one or two files to the project, in `.hstack/benny/`. Never put a secret value in them.

| What | Where | Who changes it |
|---|---|---|
| `config.toml` and `routing.toml` | `<project>/.hstack/benny/` | The user |
| Run records, with each report and its verdict | `~/.hstack/benny/<name>/` | `benny.py` adds a folder per run and deletes none |
| Skill, script and examples | The installed plugin | A plugin update replaces them |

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
- `triage.host`, `triage.model` and `triage.effort`: only when this project needs its own. Without them, each session uses the model of the role `judgment and prose`, and that model decides the host.
- `triage.timeout_minutes`, at most 180, and `triage.max_cost_usd`: the limits of one run.

Tell the user that the chosen model's vendor receives each report and the source files that the model opens.

## 3. Prepare the routing map

Skip this step unless some reports belong to another team. Without a routing map, triage classifies a report but does not guess a destination.

1. If `.hstack/benny/routing.toml` is absent, copy [the example](routing.example.toml) there.
2. Replace every placeholder. Use stable product areas, code paths, and error signatures.
3. Write each `destination` in words. `benny.py` refuses a Slack mention there.
4. In `config.toml`, set `file = "routing.toml"` under `[routing]`.

## 4. Check it

Run the [check](../SKILL.md#check). It refuses an unknown key, a wrong value, a missing key, or a model that `worker.py` refuses for that host. The message names the key. Fix that key with the user, and run it again until it exits 0. Then offer `--live`.

Both files are safe to commit, because they hold no secret. Do not commit them unless the user asks.
