//! A phrase that `finding::phrase` does not understand, put to an AI. It gets the phrase, the day and the language, and nothing else:
//! no name of a file, no folder, nothing of what was found before. What it answers is taken for data and checked word for word.
use super::veil::covered;
use super::{Ask, Part, Turn, Who};
use crate::date::Date;
use crate::finding::phrase::{Phrase, FOLDER};
use crate::finding::{Criteria, Dated, Kind, Known, Of, Place, Span};
use crate::scanned::hidden;
use serde::de::DeserializeOwned;
use serde::Deserialize;

/// Nobody needs more to say what to look for.
const LARGE: usize = 20_000;

pub fn question(p: &Phrase, today: Date, language: &str) -> Ask {
    const SYSTEM: &str = "You turn what somebody is looking for on a computer into criteria. You do not see any files. \
Answer with one JSON object and nothing else. Leave out every field the phrase says nothing about. Fields: \
\"words\": a list of groups, each a list of words of which one has to be in the name of the file. At most 4 groups, and 6 words in each: the word as it may be in a name, and what else it may be called, also in English. \
\"kinds\": a list of document, sheet, slides, picture, video, sound, archive, program, code, folder. \
\"endings\": a list such as [\"pdf\"], if the phrase names one. \
\"made\", \"changed\", or \"date\" if it does not say which: an object with \"from\" and \"to\", or one of them, as YYYY-MM-DD; both days are included. \
\"least_bytes\" and \"most_bytes\": whole numbers. \
\"place\": one of downloads, desktop, documents, pictures, videos, music. \
\"inside\": the name of a folder, never a path. \
Where the phrase says ‹folder›, the user has named a path that is already taken care of.";
    let text = format!("Today: {}\nLanguage: {}\nPhrase: {}", today.key(), language.chars().filter(|c| !hidden(*c)).take(40).collect::<String>(), covered(&p.rest));
    Ask { system: SYSTEM.into(), turns: vec![Turn { who: Who::User, parts: vec![Part::Text(text)] }], tools: vec![] }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    words: Option<Vec<Vec<String>>>,
    kinds: Option<Vec<Kind>>,
    endings: Option<Vec<String>>,
    made: Option<Days>,
    changed: Option<Days>,
    date: Option<Days>,
    least_bytes: Option<u64>,
    most_bytes: Option<u64>,
    place: Option<Known>,
    inside: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Days {
    from: Option<String>,
    to: Option<String>,
}

/// The object in an answer. Some put a fence around it, or a word in front.
pub(super) fn object<T: DeserializeOwned>(text: &str, most: usize) -> Result<T, String> {
    if text.len() > most {
        return Err("This is too long".into());
    }
    let inside = text.find('{').zip(text.rfind('}')).and_then(|(a, b)| text.get(a..=b)).ok_or("There is no JSON in it")?;
    serde_json::from_str(inside).map_err(|e| e.to_string())
}

/// What the AI made of the phrase. The folder is the one the user wrote: there is no field for a path, so none can come from anywhere else.
pub fn answer(text: &str, p: &Phrase) -> Result<Criteria, String> {
    let s: Said = object(text, LARGE)?;
    let word = |w: String| {
        let w = w.trim().to_string();
        let bad =
            w.is_empty() || w.chars().count() > 60 || w.chars().any(hidden) || w.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || w.contains("..") || w.contains(FOLDER) || w.contains('‹');
        if bad {
            Err(format!("This is no word of a name: {:?}", w.chars().take(40).collect::<String>()))
        } else {
            Ok(w)
        }
    };
    let words = s.words.unwrap_or_default();
    if words.len() > 8 || words.iter().any(|g| g.len() > 12) {
        return Err("There are too many words".into());
    }
    let words = words.into_iter().map(|g| g.into_iter().map(word).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, _>>()?;
    let end = |e: String| {
        let e = e.trim_start_matches(['*', '.']).to_lowercase();
        ((1..=12).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(e).ok_or("This is no ending of a name".to_string())
    };
    let ends = s.endings.unwrap_or_default().into_iter().take(20).map(end).collect::<Result<_, _>>()?;
    let mut dates = vec![];
    for (of, d) in [(Of::Made, s.made), (Of::Changed, s.changed), (Of::Either, s.date)] {
        let Some(d) = d else { continue };
        let day = |t: Option<String>| {
            t.map(|t| {
                Some(t.as_str())
                    .filter(|t| t.len() == 10)
                    .and_then(Date::parse)
                    .filter(|d| (1970..=2100).contains(&d.y))
                    .ok_or(format!("This is no date: {:?}", t.chars().take(20).collect::<String>()))
            })
            .transpose()
        };
        let span = Span { from: day(d.from)?, to: day(d.to)? };
        if span.from.zip(span.to).is_some_and(|(a, b)| a > b) {
            return Err("A time cannot end before it begins".into());
        }
        if span != Span::default() {
            dates.push(Dated { of, span });
        }
    }
    if s.least_bytes.zip(s.most_bytes).is_some_and(|(a, b)| a > b) {
        return Err("The least is more than the most".into());
    }
    let folder = match &p.criteria.folder {
        Some(Place::Path(own)) => Some(Place::Path(own.clone())),
        known => s.place.map(Place::Known).or(known.clone()),
    };
    let c = Criteria {
        words: words.into_iter().filter(|g| !g.is_empty()).collect(),
        kinds: s.kinds.unwrap_or_default(),
        ends,
        dates,
        least: s.least_bytes.filter(|n| *n > 0),
        most: s.most_bytes,
        folder,
        inside: s.inside.filter(|i| !i.trim().is_empty()).map(word).transpose()?,
    };
    if c.any() {
        Ok(c)
    } else {
        Err("It says nothing about what to look for".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finding::phrase::read;

    fn phrase(t: &str) -> Phrase {
        read(t, Date::new(2027, 1, 2), true, &|_| false)
    }
    #[test]
    fn only_the_phrase_the_day_and_the_language_go_out() {
        let ask = question(&phrase(r"la facture de l'hiver dans C:\Users\anna\Clients"), Date::new(2027, 1, 2), "français");
        let Part::Text(t) = &ask.turns[0].parts[0] else { panic!() };
        assert_eq!(t, "Today: 2027-01-02\nLanguage: français\nPhrase: la facture de l'hiver dans ‹folder›");
        assert_eq!((ask.turns.len(), ask.turns[0].parts.len(), ask.tools.len()), (1, 1, 0));
        let ask = question(&phrase(concat!("file with gh", "p_a1B2c3D4e5a1B2c3D4e5a1B2c3D4e5a1B2c3D4e5")), Date::new(2027, 1, 2), "en");
        assert!(!format!("{ask:?}").contains("a1B2c3"));
    }
    #[test]
    fn an_answer_becomes_criteria() {
        let p = phrase(r"la facture de l'hiver dans D:\x");
        let c = answer("Here:\n```json\n{\"words\":[[\"facture\",\"invoice\"]],\"kinds\":[\"document\"],\"endings\":[\".PDF\"],\"made\":{\"from\":\"2025-12-21\",\"to\":\"2026-03-20\"},\"changed\":null,\"least_bytes\":0}\n```", &p).unwrap();
        assert_eq!((c.words[0].len(), c.ends[0].as_str(), c.dates.len(), c.least), (2, "pdf", 1, None));
        assert_eq!(c.folder, Some(Place::Path(r"D:\x".into())));
        assert_eq!(answer(r#"{"kinds":["picture"],"place":"music"}"#, &p).unwrap().folder, c.folder, "the one of the user stays");
        assert_eq!(answer(r#"{"kinds":["picture"],"place":"music"}"#, &phrase("a")).unwrap().folder, Some(Place::Known(Known::Music)));
    }
    #[test]
    fn whatever_else_it_says_is_refused() {
        let p = phrase("x");
        for t in [
            "",
            "no",
            "{}",
            "[]",
            r#"{"words":[]}"#,
            r#"{"words":["a"]}"#,
            r#"{"words":[["C:\\Windows"]]}"#,
            r#"{"words":[["../a"]]}"#,
            r#"{"words":[["a\u202eb"]]}"#,
            r#"{"words":[["‹secret›"]]}"#,
            r#"{"words":[["a"]],"folder":"C:\\"}"#,
            r#"{"words":[["a"]],"place":"startup"}"#,
            r#"{"words":[["a"]],"inside":"..\\Startup"}"#,
            r#"{"kinds":["everything"]}"#,
            r#"{"endings":["p/f"]}"#,
            r#"{"date":{"from":"2024-02-30"}}"#,
            r#"{"date":{"from":"2024-13-01"}}"#,
            r#"{"date":{"from":"2024-03-01T00:00"}}"#,
            r#"{"date":{"from":"2025-01-01","to":"2024-01-01"}}"#,
            r#"{"least_bytes":9,"most_bytes":1}"#,
            r#"{"least_bytes":-1}"#,
        ] {
            assert!(answer(t, &p).is_err(), "{t}");
        }
    }
}
