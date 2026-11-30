use serde::Serialize;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Stopped,
    Probing,
    Online,
    Offline,
    Reconnecting,
    OffCampus,
    ProxyConflict,
    AuthFailed,
    Paused,
}

impl State {
    pub fn key(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Probing => "probing",
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Reconnecting => "reconnecting",
            Self::OffCampus => "off_campus",
            Self::ProxyConflict => "proxy_conflict",
            Self::AuthFailed => "auth_failed",
            Self::Paused => "paused",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    Open,
    Poll,
    Network,
    Wake,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Online,
    Offline,
    Unreachable,
    ProxyConflict,
    BadCredentials,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settlement {
    pub changed: bool,
    pub reconnected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Keepalive {
    state: State,
    unreachable: u8,
    failures: u32,
    wait_for_network: bool,
    was_reconnecting: bool,
    attention: Option<State>,
}

impl Keepalive {
    pub fn state(&self) -> State {
        self.state
    }

    pub fn allows(&self, trigger: Trigger) -> bool {
        trigger == Trigger::Manual
            || (!matches!(self.state, State::Paused | State::AuthFailed)
                && (!self.wait_for_network || trigger == Trigger::Network)
                && (self.state != State::ProxyConflict || trigger != Trigger::Poll))
    }

    pub fn resume(&mut self) {
        if matches!(self.state, State::Paused | State::AuthFailed | State::ProxyConflict) || self.wait_for_network {
            self.state = State::Stopped;
            self.wait_for_network = false;
            self.failures = 0;
            self.unreachable = 0;
        }
    }

    pub fn reconcile_online(&mut self) -> bool {
        let changed = self.state != State::Online;
        self.state = State::Online;
        self.unreachable = 0;
        self.failures = 0;
        self.wait_for_network = false;
        self.was_reconnecting = false;
        self.attention = Some(State::Online);
        changed
    }

    pub fn begin(&mut self, trigger: Trigger) -> bool {
        if !self.allows(trigger) {
            return false;
        }
        if matches!(trigger, Trigger::Manual | Trigger::Network | Trigger::Wake) {
            self.failures = 0;
            self.unreachable = 0;
        }
        self.wait_for_network = false;
        self.was_reconnecting = false;
        self.state = State::Probing;
        true
    }

    pub fn reconnecting(&mut self) {
        self.was_reconnecting = true;
        self.state = State::Reconnecting;
    }

    pub fn settled(&mut self, result: ResultKind) -> Settlement {
        self.unreachable = match result {
            ResultKind::Unreachable => self.unreachable.saturating_add(1),
            _ => 0,
        };
        self.failures = match result {
            ResultKind::Unreachable | ResultKind::Failed => self.failures.saturating_add(1),
            _ => 0,
        };
        self.state = match result {
            ResultKind::Online => State::Online,
            ResultKind::Unreachable if self.unreachable >= 2 => State::OffCampus,
            ResultKind::ProxyConflict => State::ProxyConflict,
            ResultKind::BadCredentials => State::AuthFailed,
            _ => State::Offline,
        };
        let reconnected = self.was_reconnecting && self.state == State::Online;
        self.was_reconnecting = false;
        let changed = self.attention != Some(self.state);
        self.attention = Some(self.state);
        Settlement { changed, reconnected }
    }

    pub fn logged_out(&mut self, pause: bool) {
        *self = Self {
            state: if pause { State::Paused } else { State::Offline },
            wait_for_network: !pause,
            ..Self::default()
        };
    }

    pub fn next_delay(&self, poll_secs: u64, retries: u32, off_campus: &str) -> Option<Duration> {
        if self.wait_for_network || matches!(self.state, State::Paused | State::AuthFailed | State::ProxyConflict) {
            return None;
        }
        let seconds = match self.state {
            State::OffCampus if off_campus == "idle" => None,
            State::OffCampus if off_campus == "slow" => Some(300),
            _ if self.unreachable == 1 => Some(3),
            _ if (1..=retries).contains(&self.failures) => {
                Some(match self.failures { 1 => 3, 2 => 10, _ => 30 })
            }
            _ => (poll_secs > 0).then_some(poll_secs),
        };
        seconds.map(Duration::from_secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_campus_rechecks_once_before_sleeping() {
        let mut engine = Keepalive::default();
        assert!(engine.begin(Trigger::Open));
        engine.settled(ResultKind::Unreachable);
        assert_eq!(engine.next_delay(0, 0, "idle"), Some(Duration::from_secs(3)));
        assert!(engine.begin(Trigger::Poll));
        engine.settled(ResultKind::Unreachable);
        assert_eq!(engine.state(), State::OffCampus);
        assert_eq!(engine.next_delay(60, 3, "idle"), None);
        assert_eq!(engine.next_delay(60, 3, "slow"), Some(Duration::from_secs(300)));
        assert!(engine.begin(Trigger::Network));
        engine.settled(ResultKind::Online);
        assert_eq!(engine.next_delay(60, 3, "idle"), Some(Duration::from_secs(60)));
    }

    #[test]
    fn logout_and_bad_credentials_do_not_auto_authenticate() {
        let mut engine = Keepalive::default();
        engine.logged_out(true);
        assert!(!engine.begin(Trigger::Network));
        assert!(!engine.begin(Trigger::Open));
        assert!(engine.begin(Trigger::Manual));
        engine.settled(ResultKind::BadCredentials);
        assert!(!engine.begin(Trigger::Wake));
        assert_eq!(engine.next_delay(60, 3, "poll"), None);
        assert!(engine.begin(Trigger::Manual));
        engine.logged_out(false);
        assert!(!engine.begin(Trigger::Poll));
        assert!(engine.begin(Trigger::Network));
    }

    #[test]
    fn transient_failures_use_capped_retry_schedule() {
        let mut engine = Keepalive::default();
        for seconds in [3, 10, 30, 60] {
            assert!(engine.begin(Trigger::Poll));
            engine.settled(ResultKind::Failed);
            assert_eq!(engine.next_delay(60, 3, "poll"), Some(Duration::from_secs(seconds)));
        }
    }

    #[test]
    fn reconnect_and_resume_transitions_are_reported() {
        let mut engine = Keepalive::default();
        assert!(engine.begin(Trigger::Open));
        let first = engine.settled(ResultKind::Online);
        assert!(first.changed && !first.reconnected);

        assert!(engine.begin(Trigger::Poll));
        engine.reconnecting();
        let recovered = engine.settled(ResultKind::Online);
        assert!(!recovered.changed && recovered.reconnected);

        engine.logged_out(true);
        assert!(!engine.allows(Trigger::Poll));
        assert!(engine.reconcile_online());
        assert_eq!(engine.state(), State::Online);

        engine.logged_out(true);
        engine.resume();
        assert!(engine.allows(Trigger::Poll));
    }
}
