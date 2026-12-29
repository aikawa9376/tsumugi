//! How a computer served as a work machine is shown.
use std::time::Duration;

use tsumugi_connect::serving::Asking;

/// How often the pane asks the gateway again, so a request a client just
/// sent shows without the operator reaching for a button.
pub const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// The start of a fingerprint, as the CLI shows it.
pub fn short(fingerprint: &str) -> &str {
    fingerprint.get(..16).unwrap_or(fingerprint)
}

/// A computer's name, marked when it is this computer reaching its own
/// gateway.
pub fn named(name: &str, this_computer: bool) -> String {
    match this_computer {
        true => format!("{name} (this computer)"),
        false => name.to_string(),
    }
}

pub fn asking_hint(request: &Asking) -> String {
    let paired = match request.paired {
        true => "Paired already; pairing again keeps it paired. ",
        false => "",
    };
    format!(
        "{paired}Type the code it shows. Key {}",
        short(&request.fingerprint)
    )
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// How long ago `then` was, as a person reads it, both in seconds since the
/// Unix epoch.
pub fn since(then: u64, now: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let ago = now.saturating_sub(then);
    let (count, unit) = match ago {
        0..MINUTE => return "just now".into(),
        MINUTE..HOUR => (ago / MINUTE, "minute"),
        HOUR..DAY => (ago / HOUR, "hour"),
        _ => (ago / DAY, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

pub fn remaining_at(seconds: Option<u64>, elapsed: Duration) -> Option<u64> {
    seconds.map(|secs| secs.saturating_sub(elapsed.as_secs()))
}

pub fn format_remaining(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ticks_count_from_the_sample_and_stop_at_zero() {
        assert_eq!(remaining_at(Some(10), Duration::from_millis(1920)), Some(9));
        assert_eq!(remaining_at(Some(10), Duration::from_secs(12)), Some(0));
        assert_eq!(remaining_at(None, Duration::from_secs(1)), None);
    }

    #[test]
    fn remaining_time_shows_minutes_and_seconds() {
        assert_eq!(format_remaining(582), "9m 42s");
        assert_eq!(format_remaining(60), "1m 0s");
        assert_eq!(format_remaining(1), "1s");
        assert_eq!(format_remaining(0), "0s");
    }

    #[test]
    fn a_pairing_is_dated_by_how_long_ago_it_was() {
        let now = 10 * 24 * 60 * 60;
        assert_eq!(since(now - 5, now), "just now");
        assert_eq!(since(now - 60, now), "1 minute ago");
        assert_eq!(since(now - 3 * 60 * 60, now), "3 hours ago");
        assert_eq!(since(now - 2 * 24 * 60 * 60, now), "2 days ago");
        assert_eq!(since(now + 5, now), "just now", "a clock set back");
    }

    #[test]
    fn this_computer_reaching_its_own_gateway_is_marked() {
        assert_eq!(named("mac", true), "mac (this computer)");
        assert_eq!(named("mac", false), "mac");
    }

    #[test]
    fn a_fingerprint_is_shown_by_its_start() {
        assert_eq!(short("0123456789abcdef0123"), "0123456789abcdef");
        assert_eq!(short("0123"), "0123");
    }
}
