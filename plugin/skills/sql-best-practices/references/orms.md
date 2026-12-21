# ORMs and query builders

For each tool: how to see the SQL it sends, how to stop N+1, how its migrations
run, and the type defaults to override. Read the generated migration SQL before
applying it. Edit it when the engine reference names a safer form.

## Prisma

- SQL: `new PrismaClient({ log: [{ level: "query", emit: "event" }] })` and
  `prisma.$on("query", ...)`.
- N+1: one `findMany` with `include` or `select` on the relation, never a
  `findUnique` per row. `relationLoadStrategy: "join"` loads it in one query
  where the `relationJoins` preview is enabled.
- Migrations: `prisma migrate dev --create-only`, edit the SQL, then
  `prisma migrate dev`. Deploy with `prisma migrate deploy`. There is no down
  migration. Write the reverse with `prisma migrate diff` and keep it beside
  the change.
- Types on PostgreSQL: `DateTime` maps to `timestamp(3)` without a time zone.
  Add `@db.Timestamptz(3)`. `Decimal` maps to `decimal(65,30)`. Add
  `@db.Decimal(p, s)`.

## Drizzle

- SQL: `drizzle({ logger: true })`, or `.toSQL()` on one query.
- N+1: one relational query with `with`, or one join.
- Migrations: `drizzle-kit generate` writes SQL, `drizzle-kit migrate` applies it.
  `drizzle-kit push` syncs without migration files. Use it only on a disposable local
  database.
- Types: `timestamp({ withTimezone: true })`, `numeric({ precision, scale })`.

## SQLAlchemy and Alembic

- SQL: `create_engine(url, echo=True)`, or the `sqlalchemy.engine` logger at INFO.
- N+1: `selectinload` for collections, `joinedload` for many-to-one. Set
  `lazy="raise"` on relationships, or `raiseload("*")` in tests, so a lazy load
  fails instead of issuing a query.
- Migrations: review every `alembic revision --autogenerate` file. It misses
  renames and server defaults. Build a concurrent index inside
  `with op.get_context().autocommit_block():` with `postgresql_concurrently=True`,
  and set `transaction_per_migration` in `env.py`.
- Types: `DateTime(timezone=True)`, `Numeric(p, s)`.

## Entity Framework Core

- SQL: `query.ToQueryString()`, or `optionsBuilder.LogTo(Console.WriteLine)`.
- N+1: `Include` and `ThenInclude`, or a projection with `Select`. Lazy-loading
  proxies issue one query per navigation. `AsSplitQuery` avoids the row blowup
  of several collection includes.
- Migrations: review `dotnet ef migrations script --idempotent`. Put raw SQL that
  EF cannot express, such as a concurrent index, in `migrationBuilder.Sql`.
- Types: `HasPrecision(p, s)` on `decimal`, `DateTimeOffset` or UTC `DateTime`
  for instants.

## sqlx (Rust)

- `query!` and `query_as!` check SQL against a live database at compile time.
  `cargo sqlx prepare` stores the result for offline builds. Keep `.sqlx/`
  committed when CI builds offline.
- Migrations: `sqlx migrate add -r <name>` writes up and down files.
  `sqlx migrate run` and `sqlx migrate revert` run them.
- Bind with `$1` or `?`. Never `format!` a value into a query.

## Diesel (Rust)

- SQL: `diesel::debug_query::<Pg, _>(&query)`.
- N+1: `belonging_to` with `grouped_by` loads children in one query.
- Migrations: `diesel migration generate` writes `up.sql` and `down.sql`.
  `diesel migration redo` runs down then up, which is the round-trip gate.
