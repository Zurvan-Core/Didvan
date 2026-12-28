CREATE TABLE recovery_binding (
    id INTEGER PRIMARY KEY CHECK(id=1),
    stream TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK(generation>=0)
);
