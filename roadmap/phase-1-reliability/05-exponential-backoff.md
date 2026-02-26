# 05 — Exponential Backoff for 429/529

**Priority:** 🟡 P1

## What
Retry API calls on rate limit (429) and overloaded (529) responses with exponential backoff and jitter.

## Why
Rate limits and overload errors cause immediate session failure. Should be transparent retries.

## Where
- `crates/andromix-api/src/client.rs` — `send_message()` or equivalent

## How
1. Wrap the API call in a retry loop (max 3 attempts)
2. On 429/529, wait `base_delay * 2^attempt + random_jitter`
3. Base delay: 1s. Max delay: 8s. Jitter: 0-500ms.
4. Show "Rate limited, retrying in Xs..." in the TUI
5. On non-retryable errors (400, 401, 403), fail immediately

```rust
let delays = [1000, 2000, 4000]; // ms
for (attempt, delay) in delays.iter().enumerate() {
    match self.send_request(&payload).await {
        Ok(resp) if resp.status() == 429 || resp.status() == 529 => {
            let jitter = rand::random::<u64>() % 500;
            tokio::time::sleep(Duration::from_millis(delay + jitter)).await;
            continue;
        }
        Ok(resp) => return Ok(resp),
        Err(e) => return Err(e),
    }
}
```

## Acceptance
- [ ] 429 responses trigger retry with increasing delay
- [ ] 529 responses trigger retry with increasing delay
- [ ] Max 3 retries, then fail with clear error
- [ ] User sees "Retrying in Xs..." message
- [ ] Non-retryable errors fail immediately (no wasted time)

## Effort
**S** (1 hour)

## Depends on
Nothing — standalone fix
