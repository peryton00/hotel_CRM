CREATE TABLE session_settlements (
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id),
    session_id TEXT NOT NULL,
    request TEXT NOT NULL,
    receipt TEXT NOT NULL,
    PRIMARY KEY (restaurant_id, session_id)
);
