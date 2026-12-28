# omp worker in an Orca pane

Read [orca-pane.md](orca-pane.md) first. Then read [when such a model may run](omp.md#call-a-model-through-omp).

A model written `<provider>/<id>` runs in omp itself, in its own terminal, so the owner can watch it and type to it. Never run it through `worker.py` here.

1. Write the brief to a file, as [Write the brief](../workers.md#write-the-brief) says. omp runs every command without asking, so name the only commands it may run and the one folder it may change. Name a report file outside the checkout, whose last line is `DONE`, or `BLOCKED` below the reason.
2. Run `orca terminal create --title "omp <job>" --json --command "cd '<abs>' && exec omp --model <provider>/<id> --thinking <effort> --max-cost 1 'Read <brief> and do what it says.'"`. The cap is in dollars, for the whole session. For a role that runs no command, such as a review, add `--no-tools --tools read,grep,glob,write` before the prompt. Record `result.terminal.handle`.
3. After about 10 seconds, read the screen. The status line above the input must name the model. `No model selected` means a wrong id or no login: close it and take the next alternative.
4. Wait for idle, in the background if you can, then read the report's last line. If it is missing, read the screen. `Cost cap reached` ends the work. On `agent-interactive-prompt`, tell the owner and do not answer.
5. For more work, send it to the same terminal when idle, with a new report file. Leave out `--wait-submit`, which proves nothing for omp, and read the screen. Text on an idle input line can be omp's own guess. In a terminal that you started, send anyway.
6. Before you accept, compare `git status` in the repository's checkouts with one from before step 2. Put the cost that its screen shows on the Workers line. Then close the terminal.

**A terminal that the owner names:** use it instead of step 2, once idle. Never close it.
