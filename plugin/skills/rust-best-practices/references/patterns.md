# Rust patterns

Bad and good pairs for the rules in `SKILL.md`. Match the crate's existing style when it already solves the same problem.

## Newtype parsed at the boundary

```rust
// Bad. Any string reaches the domain, and callers can swap the two IDs.
pub fn transfer(from: String, to: String, cents: i64) -> Result<(), String> { todo!() }

// Good. The type exists only in its valid form.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccountId(String);

impl TryFrom<&str> for AccountId {
    type Error = ParseError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let ok = raw.len() == 10 && raw.bytes().all(|b| b.is_ascii_digit());
        if ok { Ok(Self(raw.to_owned())) } else { Err(ParseError::AccountId(raw.to_owned())) }
    }
}

impl AccountId {
    pub fn as_str(&self) -> &str { &self.0 }
}

pub struct Cents(u64);

pub fn transfer(from: &AccountId, to: &AccountId, amount: Cents) -> Result<(), TransferError> { todo!() }
```

With serde, put `#[serde(try_from = "String")]` on the type so that deserializing runs the same check.

## Enum for state

```rust
// Bad. `paid_at` can be set on an unpaid order.
struct Order { paid: bool, paid_at: Option<Timestamp>, tracking: Option<String> }

// Good. Each state carries only its own data.
enum Order {
    Open,
    Paid { at: Timestamp },
    Shipped { at: Timestamp, tracking: Tracking },
}
```

When calls must happen in order, such as `connect` before `send`, encode the order in the type: `Client<Disconnected>` has `connect(self) -> Client<Connected>`, and only `Client<Connected>` has `send`.

## Library error enum

```rust
// Bad. Callers cannot match on a string, and the cause is lost.
pub fn load(path: &Path) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    todo!()
}

// Good. One variant per failure a caller can act on, with the source kept.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {}", path.display())]
    Read { path: PathBuf, source: std::io::Error },
    #[error("line {line}: {reason}")]
    Syntax { line: usize, reason: String },
}
```

Without `thiserror`, implement `Display` and `std::error::Error` by hand and return the cause from `source()`. Mark the enum `#[non_exhaustive]` when a later variant must not break callers.

## Errors in a binary

```rust
// Bad. A panic with no context.
let cfg = load(&path).unwrap();

// Good.
let cfg = load(&path).with_context(|| format!("loading {}", path.display()))?;
```

## Borrow in parameters

```rust
// Bad. Forces callers to allocate, and the clone hides the cost.
fn greet(name: String) -> String { format!("hi {}", name.clone()) }

// Good.
fn greet(name: &str) -> String { format!("hi {name}") }
```

## `expect` states the invariant

```rust
// Bad.
let first = items.first().unwrap();

// Good. The invariant is visible, and the type proves it where it can.
let first = items.first().expect("checked non-empty above");
```

Prefer a type that makes the case impossible, such as a `(T, Vec<T>)` head and tail for a non-empty list.
