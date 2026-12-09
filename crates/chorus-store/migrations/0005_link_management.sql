-- M2: MusicBrainz in the resolver, and link management (docs/design/SCROBBLES.md §Matching and
-- §Link management). Conventions as in 0001 (STRICT, wire-name CHECKs, Unix milliseconds).

-- ───────────────────── listen_link: one more method ─────────────────────

-- `chorus_domain::link::LinkMethod` gained `musicbrainz`. SQLite can't change a CHECK in place,
-- so the table is rebuilt with the same columns and rows. Nothing references listen_link, so
-- dropping the old table is safe with foreign keys on.
CREATE TABLE listen_link_new (
    user_id       INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key     TEXT    NOT NULL CHECK (length(messy_key) = 32),
    recording_id  INTEGER NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
    method        TEXT    NOT NULL CHECK (method IN ('manual','library','mbid','isrc','library_text','musicbrainz')),
    confidence    REAL    NOT NULL CHECK (confidence BETWEEN 0.0 AND 1.0),
    why           TEXT    NOT NULL CHECK (length(trim(why)) > 0),
    linked_at     INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;
INSERT INTO listen_link_new (user_id, messy_key, recording_id, method, confidence, why, linked_at)
    SELECT user_id, messy_key, recording_id, method, confidence, why, linked_at FROM listen_link;
DROP TABLE listen_link;
ALTER TABLE listen_link_new RENAME TO listen_link;
CREATE INDEX listen_link_by_recording ON listen_link(recording_id);

-- ───────────────────── a person's "leave this unlinked" ─────────────────────

-- A key a person unlinked on purpose (the link was wrong and there is no right one in the
-- library). The resolver skips it, so the wrong link doesn't come back on the next sweep; a manual
-- link removes the row. Separate from listen_link so a link always names a recording.
CREATE TABLE listen_link_block (
    user_id     INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    messy_key   TEXT    NOT NULL CHECK (length(messy_key) = 32),
    decided_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, messy_key)
) STRICT, WITHOUT ROWID;

-- ───────────────────── the MusicBrainz lookup cache ─────────────────────

-- What MusicBrainz said about a text (a MessyKey), so the same text is never looked up twice:
-- `matched` keeps the accepted recording (as JSON, `chorus_domain::matching::MbRecording`, so the
-- library can be matched against it again after a scan without asking MusicBrainz), `no_match`
-- keeps when to ask again (ListenBrainz's backoff: a day, doubling, at most 32 days; MusicBrainz
-- grows). Failures (network, 503) are never stored: tuna's lesson, a transient error is not an
-- answer. Not per user: MusicBrainz's answer about a text is the same for everyone.
CREATE TABLE mb_lookup (
    messy_key       TEXT    PRIMARY KEY CHECK (length(messy_key) = 32),
    outcome         TEXT    NOT NULL CHECK (outcome IN ('matched','no_match')),
    recording_mbid  TEXT    CHECK (recording_mbid IS NULL OR length(recording_mbid) = 36),
    hit             TEXT    CHECK (hit IS NULL OR json_valid(hit)),
    score           REAL    CHECK (score IS NULL OR score BETWEEN 0.0 AND 1.0),
    why             TEXT,
    -- How many lookups found nothing in a row (the backoff doubles with each).
    misses          INTEGER NOT NULL DEFAULT 0 CHECK (misses >= 0),
    looked_up_at    INTEGER NOT NULL,
    check_again_at  INTEGER,
    CHECK ((outcome = 'matched') = (recording_mbid IS NOT NULL AND hit IS NOT NULL AND score IS NOT NULL AND why IS NOT NULL)),
    CHECK ((outcome = 'no_match') = (check_again_at IS NOT NULL))
) STRICT, WITHOUT ROWID;
CREATE INDEX mb_lookup_due ON mb_lookup(check_again_at) WHERE outcome = 'no_match';
