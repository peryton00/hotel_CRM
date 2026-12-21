-- Phase 8: Accounting, Suppliers, Purchase Orders, Expenses, Cash Drawer & Payroll

CREATE TABLE IF NOT EXISTS suppliers (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    contact_name TEXT,
    phone TEXT,
    email TEXT,
    address TEXT,
    gstin TEXT,
    payment_terms TEXT,
    balance_paise INTEGER NOT NULL DEFAULT 0,
    is_active INTEGER NOT NULL DEFAULT 1,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_suppliers_restaurant
    ON suppliers(restaurant_id, is_active, name);

CREATE TABLE IF NOT EXISTS purchase_orders (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    supplier_id TEXT NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,
    po_number TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'DRAFT',
    subtotal_paise INTEGER NOT NULL DEFAULT 0,
    tax_paise INTEGER NOT NULL DEFAULT 0,
    total_paise INTEGER NOT NULL DEFAULT 0,
    notes TEXT,
    ordered_at TEXT,
    received_at TEXT,
    created_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    received_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (restaurant_id, po_number)
);

CREATE INDEX IF NOT EXISTS idx_purchase_orders_restaurant
    ON purchase_orders(restaurant_id, status, created_at DESC);

CREATE TABLE IF NOT EXISTS purchase_order_items (
    id TEXT PRIMARY KEY,
    purchase_order_id TEXT NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
    inventory_item_id TEXT NOT NULL REFERENCES inventory_items(id) ON DELETE RESTRICT,
    item_name TEXT NOT NULL,
    unit_of_measure TEXT NOT NULL DEFAULT 'kg',
    quantity_ordered REAL NOT NULL CHECK (quantity_ordered > 0),
    quantity_received REAL NOT NULL DEFAULT 0,
    unit_cost_paise INTEGER NOT NULL DEFAULT 0 CHECK (unit_cost_paise >= 0),
    line_total_paise INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_po_items_order
    ON purchase_order_items(purchase_order_id);

CREATE TABLE IF NOT EXISTS expenses (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    category TEXT NOT NULL,
    description TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK (amount_paise > 0),
    payment_method TEXT NOT NULL DEFAULT 'CASH',
    expense_date TEXT NOT NULL,
    vendor_name TEXT,
    reference_number TEXT,
    recorded_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_expenses_restaurant_date
    ON expenses(restaurant_id, expense_date DESC, created_at DESC);

CREATE TABLE IF NOT EXISTS cash_drawer_sessions (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'OPEN',
    opening_float_paise INTEGER NOT NULL DEFAULT 0,
    cash_sales_paise INTEGER NOT NULL DEFAULT 0,
    cash_in_paise INTEGER NOT NULL DEFAULT 0,
    cash_out_paise INTEGER NOT NULL DEFAULT 0,
    expected_closing_paise INTEGER NOT NULL DEFAULT 0,
    actual_closing_paise INTEGER,
    discrepancy_paise INTEGER,
    opened_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    closed_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    notes TEXT,
    opened_at TEXT NOT NULL DEFAULT (datetime('now')),
    closed_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_cash_drawer_restaurant
    ON cash_drawer_sessions(restaurant_id, status, opened_at DESC);

CREATE TABLE IF NOT EXISTS cash_movements (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL REFERENCES cash_drawer_sessions(id) ON DELETE CASCADE,
    movement_type TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK (amount_paise > 0),
    reason TEXT NOT NULL,
    recorded_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_cash_movements_session
    ON cash_movements(session_id, created_at DESC);

CREATE TABLE IF NOT EXISTS staff_payroll_entries (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id) ON DELETE CASCADE,
    staff_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    entry_type TEXT NOT NULL,
    amount_paise INTEGER NOT NULL CHECK (amount_paise > 0),
    payroll_month TEXT NOT NULL,
    payment_method TEXT DEFAULT 'BANK_TRANSFER',
    notes TEXT,
    recorded_by_staff_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_staff_payroll_entries_lookup
    ON staff_payroll_entries(restaurant_id, staff_id, payroll_month, created_at DESC);
