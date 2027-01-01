-- An app can be excluded before its first observed launch.
CREATE TABLE excluded_apps (
    app_id INTEGER PRIMARY KEY CHECK (app_id BETWEEN 1 AND 4294967295)
) STRICT;
PRAGMA user_version = 3;
