-- Phase 5: Accurate completed-session visit counting, idempotent milestone rewards, and refund reversal safety.

CREATE TABLE IF NOT EXISTS visit_milestone_rewards (
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id),
    customer_id TEXT NOT NULL REFERENCES customers(id),
    milestone_visits INTEGER NOT NULL,
    coupon_id TEXT NOT NULL REFERENCES coupons(id),
    issued_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (customer_id, milestone_visits)
);

-- Recompute visit_count only from completed/paid, non-cancelled sessions.
DROP TRIGGER IF EXISTS link_order_customer;
CREATE TRIGGER link_order_customer AFTER UPDATE OF customer_phone_e164 ON orders
WHEN NEW.customer_id IS NULL AND length(trim(NEW.customer_phone_e164)) > 0
BEGIN
    INSERT INTO customers(id, restaurant_id, name, phone)
    SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || substr(hex(randomblob(2)),2)
           || '-8' || substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6))),
           NEW.restaurant_id, coalesce(nullif(trim(NEW.customer_name),''),'Guest'),
           CASE
               WHEN length(d)=12 AND substr(d,1,2)='91' THEN substr(d,3)
               WHEN length(d)=11 AND substr(d,1,1)='0' THEN substr(d,2)
               ELSE d
           END
    FROM (SELECT replace(replace(replace(replace(replace(trim(NEW.customer_phone_e164),' ',''),'-',''),'+',''),'(',''),')','') AS d)
    WHERE length(d)>=10 AND d NOT GLOB '*[^0-9]*' AND NOT EXISTS (
        SELECT 1 FROM customer_phone_lookup c WHERE c.restaurant_id=NEW.restaurant_id
        AND (c.digits=d OR c.digits='91'||d OR d='91'||c.digits OR substr(c.digits,-10)=substr(d,-10))
    );

    UPDATE orders SET customer_id=(
        SELECT c.id FROM customer_phone_lookup c
        WHERE c.restaurant_id=NEW.restaurant_id AND length(c.digits)>=10 AND
            (d=c.digits OR d='91'||c.digits OR c.digits='91'||d OR substr(c.digits,-10)=substr(d,-10))
        ORDER BY c.id LIMIT 1
    ) FROM (SELECT replace(replace(replace(replace(replace(trim(NEW.customer_phone_e164),' ',''),'-',''),'+',''),'(',''),')','') AS d)
    WHERE orders.id=NEW.id;

    UPDATE customers SET visit_count=(
        SELECT count(DISTINCT coalesce(nullif(o.seating_session_id,''),o.id))
        FROM orders o
        WHERE o.restaurant_id=customers.restaurant_id
          AND o.customer_id=customers.id
          AND upper(o.status)!='CANCELLED'
          AND upper(o.payment_status)='PAID'
    ), updated_at=CURRENT_TIMESTAMP
    WHERE id=(SELECT customer_id FROM orders WHERE id=NEW.id);
END;

DROP TRIGGER IF EXISTS order_visit_sync;
CREATE TRIGGER order_visit_sync AFTER UPDATE OF status, payment_status, customer_id ON orders
WHEN NEW.customer_id IS NOT NULL
BEGIN
    UPDATE customers SET visit_count=(
        SELECT count(DISTINCT coalesce(nullif(o.seating_session_id,''),o.id))
        FROM orders o
        WHERE o.restaurant_id=customers.restaurant_id
          AND o.customer_id=customers.id
          AND upper(o.status)!='CANCELLED'
          AND upper(o.payment_status)='PAID'
    ), updated_at=CURRENT_TIMESTAMP
    WHERE id=NEW.customer_id;
END;

-- Backfill existing customers so cancelled/unpaid orders are not counted as visits.
UPDATE customers SET visit_count=(
    SELECT count(DISTINCT coalesce(nullif(o.seating_session_id,''),o.id))
    FROM orders o
    WHERE o.restaurant_id=customers.restaurant_id
      AND o.customer_id=customers.id
      AND upper(o.status)!='CANCELLED'
      AND upper(o.payment_status)='PAID'
);

-- Idempotent milestone reward issuance: each milestone visit number is awarded at most once per customer.
DROP TRIGGER IF EXISTS visit_coupon;
CREATE TRIGGER visit_coupon AFTER UPDATE OF visit_count ON customers WHEN NEW.visit_count > OLD.visit_count
BEGIN
    INSERT OR IGNORE INTO visit_milestone_rewards(restaurant_id, customer_id, milestone_visits, coupon_id)
    SELECT NEW.restaurant_id, NEW.id, NEW.visit_count, c.id
    FROM reward_policy p
    JOIN coupons c ON c.restaurant_id=p.restaurant_id AND upper(c.code)=upper(json_extract(p.config,'$.couponCode'))
    WHERE p.restaurant_id=NEW.restaurant_id
      AND json_extract(p.config,'$.isActive')
      AND c.is_active
      AND NEW.visit_count > 0
      AND NEW.visit_count % max(1, json_extract(p.config,'$.targetVisits')) = 0;

    INSERT INTO reward_wallet(id, restaurant_id, coupon_id, customer_id, max_redemptions, assigned_by)
    SELECT lower(hex(randomblob(16))), NEW.restaurant_id, m.coupon_id, NEW.id, 1, 'Visit milestone'
    FROM visit_milestone_rewards m
    WHERE m.customer_id=NEW.id
      AND m.milestone_visits=NEW.visit_count
      AND changes() > 0
    ON CONFLICT(coupon_id, customer_id) DO UPDATE SET
        max_redemptions=reward_wallet.max_redemptions + 1,
        status='ACTIVE';
END;

-- Also handle refunds inserted directly with status='completed'.
DROP TRIGGER IF EXISTS customer_refund_inserted;
CREATE TRIGGER customer_refund_inserted AFTER INSERT ON refunds WHEN NEW.status='completed'
BEGIN
    UPDATE customers SET
        loyalty_points=max(0, loyalty_points + max(0, total_spend_paise - NEW.refund_amount_paise)/1000 - total_spend_paise/1000),
        total_spend_paise=max(0, total_spend_paise - NEW.refund_amount_paise)
    WHERE id=(SELECT customer_id FROM orders WHERE id=NEW.order_id);
END;
