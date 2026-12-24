use std::net::IpAddr;

/// The cookies of one login, all set by the host `from`.
pub(crate) struct Cookies {
    from: String,
    kept: Vec<Cookie>,
}

struct Cookie {
    name: String,
    value: String,
    domain: Option<String>,
}

impl Cookies {
    pub(crate) fn new(from: &str) -> Self {
        Self { from: from.to_owned(), kept: Vec::new() }
    }

    /// One `Set-Cookie` line.
    pub(crate) fn take(&mut self, line: &str) {
        let mut parts = line.split(';').map(str::trim);
        let Some((name, value)) = parts.next().and_then(|first| first.split_once('=')) else { return };
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() {
            return;
        }
        let (mut age, mut expires, mut domain) = (None, false, None);
        for part in parts {
            let (key, said) = part.split_once('=').unwrap_or((part, ""));
            let said = said.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "max-age" => age = said.parse::<i64>().ok(),
                "expires" => expires = said.contains("1970"),
                "domain" => domain = Some(said.strip_prefix('.').unwrap_or(said).to_ascii_lowercase()),
                _ => {}
            }
        }
        let domain = domain.filter(|it| !it.is_empty());
        // As a browser: nobody sets a cookie for somebody else's domain, or for a whole `com`.
        if domain.as_deref().is_some_and(|it| !of(&self.from, it)) {
            return;
        }
        let gone = age.map_or(expires, |seconds| seconds <= 0);
        let at = self.kept.iter().position(|it| it.name == name);
        if gone || value.is_empty() {
            if let Some(at) = at {
                self.kept.remove(at);
            }
            return;
        }
        let cookie = Cookie { name: name.to_owned(), value: value.to_owned(), domain };
        match at {
            Some(at) => self.kept[at] = cookie,
            None => self.kept.push(cookie),
        }
    }

    /// The value of the first cookie whose name ends so.
    pub(crate) fn value(&self, suffix: &str) -> Option<&str> {
        self.kept.iter().find(|it| it.name.ends_with(suffix)).map(|it| it.value.as_str())
    }

    /// What a request to `host` carries, but for names that end in `but`; `None` for nothing.
    pub(crate) fn header(&self, host: &str, but: Option<&str>) -> Option<String> {
        let sent: Vec<String> = self
            .kept
            .iter()
            .filter(|it| but.is_none_or(|end| !it.name.ends_with(end)))
            .filter(|it| match &it.domain {
                None => host.eq_ignore_ascii_case(&self.from),
                Some(domain) => under(host, domain),
            })
            .map(|it| format!("{}={}", it.name, it.value))
            .collect();
        (!sent.is_empty()).then(|| sent.join("; "))
    }

    /// The names alone, to show in a log.
    pub(crate) fn names(&self) -> Vec<&str> {
        self.kept.iter().map(|it| it.name.as_str()).collect()
    }
}

/// Whether `host` is `domain` or below it. Nothing is below a numeric address.
fn under(host: &str, domain: &str) -> bool {
    let (host, domain) = (host.to_ascii_lowercase(), domain.to_ascii_lowercase());
    host == domain
        || host.strip_suffix(&domain).is_some_and(|rest| rest.ends_with('.')) && host.parse::<IpAddr>().is_err()
}

/// Whether `host` may speak for `domain`: its own name, or a parent of it that isn't a whole `com`.
pub(crate) fn of(host: &str, domain: &str) -> bool {
    host.eq_ignore_ascii_case(domain) || domain.contains('.') && under(host, domain)
}
