CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    limit_minutes INTEGER CHECK (limit_minutes > 0)
) STRICT;
INSERT INTO settings (id) VALUES (1);

CREATE TABLE days (
    local_day TEXT PRIMARY KEY,
    total_ns INTEGER NOT NULL DEFAULT 0 CHECK (total_ns >= 0),
    limit_minutes INTEGER CHECK (limit_minutes > 0)
) STRICT;

CREATE TABLE games (
    app_id INTEGER PRIMARY KEY CHECK (app_id BETWEEN 1 AND 4294967295),
    name TEXT NOT NULL
) STRICT;

-- UTC timestamps locate segments. Only elapsed_ns measures awake playtime.
CREATE TABLE segments (
    id INTEGER PRIMARY KEY,
    app_id INTEGER NOT NULL REFERENCES games,
    local_day TEXT NOT NULL REFERENCES days,
    start_utc_ms INTEGER NOT NULL,
    checkpoint_utc_ms INTEGER NOT NULL,
    end_utc_ms INTEGER,
    elapsed_ns INTEGER NOT NULL DEFAULT 0 CHECK (elapsed_ns >= 0)
) STRICT;
CREATE INDEX segments_by_day ON segments(local_day, app_id);
CREATE UNIQUE INDEX open_segment ON segments(app_id) WHERE end_utc_ms IS NULL;
PRAGMA user_version = 1;
