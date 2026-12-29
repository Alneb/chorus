-- How often each outside service answered, hour by hour, for the page that says which of them work.
CREATE TABLE service_hour (
  -- Hours since 1970, UTC.
  hour      INTEGER NOT NULL,
  service   TEXT NOT NULL,
  ok        INTEGER NOT NULL DEFAULT 0 CHECK (ok >= 0),
  failed    INTEGER NOT NULL DEFAULT 0 CHECK (failed >= 0),
  last_ok   INTEGER,
  -- The hour's last failure, and what the service said: never an address or a key.
  failed_at INTEGER,
  failure   TEXT,
  PRIMARY KEY (hour, service)
) STRICT, WITHOUT ROWID;
