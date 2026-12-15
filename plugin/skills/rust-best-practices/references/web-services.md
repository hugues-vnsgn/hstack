# Web services

Read the versions of `axum`, `actix-web`, `sqlx` or `diesel` in `Cargo.lock` first. Their APIs change between minor versions. For example, axum route captures are `/{id}` from 0.8 and `/:id` before it.

## Handlers

- Parse the request into domain types at the extractor. A handler takes `Json<CreateUser>` with validated newtypes, not a `serde_json::Value`.
- Return `Result<T, AppError>`, where `AppError` implements `IntoResponse` in axum or `ResponseError` in actix-web. Map each variant to one status code. Log the internal cause and send the client a generic message for a 500.
- Share state through `State<AppState>` with an `Arc` inside it. Lock a `std::sync::Mutex` only between awaits, per [async and tokio](async-tokio.md).
- Put a timeout and a body size limit on the router, such as `tower_http::timeout` and `DefaultBodyLimit` in axum.
- Never call a blocking client, `std::fs` or a synchronous database driver inside a handler.

```rust
// Bad. Every failure becomes a 500, and the cause leaks to the client.
async fn get_user(Path(id): Path<String>, State(s): State<AppState>) -> Result<Json<User>, String> {
    s.repo.find(&id).await.map(Json).map_err(|e| e.to_string())
}

// Good.
async fn get_user(Path(id): Path<UserId>, State(s): State<AppState>) -> Result<Json<User>, AppError> {
    let user = s.repo.find(&id).await?.ok_or(AppError::NotFound)?;
    Ok(Json(user))
}
```

## sqlx

- Bind every value. Never build SQL with `format!`.
- Prefer `query!` and `query_as!` so the compiler checks the SQL against the schema. Commit the `.sqlx` folder from `cargo sqlx prepare` so builds and CI run with `SQLX_OFFLINE=true`.
- Run multi-statement writes in a transaction, `pool.begin()` then `tx.commit()`. A dropped transaction rolls back.
- Map `sqlx::Error::RowNotFound` and unique-constraint errors to their own `AppError` variants.
- Test against a real database of the same engine, such as `#[sqlx::test]` with a throwaway Postgres. SQLite does not stand in for Postgres.

## diesel

Diesel calls block. In async code, use `diesel-async` or run each call in `spawn_blocking` with a pooled connection.

## Gates

Add to the core gates: start the service and send one request to each route you changed, with `curl` or an integration test that uses the real router, such as `tower::ServiceExt::oneshot` in axum.
