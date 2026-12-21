# SQL scope

Read `../skills/sql-best-practices/SKILL.md` in full, resolved from this
adapter's directory, before the first of these:

- reading or editing a `.sql` file, a migration, or a schema file such as
  `schema.prisma`, a Drizzle schema, ORM model classes or Diesel's `schema.rs`;
- writing or changing a query in application code, raw or through an ORM;
- a plan, design or architect step that adds or changes tables, columns,
  indexes or constraints, before any SQL file exists.

This is a scoped bundled file read on every host, as [host.md](host.md)
specifies. `paths` metadata establishes no auto-load. A fresh worker reads the
body itself, so a brief that reaches SQL carries the body's absolute path and
the body's safety line. Load only the references the body names for the engine
and ORM the project uses.

This read grants no database access. Credentials, shared databases and
production stay under the user's scope.
