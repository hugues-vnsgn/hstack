# Parity cases

hStack 0.3.1 was a Python program. This folder holds its answers to thousands of small inputs, recorded before its source went away. The Rust tests in `crates/factory/tests/*_parity.rs` give the same inputs to the factory and compare. So a change that nobody wanted, such as a secret that shows, turns a test red.

| File | What it is |
|---|---|
| `cases/<area>.jsonl` | The inputs, one case per line |
| `answers/<area>.jsonl` | What 0.3.1 answered, one line per case, in the same order |
| `differences.md` | Where the Rust factory differs from 0.3.1 on purpose |

The area `generated` holds 1,011 texts that a program built from parts of secrets and paths. Together they use each pattern of the 0.3.1 code that hides them. They are a part of 60,000 cases. Before those went away, the Rust factory gave the answer of 0.3.1 to each one, but for some that hold half of an emoji. A Rust text cannot hold that.

Some answers of 0.3.1 do not fit here, because they need a folder, a Git repository or a running worker. They are in `crates/factory/tests/recorded`. The test that names a file there makes the input.

## Change an answer

An answer changes only when hStack is meant to behave in another way. Nobody can ask 0.3.1 again.

1. Change the code and run the test. It prints the case, the new answer and the recorded one.
2. Write the new answer into the line with the same `id`. For a file in `crates/factory/tests/recorded`, `HSTACK_BLESS=1 cargo test -p hstack-factory --lib <test>` writes what the factory says now. It never changes `store/ledger.jsonl` and `store/import.jsonl`, because they hold what 0.3.1 itself wrote.
3. Read the diff. Each line in it is a change that users get. Name it in the pull request.

A new case needs a line in both files, with an `id` of its own.

## A case

`{"id", "call", "with", "env"?, "tree"?}`

- `call` names a function of 0.3.1, and `with` holds its arguments. The Rust test maps the name to its own function.
- `env` changes the fixed environment. The home folder there is `/Users/robin`, and the temporary folder is `/var/folders/zz/robin/T/`.
- `tree` lists files to make in a new folder first, each with `text`, `link` or `folder`. In such a case, `$ROOT` stands for the real path of that folder, in the input and in the answer.
- `gh` lists what `gh` answers, call by call: `exit` (0 if absent), `stdout`, `stderr`, or `timed_out`.

## An answer

- `{"id", "ok": value}` is a result.
- `{"id", "error": {"class", "message", "library"?}}` is a refusal. The message must be equal. `library` is the end of a message that a Python library wrote, such as the TOML reader. The tests compare only the text before it.
- A `gh` key beside them lists the calls of `gh`: the arguments, the token in its environment, and the text of a body file. The calls that read a pull request are other ones since [differences 26 to 29](differences.md). `forge_parity.rs` turns the recorded arguments into the new ones, and adds the two new fields to what `gh` answers.
- `$BASE`, `$HEAD` and `$SCRATCH` stand for commit ids and a folder that differ in each run.

## Written forms of a text

| Form | Meaning |
|---|---|
| `{"$join": [a, b]}` | The parts, joined. It keeps token-like texts apart, so that no bot reports a leak |
| `{"$repeat": [a, n]}` | `a`, `n` times |
| `{"$bytes": "..."}` | Bytes, in base64 |
| `{"$wtf8": "..."}` | A text with a lone surrogate, in base64 of its WTF-8 bytes. A Rust `String` cannot hold one, so the tests read it as U+FFFD |
| `{"$sha256": "...", "characters": n}` | An answer of more than 20,000 characters. The hash is over its UTF-8 bytes |

## Things that look like Python

hStack still writes some words the way Python does, because ledgers, logs and scripts know them: `repr()` around a quoted value (`'a\n'`, `"it's"`), `None` and `True` in some messages, a class name after `agy usage unreadable:`, lengths and cuts in characters and not bytes, and numbers rounded half to even (`1.25` shows as `1.2`).

A path in another case is the same file on most Macs. No case depends on that.
