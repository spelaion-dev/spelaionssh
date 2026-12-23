//! A tool's arguments, decoded or not (ADR-036). rmcp's own `Parameters` answers a call whose
//! arguments do not decode by itself, so the tool's handler never runs and nothing is audited.
//! This one never fails: the handler gets the arguments or the reason there are none, and
//! cannot reach the first without handling the second. Clippy refuses rmcp's in this crate
//! (`clippy.toml`).

use std::borrow::Cow;

use rmcp::ErrorData;
use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::tool::ToolCallContext;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::DeserializeOwned;

/// The arguments of a call. Its name is part of what it does: `#[tool]` takes a tool's input
/// schema from the argument whose type is called `Parameters`.
pub struct Parameters<T>(pub Result<T, Undecodable>);

/// Arguments that did not decode. The decoder's message can repeat what the agent sent, so it
/// goes back to that agent and nowhere else: this is neither `Debug` nor `Display`, to keep it
/// out of a log or an audit entry.
pub struct Undecodable(String);

impl Undecodable {
    /// What the decoder said, for the reply to the agent that sent the arguments.
    pub fn said_to_the_agent(&self) -> &str {
        &self.0
    }
}

impl<T: JsonSchema> JsonSchema for Parameters<T> {
    fn schema_name() -> Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        T::json_schema(generator)
    }
}

impl<S, T: DeserializeOwned> FromContextPart<ToolCallContext<'_, S>> for Parameters<T> {
    fn from_context_part(context: &mut ToolCallContext<'_, S>) -> Result<Self, ErrorData> {
        let arguments = context.arguments.take().unwrap_or_default();
        Ok(Self(
            serde_json::from_value(serde_json::Value::Object(arguments))
                .map_err(|error| Undecodable(error.to_string())),
        ))
    }
}
