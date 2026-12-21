# Rust scope

Before reading or editing a `.rs` file or a `Cargo.toml`, read
`../skills/rust-best-practices/SKILL.md` in full. Resolve the path from this
adapter's directory. This is a scoped bundled file read on every host, as
[host.md](host.md) specifies. `paths` metadata establishes no auto-load.
Each fresh worker performs its own read before the first Rust source read, so a
brief that reaches Rust source carries the skill's absolute path.

Read the baseline first, then the crate's configuration and declarations, then
only the references whose condition the skill names. The skill's gates run in
the selected playbook's verification step and grant no new execution authority.
