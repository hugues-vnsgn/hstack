# Bad and good pairs

PostgreSQL syntax. The shape carries to other engines.

## Anti-join with a nullable column

```sql
-- Bad: one NULL in refunds.order_id makes this return no rows.
SELECT id FROM orders WHERE id NOT IN (SELECT order_id FROM refunds);
-- Good
SELECT o.id FROM orders o
WHERE NOT EXISTS (SELECT 1 FROM refunds r WHERE r.order_id = o.id);
```

## Deep pagination

```sql
-- Bad: reads and discards 100000 rows, and skips or repeats rows under writes.
SELECT id, created_at FROM events ORDER BY created_at DESC LIMIT 50 OFFSET 100000;
-- Good: the client sends back the last row's (created_at, id).
-- Index: (created_at DESC, id DESC)
SELECT id, created_at FROM events
WHERE (created_at, id) < ($1, $2)
ORDER BY created_at DESC, id DESC LIMIT 50;
```

## N+1

```python
# Bad: 1 + N round trips.
for order in db.fetch("SELECT id FROM orders WHERE customer_id = $1", cid):
    order.lines = db.fetch("SELECT * FROM order_lines WHERE order_id = $1", order.id)
# Good: 2 round trips whatever N is.
orders = db.fetch("SELECT id, placed_at FROM orders WHERE customer_id = $1", cid)
lines = db.fetch("SELECT order_id, sku, qty FROM order_lines WHERE order_id = ANY($1)",
                 [o.id for o in orders])
```

## Lost update

```sql
-- Bad: two requests read stock 5, both write 4.
SELECT stock FROM items WHERE id = $1;         -- app computes stock - 1
UPDATE items SET stock = $2 WHERE id = $1;
-- Good: one atomic statement that also enforces the invariant.
UPDATE items SET stock = stock - 1 WHERE id = $1 AND stock >= 1 RETURNING stock;
-- Good, when the app must decide: optimistic version check, retry on 0 rows.
UPDATE items SET stock = $2, version = version + 1 WHERE id = $1 AND version = $3;
```

## Check then insert

```sql
-- Bad: a race between the SELECT and the INSERT creates duplicates.
SELECT 1 FROM payments WHERE idempotency_key = $1;   -- then INSERT if absent
-- Good: the unique key decides.
INSERT INTO payments (idempotency_key, order_id, amount_minor, currency)
VALUES ($1, $2, $3, $4)
ON CONFLICT (idempotency_key) DO NOTHING
RETURNING id;
```

## Dynamic SQL

```python
# Bad: injection through the value and the sort column.
db.fetch(f"SELECT id FROM users WHERE email = '{email}' ORDER BY {sort}")
# Good: bind the value, map the identifier through an allow-list.
SORTS = {"newest": "created_at DESC, id DESC", "name": "name, id"}
db.fetch(f"SELECT id FROM users WHERE email = $1 ORDER BY {SORTS[sort]}", email)
```

## A required column on a large table

```sql
-- Bad: one migration that locks the table, rewrites or scans it, and breaks old code.
ALTER TABLE orders ADD COLUMN region text NOT NULL DEFAULT 'eu';
UPDATE orders SET region = lookup_region(customer_id);
-- Good: expand, migrate, contract, each its own migration and deploy.
-- 1 expand: nullable column; new code writes it.
ALTER TABLE orders ADD COLUMN region text;
-- 2 migrate: backfill in key-range batches, then enforce without a long lock.
UPDATE orders SET region = ... WHERE id > $1 AND id <= $2 AND region IS NULL;
ALTER TABLE orders ADD CONSTRAINT orders_region_nn CHECK (region IS NOT NULL) NOT VALID;
ALTER TABLE orders VALIDATE CONSTRAINT orders_region_nn;
-- 3 contract: once no old code runs, drop the fallback path.
```

## Function on an indexed column

```sql
-- Bad: the index on email cannot serve lower(email).
SELECT id FROM users WHERE lower(email) = lower($1);
-- Good: index the expression the query uses.
CREATE INDEX CONCURRENTLY users_email_lower ON users (lower(email));
```

## Existence

```sql
-- Bad: counts every match.
SELECT count(*) > 0 FROM orders WHERE customer_id = $1;
-- Good: stops at the first.
SELECT EXISTS (SELECT 1 FROM orders WHERE customer_id = $1);
```
