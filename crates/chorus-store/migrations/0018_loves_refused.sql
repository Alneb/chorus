-- When the account's service last refused a love because of this server's API key (Last.fm error 33, "Pro
-- Required", docs/design/SINKS-IMPORTS.md §"Last.fm without Pro") [G-234]. Loves aren't queued for the
-- account while it is recent (`chorus_domain::outbox::LOVES_RETRY_MS`); NULL: never, or taken since.
ALTER TABLE scrobble_account ADD COLUMN loves_refused_at INTEGER;
