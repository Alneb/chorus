-- chorus schema, part 10: auth hardening from the session-004 security review (docs/design/AUTH.md).
--
-- * `user.generation`: part of every URL signed for a user's browser session. `chorusd user
--   logout` bumps it, so those URLs die with the sessions (as a device's do with its generation).
-- * One identity per issuer per user: a second subject of the same IdP can never be linked to an
--   account that already has one, even if two first logins race (the review's finding 3).

ALTER TABLE user ADD COLUMN generation INTEGER NOT NULL DEFAULT 1 CHECK (generation >= 1);

CREATE UNIQUE INDEX oidc_identity_one_per_issuer ON oidc_identity(user_id, issuer);
