# Scenarios

These scenarios judge a whole `hstack` program from outside. They start the program that
`HSTACK_BIN` names, and compare everything it leaves with a recorded answer in `golden/`. hStack
0.3.1, which was a Python program, gave these answers.

```sh
cargo build --locked
export HSTACK_BIN="$PWD/target/debug/hstack"
cargo test -p factory-scenarios --test scenarios              # all of them
cargo test -p factory-scenarios --test scenarios -- publish   # those with this text in their name
cargo run -p factory-scenarios --bin scenario-coverage
```

Without `HSTACK_BIN` the scenarios are skipped with one line. The last command prints which
commands, states, transitions, event kinds and pending actions the recorded answers reached.

| Variable | Meaning |
|---|---|
| `HSTACK_BIN` | The program to judge. It must be the program itself and not a wrapper, because scenarios kill it. |
| `HSTACK_SCENARIO_JOBS` | How many scenarios run side by side. The default is half of the cores. |
| `HSTACK_KEEP=1` | Keep the folder of each scenario in the temporary folder. |
| `HSTACK_BLESS=1` | Record new answers. Read the diff, because each change in it is one that users get. |

A scenario is a function in `tests/scenarios/`. It plays with a `World`: an origin, an owner's
checkout, an hStack home and stand-ins for `claude`, `agy`, `gh`, `git` and the build tools. The
stand-ins are one program in `src/stand_in/`, which acts by the name it was started with. Workers
run in the real cage, so they read their plan from the login file, which the cage lets them read.

Recorded answers show `<run-1>`, `<commit-1>`, `<time>`, `<version>` and `<home>` in the place of
what differs between two starts. A line of more than 160 characters is cut and ends with a hash of
the whole line, except in scenarios that set `full_text`. Of the hStack rules in a brief they show
only the headings, so that an edit of a skill changes no answer.
