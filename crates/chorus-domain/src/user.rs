//! A local user's name: the one rule every way of creating a user goes through (the admin API,
//! `chorusd user add`, a first OIDC login).
//!
//! Names are unique case-insensitively (the schema's `user_name` index): `Alice` and `alice` are
//! one user, because people share playlists by typing a name. A name never contains `@`, so a
//! local name can never look like `someone@another.server` (design/SCHEMA-AUDIT.md §Several
//! servers), nor `/` (it appears in paths and URLs).

use std::fmt;

crate::wire_enum! {
    /// What an account is to this server's owner.
    pub enum Standing {
        /// Shares the library.
        Member = "member",
        /// Streams and keeps lists of its own, and never sees the library (docs/design/GUESTS.md).
        Guest = "guest",
    }
}

impl Standing {
    pub const fn of(guest: bool) -> Self {
        if guest { Self::Guest } else { Self::Member }
    }

    pub const fn is_guest(self) -> bool {
        matches!(self, Self::Guest)
    }
}

/// A valid local user name: trimmed, not blank, without `@` or `/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserName(String);

/// Why a name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadUserName {
    #[error("a user name can't be blank")]
    Blank,
    #[error("a user name can't contain `@` or `/`")]
    Reserved,
}

impl UserName {
    /// A name typed by an admin. Surrounding spaces are dropped.
    pub fn parse(raw: &str) -> Result<Self, BadUserName> {
        let name = raw.trim();
        // SQLite counts a text up to its first NUL.
        if name.is_empty() || name.contains('\0') {
            return Err(BadUserName::Blank);
        }
        if name.contains(['@', '/']) {
            return Err(BadUserName::Reserved);
        }
        Ok(Self(name.to_owned()))
    }

    /// A name from an identity provider's claim. Many IdPs use the e-mail address as the
    /// username, so an e-mail keeps its local part (`alice@example.org` → `alice`).
    pub fn from_idp_claim(raw: &str) -> Result<Self, BadUserName> {
        let raw = raw.trim();
        Self::parse(raw.split_once('@').map_or(raw, |(local, _)| local))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UserName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_refuse_at_and_slash() {
        assert_eq!(UserName::parse("  alice ").unwrap().as_str(), "alice");
        assert_eq!(UserName::parse("  "), Err(BadUserName::Blank));
        assert_eq!(UserName::parse("\0"), Err(BadUserName::Blank));
        assert_eq!(UserName::parse("a@b"), Err(BadUserName::Reserved));
        assert_eq!(UserName::parse("a/b"), Err(BadUserName::Reserved));
    }

    #[test]
    fn an_idp_email_keeps_its_local_part() {
        assert_eq!(UserName::from_idp_claim("alice@example.org").unwrap().as_str(), "alice");
        assert_eq!(UserName::from_idp_claim("bob").unwrap().as_str(), "bob");
        assert_eq!(UserName::from_idp_claim("@example.org"), Err(BadUserName::Blank));
    }
}
