# omp worker in an Orca pane

Read [orca-pane.md](orca-pane.md) first. Then read [when such a model may run](omp.md#call-a-model-through-omp).

A model written `<provider>/<id>`, never a Claude or Gemini one, runs in omp itself, in its own terminal, so the owner can watch it and type to it. Never run it through `worker.py` here.

1. Write the brief to a file, as [Write the brief](../workers.md#write-the-brief) says. Name the only commands it may run, one per call, and the one folder it may change. Name a report file outside the checkout, whose last line is `DONE`, or `BLOCKED` below the reason.
2. Write a settings file `<rules>`, ending in `.yml`, with an `allow` entry per command of the brief. omp then asks on its screen before any other command, never changes model by itself, and puts no guess of its own on the input line. `ls` allows only a bare `ls`, and `git commit *` only one with arguments.

   ```json
   {"retry": {"modelFallback": false}, "advisor": {"enabled": false}, "composer": {"predictions": false},
    "tools": {"approval": {"bash": "prompt"}},
    "bash": {"patterns": [{"match": "git commit *", "approval": "allow"}, {"match": "*", "approval": "prompt"}]}}
   ```

3. Run `orca terminal create --title "omp <job>" --json --command "cd '<abs>' && exec omp --model <provider>/<id> --thinking <effort> --max-cost 1 --no-title --no-prewalk --config '<rules>' --approval-mode write --no-tools --tools read,grep,glob,edit,write,bash 'Read <brief> and do what it says.'"`. The cap is in dollars, for the whole session. `--no-tools` keeps the owner's MCP servers and extensions out. For a role that runs no command, such as a review, drop `edit` and `bash` from the list. Record `result.terminal.handle`.
4. After about 10 seconds, read the screen. The status line above the input must name the model. `No model selected` means a wrong id or no login: close it and take the next alternative.
5. Wait for idle, in the background if you can, then read the report's last line. If it is missing, read the screen. `Cost cap reached` ends the work. On `agent-interactive-prompt`, tell the owner what omp asks and do not answer.
6. For more work, send it to the same terminal when idle, with a new report file. The rules stay as they were. Leave out `--wait-submit`, which proves nothing for omp, and read the screen. Text on the input line is the owner's draft: do not send, and ask the owner.
7. Before you accept, compare `git status` in the repository's checkouts with one from before step 3. Put the model and cost that its screen shows on the Workers line. Then close the terminal.

**A terminal that the owner names:** use it instead of steps 2 and 3, once idle. It may run any command without asking. Never close it.
