# Parity cases

The Python factory is the reference for the Rust factory. This folder holds its answers to thousands of small inputs. A Rust unit is done when its code gives the same answers.

| File | What it is |
|---|---|
| `cases/<area>.jsonl` | The inputs, one case per line |
| `answers/<area>.jsonl` | What Python answered, one line per case, in the same order |
| `oracle.py` | Asks Python all cases again: `uv run --locked --group dev python tests/parity/oracle.py [area ...]` |
| `generate.py`, `generated.json` | 20,000 more texts for the hiding code, and the hashes of their cases and answers |
| `port-table.tsv`, `check_port_table.py` | Where each Python test goes |
| `differences.md` | The only differences that are allowed |

## Use the cases in a Rust unit

1. Find your areas in the column `goes_to` of the port table.
2. Write one Rust test per area. For each line, call the Rust function that does the work of `call` with the arguments in `with`, and compare the result with the answer that has the same `id`. `CALLS` in `oracle.py` names the Python function behind each `call`.
3. Compare JSON as values, never as text. Report every case that differs, not only the first one.
4. For `redact_secrets`, `redact_command` and `hide_private_paths`, run `generate.py --out target/parity` as well. It writes 20,000 texts as 60,000 cases, in the same two files, `cases/generated.jsonl` and `answers/generated.jsonl`.
5. Put the name of your Rust test in the column `done`.

If an answer looks wrong, tell the lead. Never edit an answer by hand. If a case has to change, edit the case and run `oracle.py`.

## A case

`{"id", "call", "with", "env"?, "tree"?}`

- `env` changes the fixed environment, `ENV` in `oracle.py`. The home folder there is `/Users/robin`. A Rust function needs the same home, temporary folder and `HSTACK_HOME`.
- `tree` lists files to make in a new folder first, each with `text`, `link` or `folder`. In such a case, `$ROOT` stands for the real path of that folder, in the input and in the answer.
- `gh` lists what `gh` answers, call by call: `exit` (0 if absent), `stdout`, `stderr`, or `timed_out`.

## An answer

- `{"id", "ok": value}` is a result.
- `{"id", "error": {"class", "message", "library"?}}` is a refusal. The message must be equal. `library` is the end of a message that a Python library wrote, such as the TOML reader. Compare only the text before it.
- A `gh` key beside them lists the calls of `gh`: the arguments, the token in its environment, and the text of a body file.
- `$BASE`, `$HEAD` and `$SCRATCH` stand for commit ids and a folder that differ in each run.

## Written forms of a text

| Form | Meaning |
|---|---|
| `{"$join": [a, b]}` | The parts, joined. It keeps token-like texts apart, so that no bot reports a leak |
| `{"$repeat": [a, n]}` | `a`, `n` times |
| `{"$bytes": "..."}` | Bytes, in base64 |
| `{"$wtf8": "..."}` | A text with a lone surrogate, in base64 of its WTF-8 bytes. A Rust `String` cannot hold one, so read it as U+FFFD and list the case if the answer then differs |
| `{"$sha256": "...", "characters": n}` | An answer of more than 20,000 characters. The hash is over its UTF-8 bytes |

## Things that look like Python

These are in the answers, so Rust must write them too: `repr()` around a quoted value (`'a\n'`, `"it's"`), `None` and `True` in some messages, a class name after `agy usage unreadable:`, lengths and cuts in characters and not bytes, and numbers rounded half to even (`1.25` shows as `1.2`).

A path in another case is the same file on most Macs. No case depends on that. The answers come from CPython 3.13 on macOS. The slowest hiding case is in `generated.json`, under `slowest`.
