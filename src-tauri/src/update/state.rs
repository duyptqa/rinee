//! The app's one update state: what every window shows of updates.

use serde::Serialize;

use super::version::Version;

/// A release to update to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub version: Version,
    /// The release's page on GitHub.
    pub notes_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Status {
    UpToDate,
    Checking,
    Available { offer: Offer },
    Failed { error: String },
}

#[derive(Debug)]
pub struct State {
    pub status: Status,
    /// When a check last succeeded, in milliseconds since the Unix epoch.
    pub last_checked: Option<u64>,
    /// A check was asked for while one ran: it runs once that one ends.
    again: bool,
}

impl Default for State {
    fn default() -> Self {
        State { status: Status::UpToDate, last_checked: None, again: false }
    }
}

impl State {
    /// Starts a check, unless one runs already (then it runs again once
    /// that one ends).
    pub fn begin_check(&mut self) -> bool {
        match self.status {
            Status::Checking => {
                self.again = true;
                false
            }
            Status::UpToDate | Status::Available { .. } | Status::Failed { .. } => {
                self.status = Status::Checking;
                true
            }
        }
    }

    /// Ends a check with what it found, at `now` (milliseconds since the
    /// Unix epoch).
    pub fn checked(&mut self, found: Result<Option<Offer>, String>, now: u64) {
        match found {
            Ok(offer) => {
                self.status = offer.map_or(Status::UpToDate, |offer| Status::Available { offer });
                self.last_checked = Some(now);
            }
            Err(error) => self.status = Status::Failed { error },
        }
    }

    /// Whether a check was asked for during the last one; asks only once.
    pub fn take_again(&mut self) -> bool {
        std::mem::take(&mut self.again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::version::Version;

    pub(super) fn offer(version: &str) -> Offer {
        Offer { version: Version::parse(version).unwrap(), notes_url: format!("notes/{version}") }
    }

    #[test]
    fn a_check_finds_an_update_or_none() {
        let mut state = State::default();
        assert_eq!(state.status, Status::UpToDate);
        assert!(state.begin_check());
        assert_eq!(state.status, Status::Checking);
        state.checked(Ok(Some(offer("0.3.0"))), 10);
        assert_eq!(state.status, Status::Available { offer: offer("0.3.0") });
        assert_eq!(state.last_checked, Some(10));
        assert!(state.begin_check());
        state.checked(Ok(None), 20);
        assert_eq!((state.status.clone(), state.last_checked), (Status::UpToDate, Some(20)));
    }

    #[test]
    fn a_failed_check_says_why_and_keeps_when_it_last_succeeded() {
        let mut state = State::default();
        assert!(state.begin_check());
        state.checked(Ok(None), 10);
        assert!(state.begin_check());
        state.checked(Err("offline".to_owned()), 20);
        assert_eq!(state.status, Status::Failed { error: "offline".to_owned() });
        assert_eq!(state.last_checked, Some(10));
        assert!(state.begin_check());
    }

    #[test]
    fn a_check_asked_for_during_one_runs_after_it() {
        let mut state = State::default();
        assert!(state.begin_check());
        assert!(!state.take_again());
        assert!(!state.begin_check());
        state.checked(Ok(None), 10);
        assert!(state.take_again());
        assert!(!state.take_again());
    }
}
