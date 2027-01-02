//! The models a service offers. Asking for them costs nothing, and shows whether the key is right.
use super::Service;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What is not known is `None`, and nothing is made up for it: a list of our own would be wrong within months.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// How long a conversation can be, in tokens.
    pub room: Option<u32>,
    /// The same for one answer.
    pub answer: Option<u32>,
    /// Whether it can see pictures.
    pub images: Option<bool>,
}

/// `None` if this is no list of models.
pub fn read(service: Service, text: &str) -> Option<Vec<Model>> {
    let v: Value = serde_json::from_str(text).ok()?;
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    let word = |v: &Value| v.as_str().map(|s| s.trim().chars().filter(|c| !c.is_control()).take(200).collect::<String>()).filter(|s| !s.is_empty());
    // Google leaves the list out when there is nothing in it.
    let list = match service {
        Service::Gemini => v.get("models").or(v.as_object().is_some_and(|o| o.is_empty()).then_some(&Value::Null))?,
        _ => v.get("data")?,
    };
    // Ollama has `null` there while nothing is installed.
    let list = if list.is_null() { &[][..] } else { list.as_array()? };
    let models = list.iter().filter_map(|m| match service {
        Service::Gemini => {
            let id = word(&m["name"])?.trim_start_matches("models/").to_string();
            let chats = m["supportedGenerationMethods"].as_array().is_some_and(|a| a.iter().any(|x| x == "generateContent"));
            chats.then(|| Model { name: word(&m["displayName"]).unwrap_or_else(|| id.clone()), room: number(&m["inputTokenLimit"]), answer: number(&m["outputTokenLimit"]), images: None, id })
        }
        Service::Claude => {
            let id = word(&m["id"])?;
            let images = m["capabilities"]["image_input"]["supported"].as_bool();
            Some(Model { name: word(&m["display_name"]).unwrap_or_else(|| id.clone()), room: number(&m["max_input_tokens"]), answer: number(&m["max_tokens"]), images, id })
        }
        Service::OpenAi | Service::Other => word(&m["id"]).filter(|id| service == Service::Other || chats(id)).map(|id| Model { name: id.clone(), id, ..Default::default() }),
    });
    Some(models.take(2000).collect())
}
/// OpenAI has everything it makes in one list, and does not say what is for what. Whoever wants one of the others can write its name.
fn chats(id: &str) -> bool {
    !["embedding", "whisper", "tts", "dall-e", "moderation", "image", "audio", "realtime", "transcribe", "sora", "davinci", "babbage"].iter().any(|x| id.contains(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_service_has_a_list_of_its_own() {
        let google = r#"{"models":[{"name":"models/gemini-9-flash","displayName":"Gemini 9 Flash","inputTokenLimit":1048576,"outputTokenLimit":65536,"supportedGenerationMethods":["generateContent","countTokens"],"new":1},
            {"name":"models/embedding-9","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"x"}"#;
        assert_eq!(read(Service::Gemini, google).unwrap(), [Model { id: "gemini-9-flash".into(), name: "Gemini 9 Flash".into(), room: Some(1_048_576), answer: Some(65_536), images: None }]);
        let claude = r#"{"data":[{"type":"model","id":"claude-x","display_name":"Claude X","max_input_tokens":200000,"max_tokens":64000,"capabilities":{"image_input":{"supported":true}}},
            {"type":"model","id":"claude-y","display_name":"Claude Y","max_input_tokens":null,"max_tokens":null,"capabilities":null}],"has_more":false}"#;
        assert_eq!(
            read(Service::Claude, claude).unwrap(),
            [
                Model { id: "claude-x".into(), name: "Claude X".into(), room: Some(200_000), answer: Some(64_000), images: Some(true) },
                Model { id: "claude-y".into(), name: "Claude Y".into(), ..Default::default() }
            ]
        );
        let openai = r#"{"object":"list","data":[{"id":"gpt-9","object":"model","created":1,"owned_by":"openai"},{"id":"text-embedding-9"},{"created":2}]}"#;
        assert_eq!(read(Service::OpenAi, openai).unwrap(), [Model { id: "gpt-9".into(), name: "gpt-9".into(), ..Default::default() }]);
        assert_eq!(read(Service::Other, openai).unwrap().len(), 2, "what others call theirs is their business");
    }
    #[test]
    fn an_empty_list_is_one_and_a_page_is_none() {
        for (s, t) in [
            (Service::OpenAi, r#"{"data":[]}"#),
            (Service::Other, r#"{"object":"list","data":null}"#),
            (Service::Gemini, "{}"),
            (Service::Gemini, r#"{"models":[]}"#),
            (Service::Claude, r#"{"data":[]}"#),
        ] {
            assert_eq!(read(s, t), Some(vec![]), "{s:?} {t}");
        }
        for (s, t) in [(Service::Other, "<html>"), (Service::Other, "{}"), (Service::OpenAi, r#"{"data":3}"#), (Service::Gemini, r#"{"hello":1}"#), (Service::Claude, "[]"), (Service::Other, "")] {
            assert_eq!(read(s, t), None, "{s:?} {t}");
        }
    }
}
