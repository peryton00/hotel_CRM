# Performance and complexity review

Scope: static review of the current working tree's customer website, CRM, Rust API, SQLite/PostgreSQL read paths, synchronization, realtime delivery and backup handling. This is a new performance plan, independent of the earlier feature phases.

This review does not change application behavior. Existing uncommitted application edits were left in place. No production database queries, load tests, migrations or deployments were performed. Costs below describe code paths and growth, not measured response times. Live query plans, data sizes and device measurements are still needed before declaring the dominant production bottleneck. This is a review of the main operational paths, not a formal complexity proof for every function or third-party dependency.

## 1. How to read the estimates

There is no single time or space complexity for the whole application. Separate database execution, application CPU, network round trips, memory and stored history.

| Symbol | Meaning |
|---|---|
| N | Stored orders considered by a query |
| n | Orders currently held by the CRM |
| p | Orders returned in one page |
| i | Item rows returned for those orders |
| q | Pending local actions used during merging |
| T, M, C | Tables, catalog records, customers |
| U | Concurrent customer status streams |
| R | Restaurants with active status subscribers, per API process |
| b | Events in a sync batch, currently at most 50 for the outbox |
| E | Serialized event size in bytes |
| D | Database/backup file size in bytes |
| k | Unread queued messages per slow subscriber |

An indexed selective lookup can approach O(log N + returned rows); a scan can be O(N). Sorts can add O(N log N). Actual SQL behavior depends on indexes, statistics, predicates and the selected execution plan. A LIMIT bounds returned rows, not necessarily the work needed to find, sort or count them. Hash-map lookups below are expected O(1), not a worst-case guarantee.

## 2. Findings, ordered by operational impact

### A. Customer status streams multiply database work — critical

Evidence: `backend/api/src/routes/public_routes.rs`, `stream_public_restaurant_status` (around line 155); `backend/api/src/gateway/client.rs`, `is_restaurant_online`.

Each SSE connection starts its own task and queries the heartbeat every five seconds. Ignoring initial ticks, U streams produce roughly U/5 database queries per second, or 12U per minute. For example, 100 streams produce about 1,200 heartbeat queries/minute; this is an arithmetic illustration, not observed traffic. Each lookup is selective, but the number of repeated queries scales with customers.

The task checks whether its receiver disappeared only when sending a changed status. If the status stays unchanged, a disconnected client can leave its task querying until the 30-minute deadline. Reconnects can therefore temporarily make task count exceed active visitors.

Target: immediate cancellation on disconnect and one status monitor per restaurant per API process. DB query rate becomes approximately R/5, while fan-out still necessarily costs O(U) per status change. Bound queues and retire unused monitors. Preserve the current 35-second heartbeat freshness rule and fail-closed ordering checks.

### B. Realtime queues have no application-level memory bound — critical

Evidence: `backend/api/src/ws.rs`, `WS_CLIENTS`, `CRM_CLIENTS`, `broadcast_str` (around lines 16 and 165); public status SSE also uses an unbounded channel.

Broadcast clones the serialized event for each subscriber while holding the client-list mutex: O(U × E) copy work. For a slow receiver, queued payload memory is O(U × k × E) under a uniform backlog; k has no configured cap. Growth is a risk under sustained producer/consumer imbalance, not proof that memory currently leaks.

Target: bounded per-client queues, short lock duration, explicit lag/reconnect handling and authoritative catch-up. Share immutable encoded payloads where the transport permits. Never silently drop a payment or session-close event and assume the UI is current.

### C. SQLite order listing performs queries per order — high

Evidence: `backend/api/src/sqlite_sale.rs`, `list`, `snapshot`, `restaurant_tax_rates` (around lines 147–253).

The list path queries a count and page of IDs, then calls snapshot for every ID. Each snapshot reads the order, restaurant tax settings and items: **2 + 3p SQL statements**, excluding authentication and transaction setup. The default p=100 produces 302 statements. The result itself requires O(p+i) memory. Database work additionally includes filtering/counting N and any sort/offset work.

Target: page orders once, fetch all page items in one bounded query, read tax settings once, group items by order ID. Roughly four data queries including the count, with O(p+i) assembly memory. Keep one consistent read snapshot, item order, paise values, tax serialization and response fields unchanged.

The PostgreSQL admin list already batches item retrieval (`repositories/order_repo.rs`, `list_orders`). Reuse that pattern rather than replacing it.

### D. Public order history fans out across the small cloud pool — high

Evidence: `routes/public_routes.rs`, `get_customer_orders`, around line 634; `repositories/order_repo.rs`, `get_order`; `server.rs`, pool setup.

After finding authorized IDs, the handler runs get_order for each using try_join_all. This creates O(p) concurrent futures and O(p) database calls rather than a fixed query count. It competes for a cloud pool configured for five connections. Parallel futures do not make the database work constant-time. Returned order/item memory is O(p+i).

Target: retain the exact authorization/receipt filtering, then batch-load only authorized orders and their items. Keep tenant scoping and phone masking. Do not simply raise the pool size to hide query amplification.

### E. CRM reconciliation repeatedly scans arrays — high, low-risk optimization candidate

Evidence: `frontend/restaurant-web/src/app/data-access/services/restaurant-data.service.ts`, `refreshOrders` around 1408, `startOrderLivePolling` around 3210, `mapApiOrder` and `readTables`.

Current merge work includes scanning q pending actions for each of n local orders, scanning pending orders for each incoming order, and searching n local orders for each incoming order. Upper bound for that merge is O(nq + pn); mapping can add table lookups O(pT). With similarly sized current/incoming collections and q proportional to n, this becomes quadratic. Restoring table layout uses a find inside a loop and can be O(T²).

Target: build Maps/Sets for current orders, pending order IDs and tables once per refresh. Expected reconciliation cost becomes O(n+q+p+T+i) including item mapping, with O(n+q+T) extra lookup storage. Preserve pending edits, stable IDs, status precedence, splits and ordering.

### F. Session grouping has a quadratic legacy path and repeated callers — high correctness sensitivity

Evidence: `core/models/order-session.ts`, `groupOrdersIntoSessions`; `features/admin/orders/order-queue.component.ts`, session counts, side panel and filters around 9130–9220.

Grouping scans closure timestamps for each order sharing a seating-session ID. Its cost is O(n + sum(n_s × c_s) + sum(g log g)), where n_s is orders in a seating session, c_s its closure timestamps, and g a resulting group size. In an extreme reused legacy session, this is O(n²). With few closures per session it is closer to O(n + sum(g log g)). Temporary storage is O(n). Several computed values/methods invoke grouping independently.

Target: a shared memoized session projection; sorted closure timestamps with strict-boundary binary searches or a proven equivalent sweep. Aim for O(n log n) worst-case grouping and O(n) storage while preserving duplicate closure timestamps and all existing paid/refunded/cancelled/split separation rules. Do not regroup by table number alone.

### G. Polling remains active alongside realtime — high database/network multiplier

Evidence: CRM `startOrderLivePolling` requests `/orders?days=2` every six seconds. Customer `app/table/[token]/MenuClient.tsx` checks table status every 6 or 12 seconds while also using `watchTable`; confirmation polls every four seconds; `SettlementFeedback.tsx` checks every 15 seconds.

One CRM creates approximately 10 recent-order requests/minute even when realtime works. One table screen creates about 5–10 table checks/minute, separate from its status stream. These numbers apply only where the relevant components are mounted; do not add every timer as if all always run together. More tabs/devices multiply this work. The CRM interval has no explicit in-flight request guard, so slow requests can overlap.

Target: one request coordinator per resource, deduplicated in-flight requests, event-driven invalidation, slower fallback while realtime is healthy, bounded backoff/jitter and visibility-aware reads. On reconnect or a detected gap, reconcile with the server. Never use a cached online indicator as permission to place an order.

### H. SQLite sync repeatedly materializes unchanged state — medium/high

Evidence: `backend/api/src/sync/sqlite.rs`, `cycle` around line 247 and `flush` around line 183.

Every cycle loads all catalog records and tables, serializes the catalog for comparison, hashes each table and retains a full JSON snapshot in `last`. Baseline local work and live snapshot space are O(M+T) rows, or more precisely O(serialized bytes). Changed catalog publication clones/sends the whole catalog. Network publication is already change-filtered: it does not resend unchanged catalog content every cycle.

Outbox delivery uses up to 50 sequential HTTP calls. With b events and average request latency L, the network component is roughly b×L, excluding server work and retries. SQLite flush runs before pending guest-order import, so a backlog or failed event can delay the inbound stage. The PostgreSQL worker uses a different ordering and already has publication revisions.

Target: durable SQLite catalog/table revisions or change records updated in the same transaction as mutations, plus periodic reconciliation. Idle catalog checks should be O(1) metadata work; changed work should track the delta. Introduce bounded/fair sync scheduling and, only after protocol tests, batch transport preserving per-aggregate ordering, idempotency and acknowledgments. Include deletions/tombstones and a revision check before clearing dirty state.

### I. History, customer lists and reports need bounded access and verified indexes — medium/high

Evidence: `sqlite_guest_records.rs` customer/reservation fetch_all queries around lines 141 and 226; order list pagination; `sqlite_reports.rs`; phone predicates in `routes/public_routes.rs`; SQLite `customer_phone_lookup` view in migration 012.

SQLite customer lists materialize all matching customers: O(C) returned memory and serialization, with scan/sort costs depending on the search and indexes. The CRM initially requests `/orders` and consumes only the returned items; server defaults differ (SQLite 100, PostgreSQL 50). A page limit must not truncate an active dining session. OFFSET adds work as the page gets deeper; repeated exact counts can scan the qualifying set.

Expressions such as julianday(created_at), RIGHT(phone,10), and normalized phone views may prevent ordinary raw-column indexes from satisfying the exact predicate. Existing order/item/payment/outbox indexes are present; this is not an unindexed application. Verify with query plans before adding any index.

Target: separate complete active-session data from paginated history; tenant-scoped keyset pagination with a stable tie-breaker; server-side search; counts only when needed. Investigate normalized timestamp/phone fields or matching expression indexes. Preserve international phone identity: last-ten-digit equivalence must not become a new global uniqueness rule. Reports should aggregate bounded date ranges using verified indexes; consider summaries only if measurement justifies their extra reconciliation complexity.

### J. Browser persistence duplicates business data synchronously — medium

Evidence: `restaurant-data.service.ts`, `saveLocal` around line 5793 and its order/customer/table callers.

Despite a stale comment calling it a no-op, saveLocal calls JSON.stringify and localStorage.setItem for most keys. Saving B bytes costs O(B) serialization plus synchronous storage work and O(B) transient string space. Arrays, item objects and serialized copies coexist. Exceptions are swallowed, so quota failures may be invisible.

Target: identify which caches support offline recovery before removing any. Keep settings small; coalesce unchanged writes; bound retained display data. Use asynchronous storage only where justified, with explicit versioning and quota handling. SQLite remains authoritative for desktop transactions; do not remove pending actions while optimizing caches.

### K. Backup validation reads a whole database to check a header — high memory impact as history grows

Evidence: `backend/api/src/local_database.rs`, `verify_backup` around line 180.

std::fs::read loads D bytes merely to test the SQLite header. This adds O(D) application memory before the integrity check. A 1 GB file would require approximately 1 GB just for that buffer, apart from SQLite and other application memory. Integrity checking itself legitimately requires substantial database reads.

Target: read only the 16-byte signature, then retain the full integrity check. Header-check space becomes O(1); full validation does not become O(1) time. Review blocking filesystem work on async threads. Existing backup retention defaults to 14 copies, so retained backup storage can approach 14×D plus working/safety copies; this is a configured bound, not unlimited retention.

### L. Operational history accumulates on disk — measure before choosing retention

Orders, items, payments, invoices, audit events and sync/message queues grow with operation volume. Model stored bytes as the sum of row counts × average row sizes, plus indexes, attachments, WAL and backups. Do not confuse disk growth with active-memory complexity.

Measure acknowledged outbox growth and completed delivery history separately from pending work. Financial records, reconciliation keys and audit history need an explicit retention policy; indiscriminate cleanup can reintroduce duplicate processing or remove receipt evidence. No automatic deletion is proposed in this review.

## 3. Existing safeguards to preserve

- PostgreSQL order lists already batch items and group them with a HashMap.
- Order list limits are capped; feedback/reservation sync uses bounded cursor pages and checkpoints.
- Table broadcast invalidation already coalesces customer refreshes to at most one per second per watcher.
- Sync tracks acknowledgments/retries and avoids publishing unchanged SQLite catalog content.
- SQLite uses WAL and a four-connection operational pool. Increasing connections does not create parallel SQLite writers.
- Server transactions, idempotency constraints, session checks and exact money behavior are correctness requirements, not performance overhead to remove.

## 4. Step-by-step implementation plan

Implement each numbered stage as a small reviewable change. Do not combine financial-rule changes with performance refactors. Stages below are proposed work, not completed fixes.

### P0 — Establish a reproducible baseline and correctness gate

1. Record the source revision and preserve current uncommitted work before implementation.
2. Use disposable SQLite and PostgreSQL databases with synthetic customers/phones. No traffic generator against production Supabase or actual WhatsApp recipients.
3. Create datasets with 1,000 / 10,000 / 100,000 historical orders and realistic items, splits, refunds, open sessions and failed/pending sync events. Separately vary customer count, catalog size, active sessions and 1 / 10 / 100 simulated subscribers. Include one pathological reused legacy session.
4. Record endpoint p50/p95/p99 latency, SQL statements/request, rows scanned/returned, pool wait, transaction duration, response bytes, CRM long tasks/heap, API RSS, task/socket counts, sync backlog age and backup peak memory. Capture idle, busy, disconnected and reconnect workloads. Use EXPLAIN QUERY PLAN for SQLite; EXPLAIN (ANALYZE, BUFFERS) on disposable PostgreSQL data, not production writes.
5. Capture exact expected results for the workflows listed below. Save baseline fixtures and benchmark commands in the repository so runs are repeatable.

Exit: reproducible baseline, working correctness tests and an agreed performance budget. Do not invent current latency numbers from Big-O notation.

### P1 — Bound realtime work and stop abandoned tasks

1. Add cancellation tests and stop the status task immediately when its receiver closes, including when status never changes.
2. Share the heartbeat monitor per restaurant/process; expire unused monitors and cap retained entries.
3. Replace unbounded realtime queues with bounded delivery and explicit lag/reconnect/catch-up behavior.
4. Coalesce redundant state notifications without discarding transactional history.

Exit: disconnected task counts return to baseline promptly; a fixed restaurant's heartbeat query count does not grow linearly with its subscribers; slow-client queue memory remains bounded; reconnect restores correct table and order state. Rollback: restore the previous transport implementation while retaining the cancellation fix if independently verified.

### P2 — Remove redundant read queries and quadratic CRM merges

1. Batch SQLite order/item reads and read restaurant settings once per response.
2. Batch authorized public history reads. Keep permission selection and output masking identical.
3. Replace nested merge/table lookups with Maps/Sets. Preserve existing precedence and duplicate-handling semantics.
4. Replace full-file backup header reads with a bounded read; retain integrity checks and restore protections.

Exit: SQLite data-query count stays near four as p grows, excluding auth; public history no longer issues per-order fetches; old/new read outputs and merge outcomes match fixtures; backup header checks no longer allocate D bytes. Rollback: revert each isolated refactor without schema changes.

### P3 — Reduce repeated refreshes and session recomputation

1. Introduce shared in-flight request deduplication and prevent overlapping interval reads.
2. Prefer realtime-triggered refreshes with measured, adaptive fallback polling. Retain periodic reconciliation and reconnect catch-up.
3. Share a memoized session projection across cards, canvas, counters and details.
4. Optimize legacy closure lookup only after reference-output tests cover duplicate timestamps and boundary conditions.

Exit: healthy idle traffic drops from baseline without worse agreed update latency; hidden/unmounted views stop unnecessary polling; session membership, round order and totals match exactly. Rollback: independently disable adaptive polling or the new projection.

### P4 — Bound list growth and optimize SQL access paths

1. Measure the slow query plans first and check existing indexes in both databases.
2. Introduce complete active-session reads independently of paginated historical lists; test open sessions beyond the first 50/100 orders and across midnight.
3. Add compatible cursor pagination and server search; migrate every consumer before retiring old behavior.
4. Add only justified composite/expression indexes. If normalizing fields, use additive columns, controlled backfill, dual-write/verification and a later read switch. Treat phone deduplication as a separate reviewed migration.
5. Make history counts optional/cached where appropriate; validate date-boundary semantics before rewriting date predicates.

Exit: complete active rounds, stable pagination during inserts, correct tenant/phone isolation, and query plans that scale with selected ranges. Rollback: switch reads back; keep additive columns/indexes until safely retired. Do not drop historical data.

### P5 — Make sync proportional to changes and keep guest work responsive

1. Add durable SQLite publication revisions/dirty records inside existing write transactions, including deletes.
2. Keep the old comparison path available for shadow validation and periodic full reconciliation.
3. Schedule inbound guest work, heartbeat, table publication and outbox draining with bounded budgets; prevent a failing old event from starving unrelated work.
4. Introduce batch transport only with server support, bounded payload size and per-event acknowledgments. Preserve ordering within each affected order/session; use limited concurrency only across independent aggregates.

Exit: idle cycles avoid full catalog scans; changed state still reaches cloud; crash/retry/restart cannot lose or duplicate effects; a large outbound backlog does not block new guest orders beyond the agreed service target. Rollback: use the old publisher/transport with durable pending state retained. Do not clear queues to make tests pass.

### P6 — Bound caches, reports and retained operational data

1. Measure browser caches and establish which are required for offline recovery; coalesce writes and bound display caches.
2. Paginate large customer/reservation/history views; use virtualization only if DOM measurements justify it.
3. Optimize report queries and date-range indexes before introducing materialized summaries. Verify refunds, timezone boundaries and late-arriving sync events.
4. Inventory database/index/WAL/backup growth. Propose retention separately for acknowledged transport history and financial/audit records. Archive and verify restore before any approved purge.

Exit: browser memory plateaus under repeated refreshes; reports reconcile exactly with the ledger; recovery and offline workflows still work. Rollback: old read/cache path and retained originals remain available.

### P7 — Release gradually and verify under realistic failure conditions

1. Run all gates below on SQLite and supported PostgreSQL mode.
2. Run a sustained mixed workload including disconnects, retries, slow clients and a sync backlog. Compare against P0 at each dataset size.
3. Pilot on a test till/staging customer site, then a limited production rollout with metrics and a known rollback build.
4. Stop rollout on any money, session, duplicate-delivery or authorization mismatch regardless of speed improvement. Investigate latency/error-rate regressions against the agreed budget.

## 5. Mandatory acceptance gates

| Area | Required unchanged behavior |
|---|---|
| Dining sessions | Admin opens table; multiple rounds share one session; rounds remain separate for kitchen handling but bill together; old paid rounds never join a new visit |
| Billing | Equal/custom/item splits, coupon applied before splitting, tax/service/round-off totals, partial settlement, refunds and invoice history match exact paise results |
| Settlement | Full settlement frees the table, closes ordering locally/cloud-side, removes active session state and triggers customer feedback correctly |
| Retries | Repeated checkout/payment/sync/message requests do not duplicate financial effects; restart preserves pending work and checkpoints |
| Guests | Mandatory phone behavior, customer linkage, spend, visits, loyalty points and reward issuance remain correct |
| Realtime | Duplicate/out-of-order notifications, slow subscribers, reconnects and missed events converge to authoritative state |
| Pagination | All active sessions/rounds remain reachable beyond a page boundary; history does not skip/duplicate records when timestamps tie |
| Isolation | Tenant and receipt authorization, masking and private history access remain identical |
| Offline | Local ordering/payment/printing continues; failed cloud requests do not lose local changes; reconnect catches up |
| Recovery | Valid backup restores; malformed/truncated/corrupt backup is rejected; memory remains bounded during header validation |

Performance acceptance should use both structural checks (query count, bounded queues, no overlap, memory plateau) and measured latency. Set numerical p95 targets after P0 on named hardware/network conditions. No refactor can promise zero regressions in advance; these gates, isolated releases and rollback paths make the risk controlled and visible.

## 6. Recommended starting point

Start with P0, then P1 and the independent read/backup improvements in P2. These address database amplification, abandoned work and memory spikes before touching session/billing-sensitive grouping or the synchronization protocol. Re-rank later stages using the measured baseline rather than assuming every O(n) scan is a problem.
