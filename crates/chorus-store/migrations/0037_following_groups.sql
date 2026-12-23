-- Whose rights follow their groups at the identity provider (`following.rs`): what the groups said at the last
-- sign-in (NULL: they decide nothing), when the provider last let the person in, and since when their apps wait
-- for them to sign in there again.
ALTER TABLE user ADD COLUMN said_admin INTEGER CHECK (said_admin IN (0, 1));
ALTER TABLE user ADD COLUMN said_guest INTEGER CHECK (said_guest IN (0, 1));
ALTER TABLE user ADD COLUMN confirmed_at INTEGER;
ALTER TABLE user ADD COLUMN paused_at INTEGER;
