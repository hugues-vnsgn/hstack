# SQLite

Read `sqlite3 --version` or the library version the app bundles. SQLite is the
real engine for an app that ships it. It never stands in for another engine's
migration or plan check.

## Types and keys

- Columns take any type unless the table is `STRICT` (3.37). Use `STRICT` tables
  for new schemas, or add `CHECK (typeof(x) = 'integer')` to each column.
- No decimal type: money is `INTEGER` minor units. Time is ISO 8601 `TEXT` in
  UTC or `INTEGER` Unix time. Pick one per project.
- `INTEGER PRIMARY KEY` is the rowid alias. Add `AUTOINCREMENT` only when ids
  must never be reused.

## Connections

- Foreign keys are off by default, per connection. Run `PRAGMA foreign_keys = ON`
  on every connection the app opens, outside a transaction.
- `PRAGMA journal_mode = WAL` lets readers run beside one writer.
- Start a write transaction with `BEGIN IMMEDIATE`, so it takes the write lock
  up front instead of failing with `SQLITE_BUSY` midway. Set `busy_timeout`.

## Schema changes

`ALTER TABLE` renames tables and columns, adds a column and drops a column. An
added column cannot be `PRIMARY KEY` or `UNIQUE`, cannot default to
`CURRENT_TIMESTAMP` or an expression, needs a non-NULL default when it is
`NOT NULL`, and cannot be a stored generated column. A dropped column cannot
be indexed, keyed, or used in a constraint, view or trigger.

Any other change uses the documented rebuild, in this order:

1. Run `PRAGMA foreign_keys = OFF` before `BEGIN`. Inside a transaction it does
   nothing. Dropping `t` then deletes child rows through `ON DELETE CASCADE`,
   and `foreign_key_check` still passes. If the migration tool opens the
   transaction itself, set the pragma on that connection before the tool does.
2. Run `BEGIN IMMEDIATE`, so no other connection can change the schema, unless
   the tool already opened the transaction. Either way, check that
   `PRAGMA foreign_keys` returns 0, and stop if it does not.
3. Save from `sqlite_schema` the SQL of the indexes on `t` and of every view and
   trigger in the database, not only those that name `t`. A view on another view
   also breaks the rename, and dropping a view deletes its `INSTEAD OF` triggers.
   For an `AUTOINCREMENT` table, save its `seq` from `sqlite_sequence` too.
4. Create `new_t`, copy rows, drop all triggers and views, drop `t`, rename
   `new_t` to `t`, recreate the indexes, then the views, then the triggers. Set
   the saved `seq` again, or deleted ids are reused.
5. Run `PRAGMA foreign_key_check`. Commit if it returns no rows, else roll back.
6. Turn foreign keys back on.

Never rename `t` away first: that rewrites references in triggers, views and
foreign keys.

## Plans

`EXPLAIN QUERY PLAN` shows scans and index use. `SCAN t` on a large table means
no usable index. Run `ANALYZE` after bulk loads so the planner has statistics.

## Tools

A throwaway database is a temp file: `sqlite3 "$(mktemp)"`. Run
`PRAGMA legacy_alter_table = OFF` first. macOS's `/usr/bin/sqlite3` defaults it
to on, and then drops and renames that break a view or trigger succeed and leave
it broken. `sqlfluff lint --dialect sqlite`.
