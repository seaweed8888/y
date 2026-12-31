use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::protocol::{Packet, supported_tool};

const REPEAT_GRACE: Duration = Duration::from_secs(1);
const SESSION_LIMIT: usize = 150;

pub struct Session {
    pub key: u64,
    pub agent: String,
    pub id: String,
    pub workspace: String,
    pub repeat_since: Option<Instant>,
    pub repeated: u32,
    pub activity: &'static str,
    pub ended: bool,
}

impl Session {
    pub fn name(&self) -> String {
        let agent = agent_name(&self.agent);
        if self.agent == "ask" {
            return agent.into();
        }
        let suffix = self
            .id
            .char_indices()
            .rev()
            .nth(7)
            .map_or(0, |(pos, _)| pos);
        format!("{agent}  ·  {}", &self.id[suffix..])
    }
}

pub fn agent_name(agent: &str) -> &'static str {
    match agent {
        "codex" => "Codex",
        "claude" => "Claude Code",
        "local" => "Y request",
        _ => "Question",
    }
}

pub fn folder(workspace: &str) -> &str {
    let trimmed = workspace.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(workspace)
}

pub struct Request {
    pub id: u64,
    pub session: u64,
    pub packet: Packet,
    pub arrived: Instant,
}

impl Request {
    pub fn permission(&self) -> bool {
        self.packet.event == "PermissionRequest"
    }

    pub fn title(&self) -> String {
        if self.permission() {
            return match self.packet.tool.as_deref() {
                Some("Bash") => "Run a command?".into(),
                Some(tool) if tool.chars().count() <= 35 => format!("Allow {tool}?"),
                _ => "Allow a tool?".into(),
            };
        }
        match self.packet.event.as_str() {
            "Stop" => format!("{} finished", agent_name(&self.packet.agent)),
            _ => "Question".into(),
        }
    }

    pub fn details(&self) -> String {
        let mut text = self.packet.body.clone().unwrap_or_default();
        if let Some(tool) = &self.packet.tool
            && (text.is_empty() || tool.chars().count() > 35)
        {
            text = format!("{tool}\n{text}");
        }
        if let Some(detail) = &self.packet.detail
            && !detail.trim().is_empty()
        {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(detail);
        }
        text
    }
}

#[derive(Default)]
pub struct Model {
    pub sessions: Vec<Session>,
    pub pending: VecDeque<Request>,
    pub responses: Vec<(u64, Packet)>,
    pub paused: bool,
    pub y_all_since: Option<Instant>,
    last_session_key: u64,
}

impl Model {
    pub fn session(&self, key: u64) -> Option<&Session> {
        self.sessions.iter().find(|session| session.key == key)
    }

    pub fn request(&self, id: u64) -> Option<&Request> {
        self.pending.iter().find(|request| request.id == id)
    }

    pub fn receive(&mut self, id: u64, packet: Packet, now: Instant) -> bool {
        let event = packet.event.as_str();
        let valid_event = match packet.agent.as_str() {
            "ask" => event == "Ask",
            "local" => event == "PermissionRequest",
            "codex" | "claude" => event != "Ask",
            _ => false,
        };
        if !valid_event
            || packet.session.trim().is_empty()
            || packet.session.len() > 240
            || (event == "PermissionRequest" && !supported_tool(packet.tool.as_deref()))
        {
            return false;
        }
        let known = self
            .sessions
            .iter()
            .find(|s| s.agent == packet.agent && s.id == packet.session);
        let key = match known {
            Some(session) => session.key,
            None if matches!(
                event,
                "SessionStart"
                    | "UserPromptSubmit"
                    | "PermissionRequest"
                    | "Stop"
                    | "TurnEnded"
                    | "Ask"
            ) =>
            {
                if self.sessions.len() >= SESSION_LIMIT {
                    let old = self.sessions.iter().position(|s| s.ended).or_else(|| {
                        self.sessions.iter().position(|s| {
                            s.repeat_since.is_none()
                                && !self.pending.iter().any(|request| request.session == s.key)
                        })
                    });
                    let Some(index) = old else { return false };
                    self.sessions.remove(index);
                }
                self.last_session_key += 1;
                let workspace = packet.workspace.trim().replace('/', "\\");
                let workspace = match workspace.len() {
                    0 => "Unknown folder".into(),
                    1..=3 => workspace,
                    _ => workspace.trim_end_matches('\\').into(),
                };
                self.sessions.push(Session {
                    key: self.last_session_key,
                    agent: packet.agent.clone(),
                    id: packet.session.clone(),
                    workspace,
                    repeat_since: None,
                    repeated: 0,
                    activity: "Connected",
                    ended: false,
                });
                self.last_session_key
            }
            None => return false,
        };
        if matches!(event, "PostToolUse" | "PostToolUseFailure") {
            if packet.call.is_some() {
                let mut matches = self.pending.iter().filter(|r| {
                    r.session == key
                        && r.permission()
                        && r.packet.tool == packet.tool
                        && r.packet.call == packet.call
                });
                if let Some(request) = matches.next()
                    && matches.next().is_none()
                {
                    self.resolve(request.id, "", None);
                }
            }
            return false;
        }
        if matches!(
            event,
            "Interrupt" | "StopFailure" | "UserPromptSubmit" | "Stop" | "TurnEnded" | "SessionEnd"
        ) {
            let withdrawn: Vec<_> = self
                .pending
                .iter()
                .filter(|r| {
                    r.session == key
                        && (event != "Interrupt"
                            || packet.turn.is_none()
                            || r.packet.turn == packet.turn)
                })
                .map(|r| r.id)
                .collect();
            for id in withdrawn {
                self.resolve(id, "", None);
            }
        }
        let session = self.sessions.iter_mut().find(|s| s.key == key).unwrap();
        match event {
            "SessionEnd" => {
                session.ended = true;
                session.repeat_since = None;
                session.activity = "Ended";
            }
            "SessionStart" | "UserPromptSubmit" => {
                session.ended = false;
                session.activity = if event == "SessionStart" {
                    "Connected"
                } else {
                    "Working"
                };
            }
            "Stop" | "TurnEnded" if !session.ended => session.activity = "Finished",
            "Interrupt" | "StopFailure" if !session.ended => session.activity = "Interrupted",
            _ => {}
        }
        if self.paused || session.ended || !packet.waits() {
            if matches!(packet.agent.as_str(), "ask" | "local") {
                self.sessions.retain(|s| s.key != key);
            }
            return false;
        }
        session.activity = match event {
            "PermissionRequest" => "Needs approval",
            "Ask" => "Needs reply",
            _ => session.activity,
        };
        self.pending.push_back(Request {
            id,
            session: key,
            packet,
            arrived: now,
        });
        true
    }

    pub fn resolve(&mut self, id: u64, decision: &str, text: Option<String>) {
        let Some(index) = self.pending.iter().position(|request| request.id == id) else {
            return;
        };
        let request = self.pending.remove(index).unwrap();
        if matches!(request.packet.agent.as_str(), "ask" | "local") {
            self.sessions
                .retain(|session| session.key != request.session);
        } else if request.permission()
            && !self
                .pending
                .iter()
                .any(|r| r.session == request.session && r.permission())
            && let Some(session) = self.sessions.iter_mut().find(|s| s.key == request.session)
        {
            session.activity = if decision == "allow" {
                "Working"
            } else {
                "Connected"
            };
        }
        let answer = if decision.is_empty() {
            Packet::default()
        } else {
            Packet::answer(decision, text)
        };
        self.responses.push((id, answer));
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.y_all_since = None;
            for session in &mut self.sessions {
                session.repeat_since = None;
            }
            while let Some(request) = self.pending.front() {
                self.resolve(request.id, "", None);
            }
        }
    }

    pub fn toggle_repeat(&mut self, key: u64, now: Instant) {
        if !self.paused
            && let Some(session) = self.sessions.iter_mut().find(|s| s.key == key && !s.ended)
        {
            match session.agent.as_str() {
                "local" => {
                    self.y_all_since = self.y_all_since.is_none().then_some(now);
                }
                "codex" | "claude" => {
                    session.repeat_since = session.repeat_since.is_none().then_some(now);
                }
                _ => {}
            }
        }
    }

    pub fn enable_y_all(&mut self, now: Instant) -> bool {
        if self.paused {
            return false;
        }
        self.y_all_since.get_or_insert(now);
        true
    }

    pub fn repeat_since(&self, session: &Session) -> Option<Instant> {
        if session.agent == "local" {
            self.y_all_since
        } else {
            session.repeat_since
        }
    }

    fn deadline(&self, request: &Request) -> Option<Instant> {
        if self.paused || !request.permission() {
            return None;
        }
        let since = self.repeat_since(self.session(request.session)?)?;
        Some(request.arrived.max(since) + REPEAT_GRACE)
    }

    pub fn next_repeat(&self) -> Option<Instant> {
        self.pending
            .iter()
            .filter_map(|request| self.deadline(request))
            .min()
    }

    pub fn repeat_due(&mut self, now: Instant, alive: impl Fn(u64) -> bool) {
        let ready: Vec<_> = self
            .pending
            .iter()
            .filter(|r| self.deadline(r).is_some_and(|due| due <= now))
            .map(|r| (r.id, r.session))
            .collect();
        for (id, key) in ready {
            if alive(id) {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.key == key) {
                    session.repeated += 1;
                }
                self.resolve(id, "allow", None);
            } else {
                self.resolve(id, "", None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(agent: &str, id: &str) -> Packet {
        Packet {
            agent: agent.into(),
            session: id.into(),
            workspace: "C:\\work".into(),
            event: "PermissionRequest".into(),
            tool: Some("Bash".into()),
            ..Packet::default()
        }
    }

    #[test]
    fn repeat_is_local_to_one_session_and_pause_disarms() {
        let now = Instant::now();
        let mut model = Model::default();
        assert!(model.receive(1, approval("codex", "one"), now));
        assert!(model.receive(2, approval("claude", "one"), now));
        model.toggle_repeat(model.sessions[0].key, now);
        model.repeat_due(now + Duration::from_millis(999), |_| true);
        assert!(model.responses.is_empty());
        model.repeat_due(now + Duration::from_secs(1), |_| true);
        assert_eq!(
            (
                model.responses[0].0,
                model.responses[0].1.decision.as_deref()
            ),
            (1, Some("allow"))
        );
        assert!(model.request(2).is_some());
        model.set_paused(true);
        assert!(model.pending.is_empty());
        assert!(model.sessions.iter().all(|s| s.repeat_since.is_none()));
    }

    #[test]
    fn y_all_approves_only_direct_requests_and_pause_disarms() {
        let now = Instant::now();
        let mut model = Model::default();
        assert!(model.receive(1, approval("local", "one"), now));
        assert!(model.receive(2, approval("codex", "two"), now));
        assert!(model.enable_y_all(now));
        assert!(model.receive(3, approval("local", "three"), now));
        assert!(model.receive(4, approval("claude", "four"), now));
        model.repeat_due(now + Duration::from_millis(999), |_| true);
        assert!(model.responses.is_empty());
        model.repeat_due(now + Duration::from_secs(1), |_| true);
        let approved = model
            .responses
            .iter()
            .map(|(id, reply)| (*id, reply.decision.as_deref()));
        assert!(approved.eq([(1, Some("allow")), (3, Some("allow"))]));
        assert!(model.request(2).is_some());
        assert!(model.request(4).is_some());
        assert!(model.sessions.iter().all(|s| s.agent != "local"));

        model.set_paused(true);
        assert!(!model.enable_y_all(now));
        model.set_paused(false);
        assert!(model.receive(5, approval("local", "five"), now));
        assert!(model.next_repeat().is_none());

        let local = model.request(5).unwrap().session;
        model.toggle_repeat(local, now);
        assert_eq!(model.next_repeat(), Some(now + Duration::from_secs(1)));
        model.toggle_repeat(local, now);
        assert!(model.next_repeat().is_none());
    }

    #[test]
    fn vanished_or_interrupted_requests_are_never_repeated() {
        let now = Instant::now();
        let mut model = Model::default();
        model.receive(1, approval("codex", "one"), now);
        model.toggle_repeat(model.sessions[0].key, now);
        model.repeat_due(now + REPEAT_GRACE, |_| false);
        assert!(model.responses[0].1.decision.is_none());
        model.receive(2, approval("codex", "one"), now);
        model.receive(
            3,
            Packet {
                agent: "codex".into(),
                session: "one".into(),
                event: "Interrupt".into(),
                ..Packet::default()
            },
            now,
        );
        assert!(model.pending.is_empty());
        assert!(model.responses[1].1.decision.is_none());
    }
}
