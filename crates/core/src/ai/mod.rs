//! Talking to an AI with a key of the user's own: what is asked, how each service wants it written down, and what its answer
//! means. Nothing here sends anything; that is done in one place only, `shell/ai.rs`.
//!
//! The formats were read on 2027-01-02 in the documentation of OpenAI (chat completions), of Anthropic (version 2026-10-21), of
//! Google (`v1beta`) and of Ollama (how far it is like OpenAI). They change; what is not known is passed over.
mod access;
pub mod commands;
mod fault;
pub mod find;
mod models;
mod stream;
pub mod tidy;
pub mod tools;
pub mod veil;
mod write;

pub use access::{base, Access, Key, Unfit};
pub use fault::{Failure, Fault};
pub use models::{read as read_models, Model};
pub use stream::Reader;
pub use write::{models, question};

use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    #[default]
    OpenAi,
    Gemini,
    Claude,
    /// Whatever talks like OpenAI, at an address of the user's.
    Other,
}
impl Service {
    pub const ALL: [Service; 4] = [Service::OpenAi, Service::Gemini, Service::Claude, Service::Other];
}

/// All a model gets to see. It remembers nothing, so the whole conversation goes along every time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub system: String,
    pub turns: Vec<Turn>,
    pub tools: Vec<Tool>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub who: Who,
    pub parts: Vec<Part>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    User,
    Model,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    /// `kind` is what the web calls it, such as `image/png`.
    Image {
        kind: &'static str,
        bytes: Arc<[u8]>,
    },
    /// The model wants a tool to be used.
    Call(Call),
    /// What came of that. It is the user's turn, whoever used the tool.
    Result(CallResult),
    /// What a model has thought before it asked for a tool, see `Thought`.
    Thought(Thought),
}
/// Something the model may ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// Letters, digits, `_` and `-`.
    pub name: String,
    pub about: String,
    /// What it takes, as a JSON schema of an object.
    pub takes: serde_json::Value,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// JSON as the model wrote it. It may be anything, so whoever uses it has to check it.
    pub args: String,
    /// What the service wants back unchanged together with the call. Gemini refuses the next question without it.
    pub mark: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallResult {
    /// Those of the call.
    pub id: String,
    pub name: String,
    pub text: String,
    pub failed: bool,
}
/// Sealed by the service, and of no use to anybody else. Claude wants it back unchanged as long as it is using tools; it is left
/// out by itself once that is over, and with another service.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thought {
    service: Service,
    block: String,
}

/// What is heard of an answer, piece by piece. `End` always comes last, and only once.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Text(String),
    /// Only whole ones, right before the end.
    Call(Call),
    /// To be put into the turn where it came.
    Thought(Thought),
    /// In tokens, for the whole question. Not every service tells.
    Used {
        input: u32,
        output: u32,
    },
    End(Why),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Done,
    /// It waits for what the tools say.
    Calls,
    /// It ran out of room in the middle.
    Long,
    /// The service does not want to answer that.
    Refused,
    /// The answer stopped without an end.
    Cut,
    Failed(Failure),
}

/// Something to send. The address never has the key in it: addresses end up in logs.
#[derive(Clone)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// Without one it is only a look.
    pub body: Option<Vec<u8>>,
}
impl fmt::Debug for Request {
    /// The key is among the headers, and the body is nobody's business either.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Request({})", self.url)
    }
}
