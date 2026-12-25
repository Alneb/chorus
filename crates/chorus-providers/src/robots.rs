//! What a site asks of programs in its `robots.txt` (RFC 9309).

/// Whether `agent` may read `path`: the longest rule that fits it decides, and of two as long the one that allows.
pub fn allows(robots: &str, agent: &str, path: &str) -> bool {
    let rules = rules_for(robots, agent).unwrap_or_else(|| rules_for(robots, "*").unwrap_or_default());
    let fitting = rules.into_iter().filter(|(_, pattern)| fits(pattern, path));
    fitting.max_by_key(|(allow, pattern)| (pattern.len(), *allow)).is_none_or(|(allow, _)| allow)
}

/// The rules of every group that names `agent`; `None`: no group does.
fn rules_for<'r>(robots: &'r str, agent: &str) -> Option<Vec<(bool, &'r str)>> {
    let (mut named, mut in_names, mut found) = (false, false, None);
    for line in robots.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let Some((key, value)) = line.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim())) else {
            continue;
        };
        match key.as_str() {
            "user-agent" => {
                named = (in_names && named) || value.eq_ignore_ascii_case(agent);
                in_names = true;
                if named {
                    found.get_or_insert_with(Vec::new);
                }
            }
            "allow" | "disallow" => {
                in_names = false;
                // "Disallow:" alone closes nothing.
                if named && !value.is_empty() {
                    found.get_or_insert_with(Vec::new).push((key == "allow", value));
                }
            }
            _ => {}
        }
    }
    found
}

/// `*` stands for anything, and a last `$` for the path's end.
fn fits(pattern: &str, path: &str) -> bool {
    let (pattern, to_end) = pattern.strip_suffix('$').map_or((pattern, false), |p| (p, true));
    let mut parts = pattern.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return !to_end || rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if to_end && parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some((_, after)) = rest.split_once(part) else { return false };
        rest = after;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_rule_of_the_own_group_decides() {
        let robots = "Sitemap: https://x\nUser-agent: *\nDisallow: /api/\nDisallow: /*_cb$\nAllow: /api/open # yes\n\n\
            User-agent: Other\nUser-agent: Greedy\nDisallow: /\n\nUser-agent: polite\nDisallow:\n";
        let may = |agent: &str, path: &str| allows(robots, agent, path);
        assert!(may("chorus", "/feed") && may("chorus", "/api/open/1"));
        assert!(!may("chorus", "/api/secret") && !may("chorus", "/a/b_cb"));
        assert!(may("chorus", "/a/b_cb/c"), "not at the end");
        assert!(!may("other", "/feed") && !may("greedy", "/feed"), "both names share the rules");
        assert!(may("polite", "/api/secret"), "its own group, not everybody's");
        assert!(allows("", "chorus", "/feed") && !allows("User-agent: chorus\nDisallow: /", "chorus", "/feed"));
    }
}
