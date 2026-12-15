# Async and tokio

Read the runtime and its version in `Cargo.lock` first. The pairs below use tokio. With another runtime, find its equivalent API before you write code.

## Locks and `.await`

A `std::sync::Mutex` is the right lock for plain data in async code. It is cheaper than `tokio::sync::Mutex`. Its guard must be dropped before any `.await`. Clippy's `await_holding_lock` lint catches the plain case.

```rust
// Bad. The guard lives across the await, which can deadlock or make the future !Send.
async fn record(state: &Mutex<Stats>, client: &Client) -> Result<(), Error> {
    let mut stats = state.lock().expect("stats lock poisoned");
    stats.calls += 1;
    client.send(stats.calls).await
}

// Good. Read and write under the lock in a block, then await.
async fn record(state: &Mutex<Stats>, client: &Client) -> Result<(), Error> {
    let calls = {
        let mut stats = state.lock().expect("stats lock poisoned");
        stats.calls += 1;
        stats.calls
    };
    client.send(calls).await
}
```

Wrap shared state in a struct whose methods are not async and lock inside them. Use `tokio::sync::Mutex` only when the guard must live across an `.await`, such as a single database connection. A task that owns the resource and receives messages on a channel is often simpler than either lock.

## Blocking work

```rust
// Bad. Blocks a runtime worker thread, which stalls every task on it.
async fn digest(path: PathBuf) -> io::Result<Hash> {
    let bytes = std::fs::read(&path)?;
    Ok(hash(&bytes))
}

// Good. Async I/O, and CPU work on the blocking pool.
async fn digest(path: PathBuf) -> io::Result<Hash> {
    let bytes = tokio::fs::read(&path).await?;
    tokio::task::spawn_blocking(move || hash(&bytes)).await.map_err(io::Error::other)
}
```

`std::thread::sleep`, `std::fs`, `std::net`, a synchronous HTTP client and `Mutex::lock` under contention all block. Use `tokio::time::sleep` and the async APIs. A `tokio::fs::File` write returns before the write finishes, so call `flush().await?` before the file drops, or its error is lost. Bound a large batch of CPU jobs with a `Semaphore` or hand it to `rayon`.

## `select!` and cancellation

When one `select!` branch wins, tokio drops the other futures. A future that is not cancel safe loses data when it is dropped. `read_exact`, `read_to_end`, `read_to_string` and `write_all` are not cancel safe. `mpsc::Receiver::recv`, `&mut JoinHandle` and `CancellationToken::cancelled` are cancel safe. Check each method's "Cancel safety" section in the docs.

```rust
// Bad. A timeout tick drops a half-read frame.
loop {
    tokio::select! {
        r = socket.read_exact(&mut buf) => handle(r?, &buf),
        _ = tick.tick() => flush().await,
    }
}

// Good. Read in its own task and send whole frames over a channel.
loop {
    tokio::select! {
        Some(frame) = frames.recv() => handle(frame),
        _ = tick.tick() => flush().await,
        _ = shutdown.cancelled() => break,
    }
}
```

## Task ownership and shutdown

```rust
// Bad. Lost handles, so errors and panics vanish and shutdown cannot wait.
for job in jobs { tokio::spawn(run(job)); }

// Good.
let mut set = JoinSet::new();
for job in jobs { set.spawn(run(job, token.child_token())); }
while let Some(res) = set.join_next().await {
    res??;
}
```

Dropping a `JoinSet` aborts its tasks. `abort_all` aborts them too, and you then drain `join_next` until it returns `None`. Give long tasks a `tokio_util::sync::CancellationToken` and put a timeout on every network call with `tokio::time::timeout`.

## Tests

Use `#[tokio::test]`. For timers, use `#[tokio::test(start_paused = true)]` with `tokio::time::advance` instead of real sleeps. Paused time needs tokio's `test-util` feature. Test the cancel path and the timeout path as well as success.
