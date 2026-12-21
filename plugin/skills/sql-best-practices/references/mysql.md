# MySQL and MariaDB

Read `SELECT VERSION()` or the image tag. MariaDB differs from MySQL in online
DDL and plan output, so check its own manual for those.

## Types and keys

- InnoDB clusters rows by primary key. A random UUID key scatters inserts. Use
  `BIGINT UNSIGNED AUTO_INCREMENT`, or a time-ordered UUID in `BINARY(16)`.
- `DECIMAL(p, s)` for money. `DATETIME` stores no zone: store UTC and name the
  column for it. `TIMESTAMP` converts through the session time zone and ends in 2038.
- `utf8mb4` for text. `utf8` is the 3-byte `utf8mb3` and rejects some characters.
- `CHECK` constraints are enforced from MySQL 8.0.16. Foreign keys need InnoDB.

## Online schema changes

DDL commits the open transaction, so a failed migration file leaves the
statements before the failure applied. Keep one DDL statement per migration, or
make each step safe to rerun.

State the algorithm so MySQL refuses instead of silently copying the table:
`ALTER TABLE t ADD COLUMN c INT, ALGORITHM=INSTANT;`

| Change | 8.4 behavior |
| --- | --- |
| Add a column | `INSTANT` by default. It fails over the row-size limit, on tables with a `FULLTEXT` index or compressed rows, and after 64 instant row versions (255 from 9.1). |
| Add a secondary index | `ALGORITHM=INPLACE, LOCK=NONE`. |
| Set `NOT NULL` | `INPLACE`, rebuilds the table. Needs a strict `sql_mode`. |
| Add a foreign key | `INPLACE` only with `foreign_key_checks` off, otherwise `COPY`. |
| Change a column type | `COPY`: blocks writes. Use expand and contract, or `gh-ost` or `pt-online-schema-change`. |

## Plans and concurrency

- `EXPLAIN ANALYZE` (8.0.18) runs the query and prints actual rows and time.
  `EXPLAIN FORMAT=TREE` shows the plan without running it.
- Default isolation is `REPEATABLE READ`. Locking reads (`FOR UPDATE`) take
  next-key locks on every index record they scan, so a locking read without a
  matching index locks far more rows than it returns. A deadlock raises error
  1213. Retry the transaction.
- Upsert: `INSERT ... ON DUPLICATE KEY UPDATE`, which fires on any unique key,
  not one you name. Keep one unique key per upsert target.
- Queue: `SELECT ... FOR UPDATE SKIP LOCKED` (8.0).

## Tools

- Throwaway database: `docker run --rm -e MYSQL_ROOT_PASSWORD=x -p 33306:3306 mysql:<version>`.
- `sqlfluff lint --dialect mysql`. squawk is PostgreSQL only.
