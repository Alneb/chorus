-- chorus schema, part 9: local passwords (docs/design/AUTH.md §Password login).
--
-- A user may have a password for the plain login form and for `POST /api/auth/token`, so chorus
-- works without an identity provider. Stored as an argon2id PHC string
-- (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`): the parameters travel with the hash, so they can be
-- raised later without a migration. NULL = no password (OIDC, proxy or device keys only).
-- chorus-auth hashes and verifies; the store never sees a plaintext password.

ALTER TABLE user ADD COLUMN password_hash TEXT CHECK (password_hash IS NULL OR password_hash LIKE '$argon2id$%');
