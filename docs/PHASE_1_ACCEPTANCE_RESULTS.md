# Phase 1 acceptance results

Local verification of the Phase 1 billing workflow. Production data was not used.

| Scenario | Evidence and result |
|---|---|
| Three rounds, one payment | SQLite atomic session settlement test checks the combined receipt, rollback, and replay |
| Three rounds with coupon | Same test checks one coupon redemption and the combined discounted amount |
| ₹1,000 split three ways | Added split_acceptance_survives_restart with expected guest totals of 33334, 33333, and 33333 paise across two rounds |
| Payment retried | Existing sale and session tests check persistent idempotency and unchanged payment counts |
| Restart after payment | Existing on-disk test reopens SQLite and retries the committed request |
| Two shares paid, restart, final share paid | Added on-disk test checks occupied state, restored 33333-paise balance, retry results, final release, and exactly 100000 paise collected |
| Transaction fails partway through | Session test verifies rollback of a rejected settlement |
| Fresh visit at same table | Split test checks that a new order receives a different session |
| Refund and original invoice | Refund test checks the balance limit, repeated approval, one audit decision, and unchanged stored invoice |
| Floor immediately reflects closure | CRM service tests cover final payment and a delayed response for a newly seated table |

## Fixed during this run

Equal session shares previously summed per-round remainders. Two ₹10 rounds produced ₹6.68, ₹6.66, and ₹6.66. The backend now divides the aggregate session total first and distributes those amounts across rounds. The CRM preview uses the same aggregate division.

## Verification limits

A clean SQLite reopen and transaction rollback are automated. An operating-system kill during a disk write has not been exercised.

The PostgreSQL integration tests are explicitly ignored unless disposable database connection variables are supplied. No PostgreSQL test databases, psql, initdb, or Docker were available in this environment. Closed-session rejection on the public API and live Supabase reconciliation remain unverified end to end.

Physical printing, WhatsApp delivery, and customer-device feedback were not exercised. The consolidated document and tax-report results require visual review. Monetary refunds use proportional invoice tax allocation.

Phase 2 has not started. These limits prevent a claim that every Phase 1 acceptance scenario has passed end to end.
