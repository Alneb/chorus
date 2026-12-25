//! What a person may do, by their groups at the identity provider (docs/design/AUTH.md §"Groups"). Every way in
//! that names groups uses it: the browser login, the device flow, and the proxy's `Remote-Groups`.

use chorus_store::Says;

/// The groups that give rights. An unset one decides nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleGroups {
    /// Members administer the server; nobody else does.
    pub admin: Option<String>,
    /// These are members, each with a library of their own. Read only beside `guest`.
    pub member: Option<String>,
    /// Members are guests (docs/design/GUESTS.md), and a new person starts as one unless a group says otherwise.
    pub guest: Option<String>,
}

impl RoleGroups {
    /// Whether any group decides anything.
    pub const fn any(&self) -> bool {
        self.admin.is_some() || self.guest.is_some()
    }

    /// What these groups decide; `None` when nobody named them. An administrator is never a guest; of the other
    /// two, `guest` counts more. In neither: nothing is said, so whoever is here stays what they are.
    pub fn says(&self, groups: Option<&[String]>) -> Option<Says> {
        let groups = groups?;
        let within = |g: &Option<String>| g.as_ref().map(|g| groups.contains(g));
        let admin = within(&self.admin);
        let guest = match within(&self.guest) {
            None => None,
            Some(_) if admin == Some(true) => Some(false),
            Some(true) => Some(true),
            Some(false) => within(&self.member).filter(|m| *m).map(|_| false),
        };
        Some(Says { admin, guest })
    }

    /// Whether a new person starts as a guest: with a guest group, everybody a group doesn't let in further.
    pub fn starts_as_guest(&self, says: Option<Says>) -> bool {
        self.guest.is_some() && says.and_then(|s| s.guest) != Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_wins_over_guest_and_guest_over_member() {
        let name = |g: &str| Some(g.to_owned());
        let all =
            RoleGroups { admin: name("chorus-admin"), member: name("chorus-member"), guest: name("chorus-guest") };
        let says = |roles: &RoleGroups, groups: &[&str]| {
            let groups: Vec<String> = groups.iter().map(|g| (*g).to_owned()).collect();
            let s = roles.says(Some(&groups)).unwrap();
            (s.admin, s.guest, roles.starts_as_guest(Some(s)))
        };
        assert_eq!(says(&all, &["chorus-admin", "chorus-guest"]), (Some(true), Some(false), false));
        assert_eq!(says(&all, &["chorus-member", "chorus-guest"]), (Some(false), Some(true), true));
        assert_eq!(says(&all, &["chorus-member"]), (Some(false), Some(false), false));
        assert_eq!(says(&all, &["others"]), (Some(false), None, true), "in neither: a new person is a guest");
        assert!(all.says(None).is_none() && all.starts_as_guest(None), "nobody named the groups");
        // Without a guest group, all is as it was before there was one.
        let before = RoleGroups { guest: None, ..all };
        assert_eq!(says(&before, &["chorus-member"]), (Some(false), None, false));
        assert_eq!(says(&before, &["chorus-guest", "chorus-admin"]), (Some(true), None, false));
        assert!(before.any() && !RoleGroups::default().any());
    }
}
