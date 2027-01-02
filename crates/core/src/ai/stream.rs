//! Reads an answer while it arrives. It can be cut anywhere, in the middle of a letter too, so nothing is read before its line is
//! whole. Whatever makes no sense is passed over, and what has arrived before an error stays.
use super::write::OURS;
use super::{Access, Call, Event, Failure, Fault, Key, Service, Thought, Why};
use serde_json::{Map, Value};

/// More tools at once than anybody needs.
const CALLS: usize = 64;

/// The lines behind `data:` of what the web calls server-sent events.
#[derive(Default)]
struct Lines {
    line: Vec<u8>,
    /// The last line ended with `\r`, and a `\n` behind it belongs to that.
    cr: bool,
    /// Lines that only make sense together.
    data: String,
}
impl Lines {
    fn feed(&mut self, bytes: &[u8], out: &mut Vec<String>) {
        for b in bytes {
            let second = std::mem::take(&mut self.cr) && *b == b'\n';
            match b {
                _ if second => {}
                b'\n' | b'\r' => {
                    self.cr = *b == b'\r';
                    self.take(out);
                }
                _ => self.line.push(*b),
            }
        }
    }
    fn take(&mut self, out: &mut Vec<String>) {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(std::mem::take(&mut self.data));
            }
            return;
        }
        let line = String::from_utf8_lossy(&line);
        let Some(d) = line.trim_start_matches('\u{feff}').strip_prefix("data:") else { return };
        let d = d.strip_prefix(' ').unwrap_or(d);
        // Nearly always one line is all, and some forget the empty one behind it.
        if self.data.is_empty() && (d.trim() == "[DONE]" || serde_json::from_str::<serde::de::IgnoredAny>(d).is_ok()) {
            return out.push(d.into());
        }
        if !self.data.is_empty() {
            self.data.push('\n');
        }
        self.data += d;
    }
}

/// What Claude is writing at the moment.
enum Block {
    Thought(Map<String, Value>),
    Call,
    Other,
}

pub struct Reader {
    service: Service,
    /// To take it out of what an error says.
    key: Option<Key>,
    lines: Lines,
    block: Block,
    /// With the number by which the service tells them apart.
    calls: Vec<(Option<u64>, Call)>,
    used: Option<(u32, u32)>,
    why: Option<Why>,
    /// Something has come that is an answer.
    heard: bool,
    over: bool,
}
impl Reader {
    pub fn new(a: &Access) -> Reader {
        Reader { service: a.service, key: a.key.clone(), lines: Lines::default(), block: Block::Other, calls: vec![], used: None, why: None, heard: false, over: false }
    }
    /// The next piece of the answer, as it comes. Words that come together are one event.
    pub fn hear(&mut self, bytes: &[u8]) -> Vec<Event> {
        let (mut lines, mut out) = (vec![], vec![]);
        if !self.over {
            self.lines.feed(bytes, &mut lines);
        }
        self.read(lines, &mut out);
        out
    }
    /// Nothing more comes. After this there has been an `End`.
    pub fn end(&mut self) -> Vec<Event> {
        let (mut lines, mut out) = (vec![], vec![]);
        // The last line need not have an end, nor an empty one behind it.
        self.lines.feed(b"\n\n", &mut lines);
        self.read(lines, &mut out);
        let why = self.why.take().unwrap_or(if self.heard { Why::Cut } else { Why::Failed(Failure::new(Fault::Strange)) });
        self.finish(why, &mut out);
        out
    }
    fn read(&mut self, lines: Vec<String>, out: &mut Vec<Event>) {
        for l in lines {
            if self.over {
                return;
            }
            if l.trim() == "[DONE]" {
                self.heard = true;
                let why = self.why.take().unwrap_or(Why::Done);
                self.finish(why, out);
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            if v.get("error").is_some_and(|e| !e.is_null()) {
                let f = Failure::told(200, &v, self.key.as_ref());
                self.finish(Why::Failed(f), out);
                continue;
            }
            match self.service {
                Service::OpenAi | Service::Other => self.openai(&v, out),
                Service::Claude => self.claude(&v, out),
                Service::Gemini => self.gemini(&v, out),
            }
        }
    }
    fn finish(&mut self, why: Why, out: &mut Vec<Event>) {
        if std::mem::replace(&mut self.over, true) {
            return;
        }
        // Without an end the last one may not be whole, and half an order is none.
        let whole = matches!(why, Why::Done | Why::Calls);
        let calls = if whole { std::mem::take(&mut self.calls) } else { vec![] };
        let why = match why {
            // Not everybody says it.
            Why::Done if !calls.is_empty() => Why::Calls,
            Why::Calls if calls.is_empty() => Why::Done,
            w => w,
        };
        // A conversation has many answers, and no two calls in it may be called the same.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for (i, (_, mut c)) in calls.into_iter().enumerate() {
            if c.id.is_empty() {
                c.id = format!("{OURS}{now:x}-{i}");
            }
            if c.args.trim().is_empty() {
                c.args = "{}".into();
            }
            out.push(Event::Call(c));
        }
        if let Some((input, output)) = self.used {
            out.push(Event::Used { input, output });
        }
        out.push(Event::End(why));
    }
    fn text(&mut self, s: &Value, out: &mut Vec<Event>) {
        let Some(s) = s.as_str().filter(|s| !s.is_empty()) else { return };
        match out.last_mut() {
            Some(Event::Text(t)) => t.push_str(s),
            _ => out.push(Event::Text(s.into())),
        }
    }

    fn openai(&mut self, v: &Value, out: &mut Vec<Event>) {
        self.heard |= v["choices"].is_array();
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.used = Some((number(&u["prompt_tokens"]), number(&u["completion_tokens"])));
        }
        let c = &v["choices"][0];
        let d = &c["delta"];
        self.text(&d["content"], out);
        self.text(&d["refusal"], out);
        for part in d["tool_calls"].as_array().into_iter().flatten() {
            let (index, id) = (part["index"].as_u64(), part["id"].as_str().unwrap_or(""));
            // The pieces of one have the same number, and only the first has the id. Some give every whole one the same number.
            let same = |(i, c): &(Option<u64>, Call)| (*i == index || index.is_none()) && (id.is_empty() || c.id.is_empty() || c.id == id);
            let at = self.calls.iter().rposition(same).unwrap_or(self.calls.len());
            if at == self.calls.len() {
                if at == CALLS {
                    continue;
                }
                self.calls.push((index, Call::default()));
            }
            let call = &mut self.calls[at].1;
            if call.id.is_empty() {
                call.id = id.into();
            }
            let f = &part["function"];
            if call.name.is_empty() {
                call.name = f["name"].as_str().unwrap_or("").into();
            }
            match &f["arguments"] {
                Value::String(s) => call.args += s,
                v if v.is_object() => call.args = v.to_string(),
                _ => {}
            }
        }
        // The numbers may still come after it.
        if let Some(r) = c["finish_reason"].as_str().filter(|r| !r.is_empty()) {
            self.why = Some(match r {
                "length" => Why::Long,
                "tool_calls" | "function_call" => Why::Calls,
                "content_filter" => Why::Refused,
                _ => Why::Done,
            });
        }
    }

    fn claude(&mut self, v: &Value, out: &mut Vec<Event>) {
        let d = &v["delta"];
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                self.heard = true;
                self.count(&v["message"]["usage"]);
            }
            "content_block_start" => {
                let b = &v["content_block"];
                self.block = match (b["type"].as_str().unwrap_or(""), b.as_object()) {
                    ("thinking" | "redacted_thinking", Some(b)) => Block::Thought(b.clone()),
                    ("tool_use", _) if self.calls.len() < CALLS => {
                        let word = |k: &str| b[k].as_str().unwrap_or("").to_string();
                        // What it takes comes piece by piece, unless it is there already.
                        let args = b["input"].as_object().filter(|o| !o.is_empty()).map_or(String::new(), |o| Value::from(o.clone()).to_string());
                        self.calls.push((None, Call { id: word("id"), name: word("name"), args, mark: None }));
                        Block::Call
                    }
                    _ => {
                        self.text(&b["text"], out);
                        Block::Other
                    }
                };
            }
            "content_block_delta" => match (d["type"].as_str().unwrap_or(""), &mut self.block) {
                ("text_delta", _) => self.text(&d["text"], out),
                ("input_json_delta", Block::Call) => {
                    if let (Some((_, c)), Some(s)) = (self.calls.last_mut(), d["partial_json"].as_str()) {
                        c.args += s;
                    }
                }
                ("thinking_delta", Block::Thought(b)) => {
                    if let (Value::String(t), Some(s)) = (b.entry("thinking").or_insert_with(|| "".into()), d["thinking"].as_str()) {
                        t.push_str(s);
                    }
                }
                ("signature_delta", Block::Thought(b)) => drop(b.insert("signature".into(), d["signature"].clone())),
                _ => {}
            },
            "content_block_stop" => {
                if let Block::Thought(b) = std::mem::replace(&mut self.block, Block::Other) {
                    out.push(Event::Thought(Thought { service: Service::Claude, block: Value::Object(b).to_string() }));
                }
            }
            "message_delta" => {
                self.count(&v["usage"]);
                if let Some(r) = d["stop_reason"].as_str() {
                    self.why = Some(match r {
                        "max_tokens" | "model_context_window_exceeded" => Why::Long,
                        "tool_use" => Why::Calls,
                        "refusal" | "schema_enforcement_failed" => Why::Refused,
                        _ => Why::Done,
                    });
                }
            }
            "message_stop" => {
                let why = self.why.take().unwrap_or(Why::Done);
                self.finish(why, out);
            }
            _ => {}
        }
    }
    /// What it has read is told at the beginning, what it has written again and again.
    fn count(&mut self, u: &Value) {
        if !u.is_object() {
            return;
        }
        let read = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().fold(0u32, |n, k| n.saturating_add(number(&u[*k])));
        let (before, _) = self.used.unwrap_or_default();
        self.used = Some((read.max(before), number(&u["output_tokens"])));
    }

    fn gemini(&mut self, v: &Value, out: &mut Vec<Event>) {
        self.heard |= ["candidates", "promptFeedback", "usageMetadata"].iter().any(|k| v.get(k).is_some());
        if let Some(u) = v.get("usageMetadata").filter(|u| u.is_object()) {
            self.used = Some((number(&u["promptTokenCount"]), number(&u["candidatesTokenCount"]).saturating_add(number(&u["thoughtsTokenCount"]))));
        }
        if v["promptFeedback"]["blockReason"].is_string() {
            self.why = Some(Why::Refused);
        }
        let c = &v["candidates"][0];
        for p in c["content"]["parts"].as_array().into_iter().flatten() {
            // What it thinks is not for the user.
            if p["thought"] != true {
                self.text(&p["text"], out);
            }
            if let Some(f) = p.get("functionCall").filter(|f| f.is_object() && self.calls.len() < CALLS) {
                let word = |v: &Value| v.as_str().unwrap_or("").to_string();
                let args = f.get("args").filter(|a| a.is_object()).map_or(String::new(), Value::to_string);
                self.calls.push((None, Call { id: word(&f["id"]), name: word(&f["name"]), args, mark: p["thoughtSignature"].as_str().map(Into::into) }));
            }
        }
        if let Some(r) = c["finishReason"].as_str().filter(|r| !r.is_empty() && *r != "FINISH_REASON_UNSPECIFIED") {
            self.why = Some(match r {
                "STOP" => Why::Done,
                "MAX_TOKENS" | "CONTINUATION" => Why::Long,
                _ => Why::Refused,
            });
        }
    }
}
fn number(v: &Value) -> u32 {
    v.as_u64().map_or(0, |n| n.try_into().unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reader(s: Service) -> Reader {
        Reader::new(&Access::new(s, "localhost", Key::given("sk-abcdefgh12345")).unwrap())
    }
    /// What comes of these pieces, with words next to each other put together.
    fn heard<'a>(s: Service, pieces: impl Iterator<Item = &'a [u8]>) -> Vec<Event> {
        let mut r = reader(s);
        let mut all: Vec<Event> = pieces.flat_map(|p| r.hear(p)).collect();
        all.extend(r.end());
        for e in &mut all {
            match e {
                Event::Call(c) if c.id.starts_with(OURS) => c.id = OURS.into(),
                // In what order the parts are written does not matter.
                Event::Thought(t) => t.block = format!("{:?}", serde_json::from_str::<std::collections::BTreeMap<String, String>>(&t.block).unwrap()),
                _ => {}
            }
        }
        assert!(r.hear(b"data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n").is_empty() && r.end().is_empty(), "the end is the end");
        let mut out: Vec<Event> = vec![];
        for e in all {
            match (out.last_mut(), e) {
                (Some(Event::Text(t)), Event::Text(s)) => t.push_str(&s),
                (_, e) => out.push(e),
            }
        }
        out
    }
    /// The same whether it comes at once, a byte at a time, in two pieces cut anywhere, or with other ends of lines.
    fn all_ways(s: Service, t: &str) -> Vec<Event> {
        let whole = heard(s, [t.as_bytes()].into_iter());
        assert_eq!(heard(s, t.as_bytes().chunks(1)), whole, "byte by byte");
        for n in 0..t.len() {
            let (a, b) = t.as_bytes().split_at(n);
            assert_eq!(heard(s, [a, b].into_iter()), whole, "cut at {n}");
        }
        for end in ["\r\n", "\r"] {
            assert_eq!(heard(s, t.replace('\n', end).as_bytes().chunks(1)), whole, "{end:?}");
        }
        whole
    }
    fn text(s: &str) -> Event {
        Event::Text(s.into())
    }
    const OPENAI: &str = ": hello\n\n\
        data: {\"id\":\"1\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}],\"usage\":null}\n\n\
        data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"مرحبا 日\"},\"finish_reason\":null}]}\n\n\
        data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"本 👨‍👩‍👧\"},\"finish_reason\":null}]}\n\n\
        data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
        data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":12,\"total_tokens\":21}}\n\n\
        data: [DONE]\n\n";
    const CLAUDE: &str = "event: message_start\n\
        data: {\"type\":\"message_start\",\"message\":{\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":25,\"cache_read_input_tokens\":5,\"output_tokens\":1}}}\n\n\
        event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":\"\"}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Hm\"}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"Eq==\"}}\n\n\
        event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
        event: ping\ndata: {\"type\": \"ping\"}\n\n\
        event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Let me \"}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"look\"}}\n\n\
        event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
        event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"look\",\"input\":{}}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"at\\\":\"}}\n\n\
        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" 1}\"}}\n\n\
        event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n\
        event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":89}}\n\n\
        event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    const GEMINI: &str = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Let me think\",\"thought\":true}],\"role\":\"model\"},\"index\":0}]}\n\n\
        data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Zażółć \"}],\"role\":\"model\"}}],\"usageMetadata\":{\"promptTokenCount\":4}}\n\n\
        data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"gęślą\"},{\"functionCall\":{\"name\":\"look\",\"args\":{\"at\":1}},\"thoughtSignature\":\"c2ln\"}],\"role\":\"model\"},\"finishReason\":\"STOP\"}],\
        \"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":6,\"thoughtsTokenCount\":10}}\n\n";

    #[test]
    fn an_answer_is_the_same_however_it_is_cut() {
        assert_eq!(all_ways(Service::OpenAi, OPENAI), [text("مرحبا 日本 👨‍👩‍👧"), Event::Used { input: 9, output: 12 }, Event::End(Why::Done)]);
        let thought = Event::Thought(Thought { service: Service::Claude, block: r#"{"signature": "Eq==", "thinking": "Hm", "type": "thinking"}"#.into() });
        let call = Event::Call(Call { id: "toolu_1".into(), name: "look".into(), args: "{\"at\": 1}".into(), mark: None });
        assert_eq!(all_ways(Service::Claude, CLAUDE), [thought, text("Let me look"), call, Event::Used { input: 30, output: 89 }, Event::End(Why::Calls)]);
        let call = Event::Call(Call { id: OURS.into(), name: "look".into(), args: "{\"at\":1}".into(), mark: Some("c2ln".into()) });
        assert_eq!(all_ways(Service::Gemini, GEMINI), [text("Zażółć gęślą"), call, Event::Used { input: 4, output: 16 }, Event::End(Why::Calls)]);
    }
    #[test]
    fn one_that_breaks_off_says_so_and_starts_no_tools() {
        for (s, t, at) in [(Service::OpenAi, OPENAI, "\"stop\""), (Service::Claude, CLAUDE, "event: message_delta"), (Service::Gemini, GEMINI, "gęślą")] {
            let end = t.find(at).unwrap();
            let all = heard(s, [&t.as_bytes()[..end]].into_iter());
            assert_eq!(all.last(), Some(&Event::End(Why::Cut)), "{s:?}");
            assert!(all.iter().any(|e| matches!(e, Event::Text(_))) && !all.iter().any(|e| matches!(e, Event::Call(_))), "{s:?}");
        }
        // Full up in the middle of a tool is the same.
        let long = CLAUDE.replace("\"tool_use\",\"stop_sequence\"", "\"max_tokens\",\"stop_sequence\"");
        let all = all_ways(Service::Claude, &long);
        assert_eq!(all.last(), Some(&Event::End(Why::Long)));
        assert!(!all.iter().any(|e| matches!(e, Event::Call(_))));
    }
    #[test]
    fn an_error_in_the_middle_leaves_what_was_there() {
        let failed = |fault, said: &str| Event::End(Why::Failed(Failure { fault, said: said.into() }));
        let o = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"error\":{\"message\":\"Slow down, sk-abcdefgh12345\",\"type\":\"rate_limit_error\",\"code\":null}}\n\ndata: [DONE]\n\n";
        assert_eq!(all_ways(Service::Other, o), [text("Hel"), failed(Fault::Limit, "Slow down, •••")]);
        let c = "event: error\ndata: {\"type\": \"error\", \"error\": {\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}\n\n";
        assert_eq!(all_ways(Service::Claude, c), [failed(Fault::Down, "Overloaded")]);
        let g = "data: {\"error\":{\"code\":429,\"message\":\"Quota\",\"status\":\"RESOURCE_EXHAUSTED\"}}";
        assert_eq!(all_ways(Service::Gemini, g), [failed(Fault::Limit, "Quota")]);
    }
    #[test]
    fn what_is_no_answer_is_not_taken_for_an_empty_one() {
        let strange = [Event::End(Why::Failed(Failure::new(Fault::Strange)))];
        for s in Service::ALL {
            for t in ["", "\n\n", "<html>data: x</html>", "{\"choices\":[]}", "data: {\"hello\":1}\n\n", "data: nothing\n\n"] {
                assert_eq!(heard(s, [t.as_bytes()].into_iter()), strange, "{s:?} {t}");
            }
        }
    }
    #[test]
    fn what_is_unknown_is_passed_over() {
        let t = "id: 1\nretry: 5\nevent: new\ndata: {\"type\":\"new\"}\n\ndata: {broken\n\ndata:{\"choices\":[{\"delta\":{\"content\":\"a\",\"reasoning_content\":\"no\"}}]}\n\ndata: {\"choices\":\ndata: [{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"length\"}]}\n\n";
        assert_eq!(all_ways(Service::Other, t), [text("ab"), Event::End(Why::Long)]);
        // Without empty lines in between, and without an end.
        let t = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\ndata: {\"choices\":[{\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}]}";
        assert_eq!(all_ways(Service::Other, t), [text("ab"), Event::End(Why::Done)]);
    }
    #[test]
    fn the_pieces_of_several_calls_find_together() {
        let calls = |pieces: &str| {
            let t = format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{pieces}]}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n");
            let all = heard(Service::Other, [t.as_bytes()].into_iter()).into_iter();
            all.filter_map(|e| if let Event::Call(c) = e { Some((c.id, c.name, c.args)) } else { None }).collect::<Vec<_>>()
        };
        let is = |all: &[(&str, &str, &str)]| all.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect::<Vec<_>>();
        let mixed = r#"{"index":0,"id":"a","function":{"name":"one","arguments":""}},{"index":1,"id":"b","function":{"name":"two","arguments":"{"}},{"index":0,"function":{"arguments":"{\"x\":1}"}},{"index":1,"function":{"arguments":"}"}}"#;
        assert_eq!(calls(mixed), is(&[("a", "one", "{\"x\":1}"), ("b", "two", "{}")]));
        let same = r#"{"index":0,"id":"a","function":{"name":"one","arguments":"{}"}},{"index":0,"id":"b","function":{"name":"two","arguments":"{}"}}"#;
        assert_eq!(calls(same), is(&[("a", "one", "{}"), ("b", "two", "{}")]));
        let bare = r#"{"id":"a","function":{"name":"one","arguments":{"x":1}}},{"id":"b","function":{"name":"two"}}"#;
        assert_eq!(calls(bare), is(&[("a", "one", "{\"x\":1}"), ("b", "two", "{}")]));
        assert!(calls(&[r#"{"index":0,"id":"","function":{}}"#; 3].join(",")).len() == 1);
    }
    #[test]
    fn a_refusal_is_told_apart() {
        let g = "data: {\"promptFeedback\":{\"blockReason\":\"SAFETY\"}}\n\n";
        assert_eq!(all_ways(Service::Gemini, g), [Event::End(Why::Refused)]);
        let o = "data: {\"choices\":[{\"delta\":{\"refusal\":\"No.\"},\"finish_reason\":\"content_filter\"}]}\n\n";
        assert_eq!(all_ways(Service::OpenAi, o), [text("No."), Event::End(Why::Refused)]);
    }
}
