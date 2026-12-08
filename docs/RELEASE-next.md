# hStack, next release (unreleased)

These notes collect merged changes for the next version. The release that ships
them renames this file to its version and fills in the release checks.

## What's new

- **Worktrees read the main checkout's models file.** Projects often keep
  `.hstack/` out of git, so a linked worktree had no `.hstack/models.md` and the
  helpers a worker started ran on the built-in defaults instead of the owner's
  roles. Seen on 2026-12-08 in a project bot's workers. The
  [workers adapter](../plugin/adapters/host-workers.md) now places the file in the
  main checkout, found with a guarded `git rev-parse` check. A linked worktree
  without its own file reads the main checkout's file, then the legacy files,
  then the defaults, and setup writes where the next read looks. A submodule
  or a bare repository has no main checkout and keeps reading its own folder.
  Unobserved: a worker reading the main checkout's file.
