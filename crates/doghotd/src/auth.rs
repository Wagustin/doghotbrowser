//! Bearer-token authentication for agent and human endpoints.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Agent,
    Human,
}

#[derive(Clone)]
pub struct Tokens {
    agent: Vec<u8>,
    human: Vec<u8>,
}

impl Tokens {
    pub fn new(agent: impl AsRef<[u8]>, human: impl AsRef<[u8]>) -> Self {
        Self {
            agent: agent.as_ref().to_vec(),
            human: human.as_ref().to_vec(),
        }
    }

    pub fn human_open(&self) -> bool {
        self.human.is_empty()
    }

    /// Authorizes human UI/VNC endpoints. When `human_token` is unset, local/tunnel
    /// human access is open; the agent token is always rejected with 403.
    pub fn authorize_human(&self, authorization: Option<&str>) -> Result<(), u16> {
        if self.authorize(authorization) == Ok(TokenKind::Agent) {
            return Err(403);
        }
        if self.human_open() || self.authorize(authorization) == Ok(TokenKind::Human) {
            return Ok(());
        }
        Err(401)
    }

    pub fn authorize(&self, authorization: Option<&str>) -> Result<TokenKind, Unauthorized> {
        let token = authorization
            .and_then(|value| value.strip_prefix("Bearer "))
            .unwrap_or("");
        let agent = constant_time_eq(token.as_bytes(), &self.agent);
        let human = constant_time_eq(token.as_bytes(), &self.human);
        if agent && !self.agent.is_empty() {
            Ok(TokenKind::Agent)
        } else if human && !self.human.is_empty() {
            Ok(TokenKind::Human)
        } else {
            Err(Unauthorized)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unauthorized;

impl Unauthorized {
    /// HTTP status to return for a missing or invalid bearer token.
    #[allow(dead_code)]
    pub const fn status_code(self) -> u16 {
        401
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= usize::from(
            left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0),
        );
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_agent_and_human_and_rejects_invalid_tokens() {
        let tokens = Tokens::new("agent-secret", "human-secret");
        assert_eq!(
            tokens.authorize(Some("Bearer agent-secret")),
            Ok(TokenKind::Agent)
        );
        assert_eq!(
            tokens.authorize(Some("Bearer human-secret")),
            Ok(TokenKind::Human)
        );
        assert_eq!(tokens.authorize(Some("Bearer wrong")), Err(Unauthorized));
        assert_eq!(tokens.authorize(None), Err(Unauthorized));
    }

    #[test]
    fn empty_configured_token_is_never_accepted() {
        assert_eq!(Tokens::new("", "").authorize(None), Err(Unauthorized));
    }

    #[test]
    fn authorize_human_is_open_when_human_token_unset() {
        let open = Tokens::new("agent-secret", "");
        assert_eq!(open.authorize_human(None), Ok(()));
        assert_eq!(open.authorize_human(Some("Bearer agent-secret")), Err(403));
        assert_eq!(open.authorize(None), Err(Unauthorized));

        let locked = Tokens::new("agent-secret", "human-secret");
        assert_eq!(locked.authorize_human(None), Err(401));
        assert_eq!(
            locked.authorize_human(Some("Bearer agent-secret")),
            Err(403)
        );
        assert_eq!(locked.authorize_human(Some("Bearer human-secret")), Ok(()));
    }
}
