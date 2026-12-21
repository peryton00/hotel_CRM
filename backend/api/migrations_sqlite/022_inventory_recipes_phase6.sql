-- Phase 6: Inventory, Recipes, Purchase Price History & Cost Snapshotting

CREATE TABLE IF NOT EXISTS recipes (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    menu_item_id TEXT NOT NULL REFERENCES menu_items(id) ON DELETE CASCADE,
    yield_quantity REAL NOT NULL DEFAULT 1.0 CHECK (yield_quantity > 0),
    preparation_notes TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (restaurant_id, menu_item_id)
);

CREATE TABLE IF NOT EXISTS recipe_ingredients (
    id TEXT PRIMARY KEY,
    recipe_id TEXT NOT NULL REFERENCES recipes(id) ON DELETE CASCADE,
    inventory_item_id TEXT NOT NULL REFERENCES inventory_items(id) ON DELETE RESTRICT,
    quantity REAL NOT NULL CHECK (quantity > 0),
    unit_of_measure TEXT NOT NULL,
    notes TEXT,
    UNIQUE (recipe_id, inventory_item_id)
);

CREATE TABLE IF NOT EXISTS ingredient_price_history (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    inventory_item_id TEXT NOT NULL REFERENCES inventory_items(id) ON DELETE CASCADE,
    cost_per_unit_paise INTEGER NOT NULL,
    previous_cost_paise INTEGER,
    source TEXT NOT NULL DEFAULT 'manual',
    notes TEXT,
    recorded_by_staff_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_ingredient_price_history_item
    ON ingredient_price_history(restaurant_id, inventory_item_id, created_at DESC);

ALTER TABLE stock_movements ADD COLUMN unit_cost_paise INTEGER;
ALTER TABLE stock_movements ADD COLUMN total_cost_paise INTEGER;
ALTER TABLE stock_movements ADD COLUMN reference_menu_item_id TEXT;

CREATE UNIQUE INDEX IF NOT EXISTS idx_stock_movements_idempotency
    ON stock_movements(restaurant_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_stock_movements_order
    ON stock_movements(restaurant_id, reference_order_id);
