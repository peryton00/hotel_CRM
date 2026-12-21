ALTER TABLE sync_outbox ADD COLUMN IF NOT EXISTS next_retry_at TIMESTAMPTZ;

CREATE INDEX IF NOT EXISTS idx_sync_outbox_retry
    ON sync_outbox(status, next_retry_at);

CREATE INDEX IF NOT EXISTS idx_orders_restaurant_status_created
    ON orders(restaurant_id, status, created_at);
