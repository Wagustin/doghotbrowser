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
}
