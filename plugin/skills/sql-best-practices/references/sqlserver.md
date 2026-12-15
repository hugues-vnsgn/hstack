# SQL Server and Azure SQL

Read `SELECT @@VERSION` and the edition. Online index operations depend on the
edition. Azure SQL Database and Managed Instance have them.

## Types and keys

- `bigint IDENTITY` or a sequence for keys. A random `uniqueidentifier` as the
  clustered key fragments the table. Cluster on an ever-increasing key, or use
  `NEWSEQUENTIALID()`.
- `decimal(p, s)` for money, not `money` or `float`. `datetimeoffset` or UTC
  `datetime2` for instants, `date` for days. `nvarchar` for user text.
- Name every constraint, so a later migration can drop it by name.

## Online schema changes

- Index work: `CREATE INDEX ... WITH (ONLINE = ON)`, and `RESUMABLE = ON` to
  pause and resume a long build. Without online support the build blocks writes.
- Adding a `NOT NULL` column with a default is a metadata-only change on
  Enterprise and Azure SQL. Elsewhere it can rewrite the table.
- Add a foreign key or check `WITH NOCHECK`, then `ALTER TABLE ... WITH CHECK
  CHECK CONSTRAINT ...` later. Until then the optimizer treats it as untrusted.
- `SET LOCK_TIMEOUT 5000;` before DDL on a busy table.

## Plans and concurrency

- Plans: `SET STATISTICS IO, TIME ON` and the actual execution plan
  (`SET STATISTICS XML ON`). Compare logical reads before and after.
- Default isolation is `READ COMMITTED` with locking reads. With
  `READ_COMMITTED_SNAPSHOT` on, the default on Azure SQL Database, reads see a
  statement-level snapshot and do not block writers. Check it in `sys.databases`.
- `SNAPSHOT` isolation needs `ALLOW_SNAPSHOT_ISOLATION ON`. A write conflict
  raises error 3960. Retry the transaction. A deadlock victim gets error 1205.
- Upsert without a race: `UPDATE ... WITH (UPDLOCK, SERIALIZABLE)`, then
  `INSERT` when no row changed, in one transaction. `MERGE` needs the same hint
  under concurrency.

## Tools

- Throwaway database: `docker run --rm -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD=<strong> -p 14333:1433 mcr.microsoft.com/mssql/server:<version>`.
- `sqlfluff lint --dialect tsql`.
