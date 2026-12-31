# Worker in its own Orca terminal

Read [orca-pane.md](orca-pane.md) first.

Use this lane for every omp, `agy` and Claude Code worker, except [a code review whose verdict counts](orca-pane-one-shot.md). The worker opens as itself, so the owner can watch it and type to it.

1. **Check the model.**
   - `claude-*` runs in Claude Code.
   - `gemini-4-*` runs in `agy`. First [check that agy can run it](antigravity.md#check-that-agy-can-run-it).
   - `<provider>/<id>`, never a Claude or Gemini one, runs in omp. First read [when it may run](omp.md#call-a-model-through-omp).
2. **Write the brief to a file,** as [Write the brief](../workers.md#write-the-brief) says. Add:
   - the one folder it may change, or for `read` access, "Change no file in the checkout";
   - `Run only commands that start with <each command>, one per call, with no cd, &&, ;, pipe, redirect or variable. Use your file tools for files.`, or `Run no command.`;
   - the absolute path of a report file in `<reports>`, a new folder outside the checkout. The report lists the files that the worker read before the task. Its last line is `DONE`, or `BLOCKED` below the reason.
3. **Write the rules to a file** `<rules>` outside the checkout, with an `allow` entry per command of the brief.

   For omp, end the file name in `.yml`. omp then asks on its screen before any other command, never changes model by itself, and puts no guess of its own on the input line. `ls` allows only a bare `ls`, and `git commit *` only one with arguments.

   ```json
   {"retry": {"modelFallback": false}, "advisor": {"enabled": false}, "composer": {"predictions": false},
    "tools": {"approval": {"bash": "prompt"}},
    "bash": {"patterns": [{"match": "git commit *", "approval": "allow"}, {"match": "*", "approval": "prompt"}]}}
   ```

   For `read` access in omp, add this key too. It refuses every write outside `<reports>`.

   ```json
   {"toolInterceptor": {"enabled": true, "rules": [{"tools": ["write"], "message": "Write only in the report folder.",
    "pattern": "^\\{(?!\"path\":\"<reports>/[^\"/]+\")"}]}}
   ```

   For `agy`, a command rule is a prefix, with no `*`. For `read` access, add `"deny": ["write_file(<folder>)"]` beside `allow`, with an entry for `<plugin>` and for each checkout that `git worktree list` shows. No entry may hold `<reports>`. Only these rules stop `agy` from editing there. Elsewhere it writes without a question.

   ```json
   {"permissions": {"allow": ["write_file(<reports>)", "command(git commit)"]}}
   ```

   For Claude Code, end a command rule with ` *`, or it refuses `git commit -m`. Never allow a rebase or a push. `<reports>` is absolute, so its rule starts with `Edit(//`.

   ```json
   {"permissions": {"allow": ["Read", "Glob", "Grep", "Edit(/<reports>/**)", "Bash(git commit *)"]}}
   ```
4. **Set a deadline** and record it. A Claude or Gemini worker has no cost cap. Save the `git status` of each of the repository's checkouts.
5. **Launch.** Run `orca terminal create --title "<runtime> <job>" --json --command "cd '<checkout>' && exec env HSTACK_WORKER=1 HINDSIGHT_DISABLE_HOOKS=1 <launch line>"`. If it returns `selector_not_found`, add `--worktree path:<abs>` with any checkout `orca worktree list` shows. Record `result.terminal.handle`, and the terminal's `leafId` and `worktreeId` from `orca terminal list --json`, for after an Orca restart. `worktreeId` names a workspace, not the `cd` folder.

   ```sh
   omp --model <provider>/<id> --thinking <effort> --max-cost 1 --no-title --no-prewalk --config '<rules>' --approval-mode write --no-tools --tools read,grep,glob,edit,write,bash 'Read <brief> and do what it says.'
   agy --model <model>-<effort> --mode <mode> --settings '<rules>' --prompt-interactive 'Read <brief> and do what it says.'
   claude --model <id> --effort <effort> --permission-mode <mode> --settings '<rules>' --setting-sources project --strict-mcp-config --no-chrome --plugin-dir '<plugin>' 'Read <brief> and do what it says.'
   ```

   | [Access](../workers.md#pick-the-route) | `agy` | Claude Code | omp |
   |---|---|---|---|
   | `read` | `--mode accept-edits`, with the `deny` rules of step 3 | `--permission-mode dontAsk` | `--tools read,grep,glob,write`, with `toolInterceptor` of step 3. Add `bash` only when the brief names a command |
   | `edit` | `--mode accept-edits` | `--permission-mode acceptEdits` | As shown |
   | `owner-approved` | `--dangerously-skip-permissions`, no `--mode` | `--permission-mode bypassPermissions` | `--approval-mode yolo`, and rules without `tools` and `bash` |

   omp's cap is in dollars, for the whole session. Its `--no-tools` keeps the owner's MCP servers and extensions out. To try a PR head in Claude Code, pass its `plugin` folder as `<plugin>`. For [agy](antigravity.md#load-a-pr-head) and [omp](omp.md#load-a-pr-head), see their pages.
6. **Look once.** After about 10 seconds, read the screen.
   - **It names the model:** go on. For a wrong model or `No model selected`, close the terminal and take the next alternative.
   - **Trust dialog,** `agent-trust-workspace` in a wait: answer it only in a folder that this run made. Otherwise treat it as a permission question of step 7. In `agy`, "Yes" is already selected, so send `--enter` alone. In Claude Code, "No, exit" is selected. Send `--text $'\e[B'` without `--enter`, and read the screen. Only when "Yes" is selected, send `--enter` alone.
7. **Wait** with [`orca terminal wait`](orca-pane-commands.md) and `--timeout-ms 270000`, in the background if you can. Then read the report's last line, because idle does not mean done. On `DONE` or `BLOCKED`, go to step 9. Otherwise read the screen:
   - **It asks for permission:** never answer. Tell the owner what it asks, `sleep 270`, then wait again.
   - **It works:** wait again.
   - **Trust dialog:** as in step 6.
   - **It is idle:** the screen says why, such as a command that `dontAsk` refused. Send a follow-up if that can help. Otherwise the job failed. `Cost cap reached` ends the work.

   At the deadline, close the terminal and count the job as timed out.
8. **Follow up** in the same terminal, when it is idle. Name a new report file in `<reports>`. The rules stay as they were. Text on the input line is the owner's draft: do not send, and ask the owner.
9. **Check and close.** Before you accept the work, compare `git status` in the repository's checkouts with step 4. Put the model, effort and mode that the screen shows on the Workers line, and for omp the cost. Then close the terminal. Record its handle, checkout, DONE time, head SHA and closure in your evidence store.

**If Orca cannot open the terminal,** report the error and [hold](../host.md#skip-a-step) the step. Never start this worker through `worker.py`, `agy -p`, `claude -p` or `omp -p`, and never write a script that starts a worker.

**A terminal that the owner names as a worker:** use it instead of steps 3 and 5, once idle. It may run any command without asking. Never close it.

Not yet seen: a lead in Codex, Cursor or omp, Windows.
