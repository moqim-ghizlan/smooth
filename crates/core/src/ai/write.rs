//! What is sent, in the way each service wants it. Only what is needed: those that are like OpenAI do not all understand the same extras.
use super::{Access, Ask, Call, CallResult, Failure, Fault, Part, Request, Service, Who};
use serde_json::{json, Map, Value};

/// How long an answer may be where that has to be said, unless the model has less. What it thinks counts too.
const ANSWER: u32 = 16_000;
/// Made up for a call to which the service has given no number. It does not go back there.
pub(super) const OURS: &str = "smooth-";

fn headers(a: &Access) -> Vec<(&'static str, String)> {
    let mut all = vec![];
    if let Some(k) = a.key() {
        all.push(match a.service {
            Service::Claude => ("x-api-key", k.secret().to_string()),
            Service::Gemini => ("x-goog-api-key", k.secret().to_string()),
            Service::OpenAi | Service::Other => ("Authorization", format!("Bearer {}", k.secret())),
        });
    }
    if a.service == Service::Claude {
        all.push(("anthropic-version", "2026-10-21".into()));
    }
    all
}

/// Asks for the models there are.
pub fn models(a: &Access) -> Request {
    let most = match a.service {
        Service::Claude => "?limit=1000",
        Service::Gemini => "?pageSize=1000",
        Service::OpenAi | Service::Other => "",
    };
    Request { url: format!("{}/models{most}", a.base), headers: headers(a), body: None }
}

/// The name of a model, if it can be one. At Google it is a part of the address, where it must not lead anywhere else.
fn name(service: Service, model: &str) -> Option<&str> {
    let m = model.trim();
    let m = if service == Service::Gemini { m.trim_start_matches("models/") } else { m };
    let fits = match service {
        Service::Gemini => !m.contains("..") && m.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
        _ => !m.chars().any(|c| c.is_control() || c.is_whitespace()),
    };
    (fits && !m.is_empty() && m.len() <= 200).then_some(m)
}

/// A whole question. `most`: how long the answers of this model can be, if that is known.
pub fn question(a: &Access, model: &str, most: Option<u32>, ask: &Ask) -> Result<Request, Failure> {
    let model = name(a.service, model).ok_or(Failure::new(Fault::Unknown))?;
    let said = together(a.service, ask);
    let (path, body) = match a.service {
        Service::OpenAi | Service::Other => ("/chat/completions".into(), openai(a.service, model, ask, &said)),
        Service::Claude => ("/messages".into(), claude(model, most.map_or(ANSWER, |m| m.min(ANSWER)), ask, &said)),
        Service::Gemini => (format!("/models/{model}:streamGenerateContent?alt=sse"), gemini(ask, &said)),
    };
    let mut headers = headers(a);
    headers.extend([("Content-Type", "application/json".to_string()), ("Accept", "text/event-stream".to_string())]);
    Ok(Request { url: format!("{}{path}", a.base), headers, body: Some(body.to_string().into_bytes()) })
}

/// The turns without what no service takes: nothing empty, nobody twice in a row, no call that nothing came of, as after
/// somebody has pressed Stop, and no result of a call that is not there.
fn together(service: Service, ask: &Ask) -> Vec<(Who, Vec<&Part>)> {
    let all = || ask.turns.iter().flat_map(|t| &t.parts);
    let called = |id: &str| all().any(|p| matches!(p, Part::Call(c) if c.id == id));
    let done = |id: &str| all().any(|p| matches!(p, Part::Result(r) if r.id == id));
    // Thoughts are only wanted back while tools are in use, and those before may be refused.
    let says = |p: &Part| matches!(p, Part::Text(_) | Part::Image { .. });
    let last = ask.turns.iter().rposition(|t| t.who == Who::User && t.parts.iter().any(says)).unwrap_or(0);
    let mut out: Vec<(Who, Vec<&Part>)> = vec![];
    for (i, t) in ask.turns.iter().enumerate() {
        let fits = |p: &&Part| match p {
            Part::Text(s) => !s.trim().is_empty(),
            Part::Image { .. } => t.who == Who::User,
            Part::Call(c) => t.who == Who::Model && done(&c.id),
            Part::Result(r) => t.who == Who::User && called(&r.id),
            Part::Thought(x) => t.who == Who::Model && x.service == service && i > last,
        };
        let parts: Vec<&Part> = t.parts.iter().filter(fits).collect();
        match out.last_mut() {
            _ if parts.is_empty() => {}
            Some((who, before)) if *who == t.who => before.extend(parts),
            _ => out.push((t.who, parts)),
        }
    }
    // Results go first: some want them right behind the calls.
    out.iter_mut().for_each(|(_, parts)| parts.sort_by_key(|p| !matches!(p, Part::Result(_))));
    out
}
/// What a tool is to be given. Services want an object, and a model may have written something else.
fn object(args: &str) -> Value {
    serde_json::from_str(args).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))
}
fn texts(parts: &[&Part]) -> String {
    parts.iter().filter_map(|p| if let Part::Text(s) = p { Some(s.as_str()) } else { None }).collect::<Vec<_>>().join("\n")
}

fn openai(service: Service, model: &str, ask: &Ask, said: &[(Who, Vec<&Part>)]) -> Value {
    let mut messages = vec![];
    if !ask.system.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": ask.system }));
    }
    for (who, parts) in said {
        if *who == Who::Model {
            let calls: Vec<Value> = parts
                .iter()
                .filter_map(|p| if let Part::Call(c) = p { Some(json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": object(&c.args).to_string() } })) } else { None })
                .collect();
            let text = texts(parts);
            let mut m = Map::from_iter([("role".to_string(), json!("assistant"))]);
            m.insert("content".into(), if text.is_empty() { Value::Null } else { text.into() });
            if !calls.is_empty() {
                m.insert("tool_calls".into(), calls.into());
            }
            messages.push(m.into());
            continue;
        }
        for p in parts {
            if let Part::Result(r) = p {
                messages.push(json!({ "role": "tool", "tool_call_id": r.id, "content": r.text }));
            }
        }
        // Words alone go as they are, which everybody understands.
        let content = if parts.iter().any(|p| matches!(p, Part::Image { .. })) {
            let one = |p: &&Part| match p {
                Part::Text(s) => Some(json!({ "type": "text", "text": s })),
                Part::Image { kind, bytes } => Some(json!({ "type": "image_url", "image_url": { "url": format!("data:{kind};base64,{}", base64(bytes)) } })),
                _ => None,
            };
            parts.iter().filter_map(one).collect::<Vec<_>>().into()
        } else {
            Value::String(texts(parts))
        };
        if content != "" {
            messages.push(json!({ "role": "user", "content": content }));
        }
    }
    let mut body = json!({ "model": model, "messages": messages, "stream": true });
    if service == Service::OpenAi {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if !ask.tools.is_empty() {
        body["tools"] = ask.tools.iter().map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.about, "parameters": t.takes } })).collect();
    }
    body
}

fn claude(model: &str, most: u32, ask: &Ask, said: &[(Who, Vec<&Part>)]) -> Value {
    let one = |p: &&Part| match p {
        Part::Text(s) => json!({ "type": "text", "text": s }),
        Part::Image { kind, bytes } => json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": base64(bytes) } }),
        Part::Call(c) => json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": object(&c.args) }),
        Part::Result(r) => json!({ "type": "tool_result", "tool_use_id": r.id, "content": r.text, "is_error": r.failed }),
        Part::Thought(t) => object(&t.block),
    };
    let role = |who: &Who| if *who == Who::User { "user" } else { "assistant" };
    let messages: Vec<Value> = said.iter().map(|(who, parts)| json!({ "role": role(who), "content": parts.iter().map(one).collect::<Vec<_>>() })).collect();
    let mut body = json!({ "model": model, "max_tokens": most, "messages": messages, "stream": true });
    if !ask.system.trim().is_empty() {
        body["system"] = ask.system.as_str().into();
    }
    if !ask.tools.is_empty() {
        body["tools"] = ask.tools.iter().map(|t| json!({ "name": t.name, "description": t.about, "input_schema": t.takes })).collect();
    }
    body
}

fn gemini(ask: &Ask, said: &[(Who, Vec<&Part>)]) -> Value {
    let with_id = |mut v: Value, id: &str| {
        if !id.is_empty() && !id.starts_with(OURS) {
            v["id"] = id.into();
        }
        v
    };
    let call = |c: &Call| {
        let mut v = json!({ "functionCall": with_id(json!({ "name": c.name, "args": object(&c.args) }), &c.id) });
        if let Some(m) = &c.mark {
            v["thoughtSignature"] = m.as_str().into();
        }
        v
    };
    let result = |r: &CallResult| {
        let how = if r.failed { "error" } else { "result" };
        json!({ "functionResponse": with_id(json!({ "name": r.name, "response": { how: r.text } }), &r.id) })
    };
    let one = |p: &&Part| match p {
        Part::Text(s) => Some(json!({ "text": s })),
        Part::Image { kind, bytes } => Some(json!({ "inlineData": { "mimeType": kind, "data": base64(bytes) } })),
        Part::Call(c) => Some(call(c)),
        Part::Result(r) => Some(result(r)),
        Part::Thought(_) => None,
    };
    let role = |who: &Who| if *who == Who::User { "user" } else { "model" };
    let contents: Vec<Value> = said.iter().map(|(who, parts)| json!({ "role": role(who), "parts": parts.iter().filter_map(one).collect::<Vec<_>>() })).collect();
    let mut body = json!({ "contents": contents });
    if !ask.system.trim().is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": ask.system }] });
    }
    if !ask.tools.is_empty() {
        let all: Vec<Value> = ask.tools.iter().map(|t| json!({ "name": t.name, "description": t.about, "parametersJsonSchema": t.takes })).collect();
        body["tools"] = json!([{ "functionDeclarations": all }]);
    }
    body
}

fn base64(b: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { SIGNS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{Key, Thought, Tool, Turn};

    fn access(s: Service) -> Access {
        Access::new(s, "http://localhost:11434", Key::given("abc-123")).unwrap()
    }
    fn body(s: Service, ask: &Ask) -> Value {
        serde_json::from_slice(&question(&access(s), "m-1", None, ask).unwrap().body.unwrap()).unwrap()
    }
    fn turn(who: Who, parts: Vec<Part>) -> Turn {
        Turn { who, parts }
    }
    fn text(s: &str) -> Part {
        Part::Text(s.into())
    }
    const ALL: [Service; 4] = Service::ALL;

    #[test]
    fn encodes_bytes_for_the_web() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(a.as_bytes()), b);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
    #[test]
    fn the_key_is_in_a_header_and_never_in_the_address() {
        let ask = Ask { turns: vec![turn(Who::User, vec![text("Hi")])], ..Default::default() };
        for s in ALL {
            for r in [models(&access(s)), question(&access(s), "m-1", None, &ask).unwrap()] {
                assert!(!r.url.contains("abc-123") && r.body.is_none_or(|b| !String::from_utf8(b).unwrap().contains("abc-123")));
                let with: Vec<_> = r.headers.iter().filter(|h| h.1.contains("abc-123")).collect();
                let (name, value) = match s {
                    Service::Claude => ("x-api-key", "abc-123"),
                    Service::Gemini => ("x-goog-api-key", "abc-123"),
                    _ => ("Authorization", "Bearer abc-123"),
                };
                assert_eq!(with, [&(name, value.to_string())]);
            }
        }
        let none = Access::new(Service::Other, "localhost:11434", None).unwrap();
        assert_eq!((models(&none).url.as_str(), models(&none).headers.len()), ("http://localhost:11434/v1/models", 0));
        let url = |s| question(&access(s), "m-1", None, &ask).unwrap().url;
        assert_eq!(url(Service::OpenAi), "https://api.openai.com/v1/chat/completions");
        assert_eq!(url(Service::Claude), "https://api.anthropic.com/v1/messages");
        assert_eq!(url(Service::Gemini), "https://generativelanguage.googleapis.com/v1beta/models/m-1:streamGenerateContent?alt=sse");
    }
    #[test]
    fn the_name_of_a_model_leads_nowhere_else() {
        let at = |s, m: &str| question(&access(s), m, None, &Ask::default()).map(|r| r.url);
        for m in ["a/b", "a?key=1", "..", "a..b", "a#b", "a:generateContent", "a%2fb", "", "é"] {
            assert_eq!(at(Service::Gemini, m), Err(Failure::new(Fault::Unknown)), "{m}");
        }
        assert!(at(Service::Gemini, " models/gemini-9.5-flash ").unwrap().ends_with("/models/gemini-9.5-flash:streamGenerateContent?alt=sse"));
        assert!(at(Service::Other, "meta/llama-9:8b").is_ok() && at(Service::Other, "a\nb").is_err() && at(Service::OpenAi, "").is_err());
    }
    #[test]
    fn a_conversation_is_written_for_each_service() {
        let ask = Ask { system: "Be brief.".into(), turns: vec![turn(Who::User, vec![text("Hi")]), turn(Who::Model, vec![text("Hello")]), turn(Who::User, vec![text("Ça va ?")])], tools: vec![] };
        let messages =
            json!([{ "role": "system", "content": "Be brief." }, { "role": "user", "content": "Hi" }, { "role": "assistant", "content": "Hello" }, { "role": "user", "content": "Ça va ?" }]);
        assert_eq!(body(Service::OpenAi, &ask), json!({ "model": "m-1", "stream": true, "stream_options": { "include_usage": true }, "messages": messages }));
        assert_eq!(body(Service::Other, &ask), json!({ "model": "m-1", "stream": true, "messages": messages }));
        let t = |s: &str| json!([{ "type": "text", "text": s }]);
        let messages = json!([{ "role": "user", "content": t("Hi") }, { "role": "assistant", "content": t("Hello") }, { "role": "user", "content": t("Ça va ?") }]);
        assert_eq!(body(Service::Claude, &ask), json!({ "model": "m-1", "max_tokens": 16000, "stream": true, "system": "Be brief.", "messages": messages }));
        let contents = json!([{ "role": "user", "parts": [{ "text": "Hi" }] }, { "role": "model", "parts": [{ "text": "Hello" }] }, { "role": "user", "parts": [{ "text": "Ça va ?" }] }]);
        assert_eq!(body(Service::Gemini, &ask), json!({ "systemInstruction": { "parts": [{ "text": "Be brief." }] }, "contents": contents }));
        let small = question(&access(Service::Claude), "m-1", Some(4096), &ask).unwrap().body.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&small).unwrap()["max_tokens"], 4096);
    }
    #[test]
    fn a_picture_goes_along() {
        let ask = Ask { turns: vec![turn(Who::User, vec![text("What is it?"), Part::Image { kind: "image/png", bytes: b"foo"[..].into() }])], ..Default::default() };
        let content = json!([{ "type": "text", "text": "What is it?" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,Zm9v" } }]);
        assert_eq!(body(Service::OpenAi, &ask)["messages"], json!([{ "role": "user", "content": content }]));
        let content = json!([{ "type": "text", "text": "What is it?" }, { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "Zm9v" } }]);
        assert_eq!(body(Service::Claude, &ask)["messages"], json!([{ "role": "user", "content": content }]));
        let parts = json!([{ "text": "What is it?" }, { "inlineData": { "mimeType": "image/png", "data": "Zm9v" } }]);
        assert_eq!(body(Service::Gemini, &ask)["contents"], json!([{ "role": "user", "parts": parts }]));
    }
    #[test]
    fn nobody_speaks_twice_in_a_row_and_nothing_is_empty() {
        let ask = Ask {
            system: " ".into(),
            turns: vec![
                turn(Who::User, vec![text("One")]),
                turn(Who::Model, vec![text(" ")]),
                turn(Who::User, vec![text("Two")]),
                turn(Who::Model, vec![text("A")]),
                turn(Who::Model, vec![text("B")]),
                turn(Who::User, vec![]),
            ],
            tools: vec![],
        };
        assert_eq!(body(Service::Other, &ask)["messages"], json!([{ "role": "user", "content": "One\nTwo" }, { "role": "assistant", "content": "A\nB" }]));
        assert_eq!(
            body(Service::Gemini, &ask),
            json!({ "contents": [{ "role": "user", "parts": [{ "text": "One" }, { "text": "Two" }] }, { "role": "model", "parts": [{ "text": "A" }, { "text": "B" }] }] })
        );
        let c = body(Service::Claude, &ask);
        assert_eq!((c["messages"].as_array().unwrap().len(), c.get("system")), (2, None));
    }
    fn with_tools() -> Ask {
        let thought = |block: &str| Part::Thought(Thought { service: Service::Claude, block: block.into() });
        let call = |id: &str, mark: Option<&str>| Part::Call(Call { id: id.into(), name: "look".into(), args: r#"{"at":1}"#.into(), mark: mark.map(Into::into) });
        let result = |id: &str, text: &str, failed| Part::Result(CallResult { id: id.into(), name: "look".into(), text: text.into(), failed });
        Ask {
            system: String::new(),
            turns: vec![
                turn(Who::User, vec![text("Before")]),
                turn(Who::Model, vec![thought(r#"{"type":"thinking","thinking":"old","signature":"a"}"#), text("Yes")]),
                turn(Who::User, vec![text("Look")]),
                turn(Who::Model, vec![thought(r#"{"type":"thinking","thinking":"","signature":"b"}"#), call("c1", Some("m")), call("smooth-1", None), call("stopped", None)]),
                turn(Who::User, vec![result("c1", "red", false), result("smooth-1", "no", true), result("nobody", "x", false)]),
            ],
            tools: vec![Tool { name: "look".into(), about: "Looks".into(), takes: json!({ "type": "object" }) }],
        }
    }
    #[test]
    fn tools_and_what_came_of_them_are_written_for_each_service() {
        let o = body(Service::OpenAi, &with_tools());
        let call = |id: &str| json!({ "id": id, "type": "function", "function": { "name": "look", "arguments": "{\"at\":1}" } });
        assert_eq!(o["tools"], json!([{ "type": "function", "function": { "name": "look", "description": "Looks", "parameters": { "type": "object" } } }]));
        assert_eq!(o["messages"][3], json!({ "role": "assistant", "content": null, "tool_calls": [call("c1"), call("smooth-1")] }));
        assert_eq!(o["messages"][4], json!({ "role": "tool", "tool_call_id": "c1", "content": "red" }));
        assert_eq!(o["messages"].as_array().unwrap().len(), 6);
        let c = body(Service::Claude, &with_tools());
        assert_eq!(c["tools"], json!([{ "name": "look", "description": "Looks", "input_schema": { "type": "object" } }]));
        assert_eq!(c["messages"][1]["content"], json!([{ "type": "text", "text": "Yes" }]), "what it thought before is over");
        let used = |id: &str| json!({ "type": "tool_use", "id": id, "name": "look", "input": { "at": 1 } });
        assert_eq!(c["messages"][3]["content"], json!([{ "type": "thinking", "thinking": "", "signature": "b" }, used("c1"), used("smooth-1")]));
        assert_eq!(c["messages"][4]["content"][1], json!({ "type": "tool_result", "tool_use_id": "smooth-1", "content": "no", "is_error": true }));
        let g = body(Service::Gemini, &with_tools());
        assert_eq!(g["tools"], json!([{ "functionDeclarations": [{ "name": "look", "description": "Looks", "parametersJsonSchema": { "type": "object" } }] }]));
        let first = json!({ "functionCall": { "id": "c1", "name": "look", "args": { "at": 1 } }, "thoughtSignature": "m" });
        assert_eq!(g["contents"][3]["parts"], json!([first, { "functionCall": { "name": "look", "args": { "at": 1 } } }]));
        let first = json!({ "functionResponse": { "id": "c1", "name": "look", "response": { "result": "red" } } });
        assert_eq!(g["contents"][4]["parts"], json!([first, { "functionResponse": { "name": "look", "response": { "error": "no" } } }]));
    }
    #[test]
    fn results_come_before_what_the_user_adds() {
        let mut ask = with_tools();
        ask.turns.push(turn(Who::User, vec![text("And now?")]));
        ask.turns[4].parts.insert(0, text("Hm"));
        let o = body(Service::OpenAi, &ask);
        let roles: Vec<_> = o["messages"].as_array().unwrap().iter().skip(3).map(|m| m["role"].as_str().unwrap().to_string()).collect();
        assert_eq!(roles, ["assistant", "tool", "tool", "user"]);
        let c = body(Service::Claude, &ask);
        let kinds: Vec<_> = c["messages"][4]["content"].as_array().unwrap().iter().map(|m| m["type"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds, ["tool_result", "tool_result", "text", "text"]);
    }
}
