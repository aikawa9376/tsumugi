//! The addresses pages are pointed at, and what a page there is called.

/// What a page at `url` is called: its site, without `www.`.
pub fn name_of(url: &str) -> String {
    let host = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .and_then(|authority| authority.rsplit('@').next())
        .map(|host| host.strip_prefix("www.").unwrap_or(host))
        .filter(|host| !host.is_empty());
    host.map_or_else(|| "New page".into(), str::to_string)
}

pub fn address(typed: &str) -> Result<String, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() || typed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Enter a web address");
    }
    let lower = typed.to_ascii_lowercase();
    let url = if lower.starts_with("https://") || lower.starts_with("http://") {
        typed.to_string()
    } else if lower.starts_with("localhost:")
        || lower.starts_with("127.0.0.1:")
        || lower.starts_with("[::1]:")
        || lower == "localhost"
        || typed.split(['/', '?', '#']).next().is_some_and(|host| {
            host.rsplit_once(':').is_some_and(|(host, port)| {
                !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
            })
        })
    {
        format!("http://{typed}")
    } else if typed.contains(':') {
        return Err("Only HTTP and HTTPS addresses can be opened");
    } else {
        format!("https://{typed}")
    };
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
        .unwrap_or_default();
    if authority.is_empty() || authority.starts_with(':') || authority.contains('\\') {
        return Err("Enter a web address with a host");
    }
    Ok(url)
}

/// `url` with a loopback address's port swapped for the port of this
/// computer `forward` makes reach it: the loopback of an environment on a
/// work machine is that machine's, which a page here cannot reach.
pub fn through_forward(
    url: &str,
    forward: impl FnOnce(u16) -> Result<u16, String>,
) -> Result<String, String> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return Ok(url.to_string());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let Some((host, port)) = authority.rsplit_once(':') else {
        return Ok(url.to_string());
    };
    let loopback = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]";
    let Some(port) = port.parse::<u16>().ok().filter(|_| loopback) else {
        return Ok(url.to_string());
    };
    let local = forward(port)?;
    Ok(format!("{scheme}://{host}:{local}{after}"))
}

/// `url` as the environment itself writes it: a loopback port that a forward
/// made here is swapped back for the port of the work machine it reaches, so
/// that the address shown goes through the forward again when entered.
pub fn shown_address(url: &str, work_port: impl FnOnce(u16) -> Option<u16>) -> String {
    through_forward(url, |local| Ok(work_port(local).unwrap_or(local)))
        .unwrap_or_else(|_| url.to_string())
}

/// Where a page goes for `typed`, an address typed or one given whole: the
/// address of a web page, with a loopback port swapped for the one `forward`
/// makes reach the environment's own loopback. Every way to point a page at an
/// address comes here, so none reaches this computer's loopback by mistake.
pub fn target(
    typed: &str,
    forward: impl FnOnce(u16) -> Result<u16, String>,
) -> Result<String, String> {
    address(typed)
        .map_err(str::to_string)
        .and_then(|url| through_forward(&url, forward))
}

pub fn allowed(url: String) -> bool {
    url == "about:blank" || address(&url).is_ok_and(|a| a == url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_accept_web_pages_and_local_development_servers() {
        for (typed, expected) in [
            (" example.com/docs ", "https://example.com/docs"),
            ("localhost:3000/a", "http://localhost:3000/a"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("[::1]:3000", "http://[::1]:3000"),
            ("dev.local:5173/a", "http://dev.local:5173/a"),
            ("https://example.com", "https://example.com"),
            ("http://localhost", "http://localhost"),
        ] {
            assert_eq!(address(typed).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn a_loopback_address_goes_through_the_forward_and_any_other_stays_as_it_is() {
        let forwarded = |url: &str| through_forward(url, |port| Ok(port + 1000));
        for (url, want) in [
            (
                "http://localhost:3000/a?b=1#c",
                "http://localhost:4000/a?b=1#c",
            ),
            ("http://127.0.0.1:8080", "http://127.0.0.1:9080"),
            ("http://[::1]:5173/", "http://[::1]:6173/"),
            ("http://example.com:3000/", "http://example.com:3000/"),
            ("https://example.com/", "https://example.com/"),
            ("http://localhost/", "http://localhost/"),
        ] {
            assert_eq!(forwarded(url).as_deref(), Ok(want), "{url}");
        }
        assert_eq!(
            through_forward("http://localhost:3000", |_| Err("not connected".into())),
            Err("not connected".into())
        );
    }

    #[test]
    fn an_address_a_page_is_opened_at_reaches_the_work_machine_as_a_typed_one_does() {
        // The details panel and resources open pages at addresses already
        // whole; on a remote environment `localhost` there is the work
        // machine's, not this computer's.
        let remote = |url: &str| target(url, |port| Ok(port + 1000));
        assert_eq!(
            remote("http://localhost:3000/a").as_deref(),
            Ok("http://localhost:4000/a")
        );
        assert_eq!(
            remote("https://example.com/").as_deref(),
            Ok("https://example.com/")
        );
        assert!(remote("file:///etc/passwd").is_err());
        let here = |url: &str| target(url, Ok);
        assert_eq!(
            here("http://localhost:3000/").as_deref(),
            Ok("http://localhost:3000/")
        );
        assert_eq!(
            target("localhost:3000", |_| Err("not connected".into())),
            Err("not connected".into())
        );
    }

    #[test]
    fn a_forwarded_address_is_shown_as_the_work_machines_own() {
        // So that entering the address again forwards the work machine's port,
        // not a port of the work machine that happens to equal the local one.
        let shown = |url: &str| shown_address(url, |local| (local == 41000).then_some(3000));
        assert_eq!(
            shown("http://localhost:41000/a?b#c"),
            "http://localhost:3000/a?b#c"
        );
        for url in [
            "http://localhost:5173/",
            "http://example.com:41000/",
            "https://example.com/",
            "about:blank",
        ] {
            assert_eq!(shown(url), url, "{url}");
        }
    }

    #[test]
    fn a_page_is_called_by_its_site() {
        for (url, name) in [
            ("https://www.google.com/search?q=rust", "google.com"),
            ("http://localhost:3000/a#b", "localhost:3000"),
            ("https://user@example.com/", "example.com"),
            ("about:blank", "New page"),
            ("", "New page"),
        ] {
            assert_eq!(name_of(url), name, "{url}");
        }
    }

    #[test]
    fn an_address_cannot_run_script_or_open_the_clients_files() {
        for typed in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "about:config",
            "https://",
            "https://a b",
            "https://a\nb",
        ] {
            assert!(address(typed).is_err(), "{typed}");
        }
    }
}
