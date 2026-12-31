ALTER TABLE settings ADD COLUMN warning_minutes INTEGER NOT NULL DEFAULT 20
    CHECK (warning_minutes BETWEEN 0 AND 4294967295);
ALTER TABLE settings ADD COLUMN notify_limit INTEGER NOT NULL DEFAULT 1
    CHECK (notify_limit IN (0, 1));
ALTER TABLE settings ADD COLUMN sound INTEGER NOT NULL DEFAULT 0
    CHECK (sound IN (0, 1));
-- Keep the existing behaviour for short targets: no advance warning.
UPDATE settings SET warning_minutes = 0 WHERE limit_minutes <= warning_minutes;

CREATE TABLE daily_alerts (
    local_day TEXT NOT NULL REFERENCES days,
    kind TEXT NOT NULL CHECK (kind IN ('warning', 'limit')),
    PRIMARY KEY (local_day, kind)
) STRICT;
PRAGMA user_version = 2;
