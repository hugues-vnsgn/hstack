---
name: sql-best-practices
description: SQL schema design, queries, indexes, transactions and migrations, with gates run on a throwaway database and per-engine references.
paths: ["**/*.sql", "**/migrations/**", "**/schema.prisma"]
disable-model-invocation: true
---

## Host invocation contract

Before tools, read [host contract](../../adapters/host.md) in full, then apply.
The host contract governs how this skill reaches any sibling dependency.

# SQL best practices

**Safety line.** Never run schema or data changes against a shared, staging or
production database. Explore one only through a read-only role. Every change
runs first in a throwaway database: one you started, or a local dev database
the project marks as disposable. This skill grants no database access. The
user decides on credentials, shared databases and production.

Name the engine, its major version and the migration tool before writing SQL.
Read them from config: the ORM's provider or dialect, the connection URL,
compose or CI service images and existing migrations. Then read that engine's
reference: [PostgreSQL](references/postgres.md), [MySQL](references/mysql.md),
[SQL Server](references/sqlserver.md) or [SQLite](references/sqlite.md). Read
[ORMs](references/orms.md) when an ORM writes the SQL.

## Design, before the first migration

1. Model the domain: entities, relations, cardinality. Write a Mermaid `erDiagram`.
2. Third normal form by default. Denormalize only a read path you measured.
3. Constraints are the database's type system: `NOT NULL` unless absence means
   something, `CHECK` for ranges and states, a foreign key with a chosen
   `ON DELETE`, `UNIQUE` on every natural key.
4. Keys: a surrogate identity or time-ordered UUID, plus `UNIQUE` on the natural
   key. Tenant-owned rows carry the tenant id in their keys and foreign keys.
5. Money is exact decimal or integer minor units, with its currency. Never float.
   An instant is a time-zone-aware UTC timestamp. A calendar day is a date.
6. List each access pattern with the index that serves it. Index foreign keys.
7. Plan changes as expand, migrate, contract, each step deployable on its own.

## Queries

| Rule | Do |
| --- | --- |
| Sets | One statement over the set, never a query per row from a loop. |
| NULL | `NOT IN` over a nullable subquery returns nothing: use `NOT EXISTS`. `= NULL` is never true. `COUNT(col)` skips NULLs. |
| Paging | Keyset: `WHERE (k1, id) > ($1, $2) ORDER BY k1, id LIMIT n`, never a deep `OFFSET`. |
| Parameters | Bind every value. Build identifiers only from an allow-list. |
| N+1 | One join or one `IN`/`ANY` batch per relation. Count queries per request. |
| ORM | Log the SQL the ORM sends and read it before you ship. |
| Columns | Name them. No `SELECT *` in shipped code. |

## Transactions

Know the engine's default isolation. A read-modify-write is a lost update unless
it is one atomic `UPDATE`, a `SELECT ... FOR UPDATE`, or a version check that
fails on a stale row. Retry serialization failures. Make writes idempotent with a
unique key and an upsert. Keep network calls out of an open transaction.

## Gates

Run each one and quote its output. If one way to get a throwaway database is
blocked, use the next. Report a gate as not run only when every way failed.

1. Migrations go up, down and up again in a throwaway database of the same
   engine and major version: the disposable dev database, Docker,
   testcontainers, or a temporary `initdb` cluster. First insert a
   representative row in each table the migration touches: some failures only
   show on a table with rows. SQLite never stands in for another engine.
2. An index or query change gets `EXPLAIN (ANALYZE, BUFFERS)`, or the engine's
   equivalent, before and after, on enough rows that the planner would choose
   the plan production gets.
3. Lint when the tools run: `uvx --from squawk-cli squawk <file>` on
   PostgreSQL migrations, `uvx sqlfluff lint --dialect <engine> <file>`.
   Follow the project's own config first.

Writing a query, a migration or a write path: read [patterns](references/patterns.md).
