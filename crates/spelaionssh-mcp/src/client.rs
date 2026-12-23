//! The name a call's client gives itself, for the audit. It is the client's own word: it is
//! shown to the person, and nothing is decided by it.

use rmcp::handler::server::common::{AsRequestContext, FromContextPart};
use rmcp::model::Implementation;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer};

/// Who made this call, as it named itself (`codex-cli 0.146`).
///
/// A client that says `initialize` names itself there, once. On MCP 2026-07-28 it need not say
/// it, and each request carries the name in its `_meta` instead: so the name is the call's and
/// never the connection's (`Peer::peer_info` holds only what `initialize` said).
#[derive(Clone)]
pub struct Client(String);

impl Client {
    pub fn of(context: &RequestContext<RoleServer>) -> Self {
        context
            .client_info()
            .map_or_else(Self::unknown, |client| Self::named(&client))
    }

    /// As the client says it is called.
    pub fn named(client: &Implementation) -> Self {
        Self(format!("{} {}", client.name, client.version))
    }

    /// A client that gives no name.
    pub fn unknown() -> Self {
        Self("unknown client".to_owned())
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

impl<C: AsRequestContext> FromContextPart<C> for Client {
    fn from_context_part(context: &mut C) -> Result<Self, ErrorData> {
        Ok(Self::of(context.as_request_context()))
    }
}
