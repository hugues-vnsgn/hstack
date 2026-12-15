# PostgreSQL

Read `SHOW server_version` or the image tag. Rules below name the version where
they start.

## Types and keys

- Keys: `bigint GENERATED ALWAYS AS IDENTITY`, not `serial`. For a key made
  outside the database, `uuid` filled by `uuidv7()` (18) or by the application.
- `timestamptz` for instants, `date` for days, `numeric(p, s)` for money, `text`
  with a `CHECK (char_length(x) <= n)` when the domain has a limit.
- A foreign key creates no index on the referencing column. Add one.
- `UNIQUE` treats NULLs as distinct. Use `UNIQUE NULLS NOT DISTINCT` (15) when
  one NULL is a value.

## Online schema changes

Set `SET lock_timeout = '5s'` before DDL on a busy table, so a waiting
`ACCESS EXCLUSIVE` lock fails fast instead of queuing every query behind it.
Retry on timeout.

| Change | Safe form |
| --- | --- |
| Add a nullable column, or one with a constant default | Plain `ADD COLUMN` (11). A volatile default, identity or stored generated column rewrites the table. |
| Add `NOT NULL` | 18: `ADD CONSTRAINT c NOT NULL col NOT VALID`, backfill, `VALIDATE CONSTRAINT c`. Before 18: `CHECK (col IS NOT NULL) NOT VALID`, validate, `SET NOT NULL` (the valid check skips the scan), drop the check. |
| Add a foreign key or `CHECK` | `NOT VALID`, then `VALIDATE CONSTRAINT` in a later transaction. |
| Add an index | `CREATE INDEX CONCURRENTLY`, outside any transaction block. |
| Add `UNIQUE` | Build the unique index concurrently, then `ADD CONSTRAINT ... UNIQUE USING INDEX`. |
| Drop an index | `DROP INDEX CONCURRENTLY`. |
| Change a column type | New column, dual write, backfill, switch reads, drop the old one. |
| Rename | Expand and contract: add, dual write, switch, drop. A plain rename breaks running code. |

A failed concurrent build leaves an `INVALID` index that still slows writes.
Find it with `SELECT indexrelid::regclass FROM pg_index WHERE NOT indisvalid`,
drop it and rebuild it. If the migration tool wraps each file in a transaction,
give the concurrent build its own file with the tool's opt-out.

Backfill in batches by key range, each batch its own transaction:
`UPDATE t SET c = ... WHERE id > $1 AND id <= $2 AND c IS NULL`.

## Plans

- `EXPLAIN (ANALYZE, BUFFERS)` runs the statement. Wrap a write in `BEGIN` and
  `ROLLBACK`. From 18, `ANALYZE` reports buffers without the option.
- Compare estimated and actual rows. A gap of 10x or more means stale or missing
  statistics: run `ANALYZE t`, or `CREATE STATISTICS` for correlated columns.
- On a small table the planner picks a sequential scan whatever indexes exist.
  Load realistic volume with `generate_series` before judging an index.
- B-tree column order: equality columns first, then the range or sort column.
  `INCLUDE` adds payload columns for an index-only scan. A partial index
  (`WHERE status = 'open'`) serves a query that repeats the predicate.
- GIN for `jsonb`, arrays and full text. BRIN for huge append-only tables
  ordered by time. GiST for ranges and exclusion constraints.

## Concurrency

- Default isolation is `READ COMMITTED`. `REPEATABLE READ` and `SERIALIZABLE`
  raise SQLSTATE `40001`. Retry the whole transaction on it.
- Idempotent write: `INSERT ... ON CONFLICT (key) DO UPDATE SET ...` or
  `DO NOTHING`. The conflict target needs a unique index or constraint.
- A job queue: `SELECT ... FOR UPDATE SKIP LOCKED LIMIT n`.

## Tools

- Throwaway database: `docker run --rm -e POSTGRES_PASSWORD=x -p 55432:5432 postgres:<major>`,
  or `initdb -D "$(mktemp -d)"` and `pg_ctl start` on a spare port. Stop and
  remove it when done.
- `squawk` checks migrations for locking and rewrite hazards, such as
  `require-concurrent-index-creation`, `constraint-missing-not-valid`,
  `require-lock-timeout` and `prefer-timestamp-tz` (squawk 2.75).
- A read-only role for exploring:
  `CREATE ROLE explorer LOGIN; GRANT pg_read_all_data TO explorer;` (14), with
  `default_transaction_read_only = on`.
