//! What the windows work out about a profile's login without drawing.
use tsumugi_model::Agent;
use tsumugi_model::profile::LoginStanding;

/// Whether a login terminal can be opened in an environment, `remote` when
/// it is on a work machine, where the user logs in instead.
pub fn login_terminal(remote: bool) -> Result<(), &'static str> {
    if remote {
        Err("log in on the work machine; login terminals are unavailable from a remote window")
    } else {
        Ok(())
    }
}

/// What a profile of `agent` can do without a login, said where it shows as
/// not logged in: OpenCode runs its free models and local ones without one.
pub fn without_login(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::OpenCode => Some("Free and local models need no login."),
        Agent::Claude
        | Agent::Codex
        | Agent::Pi
        | Agent::Cursor
        | Agent::Antigravity
        | Agent::Generic => None,
    }
}

/// The login terminal an ask that waits for the terminal `after`, when one
/// is named, waits for, `waiting` being the one waited for already.
pub fn waited(waiting: Option<u128>, after: Option<u128>) -> Option<u128> {
    after.or(waiting)
}

/// The login terminal `waiting` while it is waited for still once an ask
/// that waited for the terminal `after` is answered, `standing` when the
/// CLI gave one.
pub fn still_waited(
    waiting: Option<u128>,
    after: Option<u128>,
    standing: Option<LoginStanding>,
) -> Option<u128> {
    waiting.filter(|&terminal| !ends_wait(terminal, after, standing))
}

/// Whether an answer, `standing` when the CLI gave one, ends the wait for
/// the login terminal `waited`: given once that terminal ended, or saying
/// the login is done.
pub fn ends_wait(waited: u128, after: Option<u128>, standing: Option<LoginStanding>) -> bool {
    after == Some(waited) || standing == Some(LoginStanding::LoggedIn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_waits_for_the_terminal_it_names_or_else_the_one_waited_for() {
        assert_eq!(waited(None, None), None);
        assert_eq!(waited(None, Some(7)), Some(7));
        assert_eq!(waited(Some(7), None), Some(7));
        assert_eq!(waited(Some(7), Some(8)), Some(8));
    }

    #[test]
    fn a_terminal_waited_for_is_waited_for_still_until_an_answer_ends_the_wait() {
        use LoginStanding::*;
        assert_eq!(still_waited(None, Some(7), Some(LoggedOut)), None);
        assert_eq!(still_waited(Some(7), Some(7), Some(LoggedOut)), None);
        assert_eq!(still_waited(Some(7), None, Some(LoggedIn)), None);
        assert_eq!(still_waited(Some(7), None, Some(LoggedOut)), Some(7));
        assert_eq!(still_waited(Some(7), Some(6), None), Some(7));
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn a_login_terminal_is_refused_for_an_environment_on_a_work_machine() {
        assert_eq!(login_terminal(false), Ok(()));
        assert!(login_terminal(true).is_err());
    }

    #[test]
    fn only_opencode_says_what_runs_without_a_login() {
        for agent in Agent::ALL {
            assert_eq!(
                without_login(agent).is_some(),
                agent == Agent::OpenCode,
                "{agent:?}"
            );
        }
    }

}
