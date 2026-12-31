# omp model roles

`setup-hstack` writes one `.hstack/models.md` for every host. This file covers two
things: models that run through omp on any host, and setup in omp itself.

## Models that run through omp

A role value such as `<provider>/<model-id> high` starts omp in its own terminal in an
Orca pane or chat. Elsewhere, and for a code review, it starts a `worker.py` job with
`harness: omp`, per
[Call a model through omp](../../../adapters/hosts/omp.md#call-a-model-through-omp).
Every host has this route except an Orca bot chat, which takes the next alternative.

1. Offer it once when the script finds `omp`. Say that the user's provider bills each token. Never add such a value unasked.
2. When the user names a model or a family, run step 1's command again with `--omp-search <text>`, such as `--omp-search deepseek`. The script then lists the ids that `omp models` reports with that text. It leaves out Claude and Gemini models, which run only through their own CLIs.
3. Write the id as listed, provider included, and an effort that it offers.
4. Put a `claude-*` or `gemini-4-*` alternative after it, so the role still runs where omp cannot.
5. In a review seat, name another model than the one that builds. A model never approves code that it built.

On a re-run, keep each value that the file already names. The script reads omp's
list for those by itself. A value that omp does not list gets no route, and the
script says why.

The rest of this file covers setup in omp. It changes what steps 1, 3c and 6 detect
and show. It never changes the file that step 5 writes.

## Why no role turns into `inherit-parent`

omp's `task` tool takes no model, so step 1 finds an empty set there. The roles
still run on their own models, because an omp session starts each worker through a
CLI, per [Start a worker](../../../adapters/hosts/omp.md#start-a-worker). So keep
every `claude-*` and `gemini-4-*` alternative, also one that the script gives no
route, and never write `inherit-parent` in its place.

## What to detect

Run step 1 as written, with these flags on every `scripts/detect.py` run in steps
1, 3c and 6:

`--host omp --agent-tool "" --efforts "" --parent <the session's model>`

- Leave out `--parent` if you do not know the session's model.
- Pass `--agent-tool ""` even if the user's settings give `task` a model field. A model started there costs the user money per token.
- The `claude CLI` route starts every `claude-*` alternative. It exists when `command -v claude` finds `claude`. The script never runs `claude`, so each one stays unverified, as [Antigravity model roles](antigravity-models.md#what-stays-unverified) says.
- `agy` starts the `gemini-4-*` ids that `agy models` lists.
- In an Orca bot, the bot's own routes stand, and the `claude CLI` route does not start workers there.
- Your session's own model gets no role because it runs the session. The user has to name it, as on any host.

## What to show

Show the script's sections as it prints them. Each role keeps the file's order,
which in omp is also the order that workers follow.

If neither `claude` nor `agy` was found, the script shows every role on the parent
model, except one that names a model for omp. Then tell the user two things. Workers will run on the session's model, and
the [final review will be held](../../../adapters/hosts/omp.md#hold-the-final-review)
until one of the two CLIs works.
