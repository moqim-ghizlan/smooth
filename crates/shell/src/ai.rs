//! The only way to an AI. Whoever wants something from it asks here and hears the answer as `Msg::Ai`; nobody else ever sees the
//! key, and nothing is sent that was not asked for.
use crate::app::{file, App};
use crate::jobs::{Link, Msg};
use crate::state::{Field, State};
use crate::views::topic;
use smooth_core::ai::{self, Access, Ask, Event, Failure, Fault, Key, Model, Reader, Request, Service, Why};
use smooth_core::config::Assistant;
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::store;
use smooth_platform::web::{self, Stop, Trouble};
use smooth_platform::{util, vault};

/// Sealed, with the address the key belongs to. It is not among the settings, which are given to others.
const KEY: &str = "ai-key";
/// The models the service offers, and what they can. No secret, and gone with the key.
const MODELS: &str = "ai-models.json";

/// What can be seen of all this. `State` goes to the views and into test pictures, so the key itself is not in it.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// Something can be asked, as soon as there is a model.
    pub ready: bool,
    /// How the key ends, if there is one.
    pub tail: Option<String>,
    /// It is in its file. Where it cannot be sealed it is in memory only.
    pub kept: bool,
    /// It is of no use here: it was given for another address, or Windows cannot open its file any more.
    pub again: bool,
    /// Another one is being typed in its place.
    pub replacing: bool,
    /// What was typed is no key.
    pub wrong: bool,
    /// What is typed can be read.
    pub show: bool,
    /// The service is being asked for its models.
    pub trying: bool,
    /// What came of that.
    pub tried: Option<Result<(), Failure>>,
    pub models: Vec<Model>,
}

/// Something that is on its way.
struct Running {
    turn: u64,
    stop: Stop,
}
impl Drop for Running {
    /// Whoever lets go of it does not want the answer either, and every word may cost money.
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// Why nothing was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Unasked {
    /// There is no key, or it is not for this address. The settings help.
    NotReady,
    NoModel,
    /// One answer after the other.
    Busy,
}

/// Holds the key. Everything in here is private, so that it cannot get anywhere else.
#[derive(Default)]
pub struct Gate {
    access: Option<Access>,
    kept: bool,
    /// There is a file that Windows could not open: from another computer or account, or from before a new installation.
    unread: bool,
    turns: u64,
    answer: Option<Running>,
    look: Option<Running>,
}
impl Gate {
    /// Reads the key. Nothing is sent.
    pub fn open(st: &mut State) -> Gate {
        let mut g = Gate::default();
        if let Ok(bytes) = std::fs::read(file(KEY)) {
            g.access = vault::unseal_only(bytes).ok().and_then(|b| Access::read(&b));
            (g.kept, g.unread) = (g.access.is_some(), g.access.is_none());
        }
        g.show(st);
        // What the service said when it was asked last. To ask again only for that would be to send something nobody wanted.
        let (service, address, models): (Service, String, Vec<Model>) = store::load(&file(MODELS));
        if st.assistant.ready && (service, &address) == (st.cfg.assistant.service, &st.cfg.assistant.address) {
            st.assistant.models = models;
        }
        g
    }
    /// What may be used with these settings. The file with the settings can be changed by anybody, and then the key stays here.
    fn access(&self, cfg: &Assistant) -> Option<Access> {
        match &self.access {
            Some(a) => a.fits(cfg.service, &cfg.address).then(|| a.clone()),
            // One on this computer seldom wants a key.
            None => Access::new(cfg.service, &cfg.address, None),
        }
    }
    fn show(&self, st: &mut State) {
        let ready = self.access(&st.cfg.assistant).is_some();
        let s = &mut st.assistant;
        s.ready = ready;
        s.tail = self.access.as_ref().and_then(|a| a.key()).map(|k| k.tail().to_string());
        s.kept = self.kept;
        s.again = self.unread || self.access.is_some() && !ready;
    }
    fn next(&mut self) -> (u64, Stop) {
        self.turns += 1;
        (self.turns, Stop::default())
    }
    /// Whether this belongs to the answer somebody is waiting for. With its end nobody is any more.
    fn hears(&mut self, turn: u64, e: &Event) -> bool {
        let counts = self.answer.as_ref().is_some_and(|r| r.turn == turn);
        if counts && matches!(e, Event::End(_)) {
            self.answer = None;
        }
        counts
    }
}

/// Send it, and give every piece of the answer to `hear`. What went wrong is the end of the answer, unless it was stopped.
fn listen(r: Request, access: &Access, stop: &Stop, mut hear: impl FnMut(Event)) {
    let (mut reader, mut over) = (Reader::new(access), false);
    let sent = web::send(r, stop, |b| {
        for e in reader.hear(b) {
            over |= matches!(e, Event::End(_));
            hear(e);
        }
    });
    let end = match sent {
        Ok(()) => reader.end(),
        Err(Trouble::Long) => vec![Event::End(Why::Long)],
        Err(t) => failure(t, access).map(|f| Event::End(Why::Failed(f))).into_iter().collect(),
    };
    if !over {
        end.into_iter().for_each(hear);
    }
}
/// What to say of it; nothing if it was stopped.
fn failure(t: Trouble, access: &Access) -> Option<Failure> {
    match t {
        Trouble::Stopped => None,
        Trouble::Refused(code, body) => Some(Failure::read(code, &body, access.key())),
        Trouble::Long => Some(Failure::new(Fault::Strange)),
        Trouble::Lost(code) => Some(Failure { fault: Fault::Offline, said: format!("WinHTTP {code}") }),
    }
}
/// The models there are. It costs nothing, and shows whether the address and the key are right.
fn look(access: &Access, stop: &Stop) -> Option<Result<Vec<Model>, Failure>> {
    let mut all = vec![];
    Some(match web::send(ai::models(access), stop, |b| all.extend_from_slice(b)) {
        Ok(()) => ai::read_models(access.service(), &String::from_utf8_lossy(&all)).ok_or(Failure::new(Fault::Strange)),
        Err(t) => {
            let mut f = failure(t, access)?;
            // No model was named, so it is the address that is not known.
            if f.fault == Fault::Unknown {
                f.fault = Fault::Strange;
            }
            Err(f)
        }
    })
}

impl App {
    /// Ask the AI. The answer comes as `Msg::Ai` with this number, and ends with `Event::End`. Nothing is tried twice by itself.
    /// `ask` is called on another thread, as pictures have to be read for it and take a while to write down.
    pub fn ask_ai(&mut self, ask: impl FnOnce() -> Ask + Send + 'static) -> Result<u64, Unasked> {
        let cfg = &self.st.cfg.assistant;
        let access = self.ai.access(cfg).ok_or(Unasked::NotReady)?;
        if cfg.model.is_empty() {
            return Err(Unasked::NoModel);
        }
        if self.ai.answer.is_some() {
            return Err(Unasked::Busy);
        }
        // How long an answer may get, if the service has told.
        let most = self.st.assistant.models.iter().find(|m| m.id == cfg.model).and_then(|m| m.answer);
        let model = cfg.model.clone();
        let (turn, stop) = self.ai.next();
        self.ai.answer = Some(Running { turn, stop: stop.clone() });
        let link = self.link.clone();
        util::thread("ai", move || match ai::question(&access, &model, most, &ask()) {
            Ok(r) => listen(r, &access, &stop, |e| link.send(Msg::Ai(turn, e))),
            Err(f) => link.send(Msg::Ai(turn, Event::End(Why::Failed(f)))),
        });
        Ok(turn)
    }
    /// Nothing of that answer is heard any more, not even its end.
    pub fn stop_ai(&mut self, turn: u64) {
        self.ai.answer.take_if(|r| r.turn == turn);
    }
    pub fn ai_says(&mut self, turn: u64, e: Event) {
        if self.ai.hears(turn, &e) && !self.clone_hears(turn, &e) {
            self.chat_hears(turn, &e);
        }
    }

    /// Ask for the models, or stop waiting for them.
    pub fn try_key(&mut self) {
        let stopped = self.ai.look.take().is_some();
        self.st.assistant.trying = false;
        self.dirty |= topic::VIEW;
        if stopped {
            return;
        }
        // The address may still be being typed.
        self.commit_field();
        let Some(access) = self.ai.access(&self.st.cfg.assistant) else { return };
        let (turn, stop) = self.ai.next();
        self.ai.look = Some(Running { turn, stop: stop.clone() });
        (self.st.assistant.trying, self.st.assistant.tried) = (true, None);
        let link: Link = self.link.clone();
        util::thread("ai", move || {
            if let Some(r) = look(&access, &stop) {
                link.send(Msg::AiModels(turn, r));
            }
        });
    }
    pub fn ai_models(&mut self, turn: u64, r: Result<Vec<Model>, Failure>) {
        if self.ai.look.take_if(|l| l.turn == turn).is_none() {
            return;
        }
        let s = &mut self.st.assistant;
        s.trying = false;
        s.tried = Some(r.map(|m| s.models = m));
        if let Some(Ok(())) = s.tried {
            let cfg = &self.st.cfg.assistant;
            let _ = self.writer.save(file(MODELS), &(cfg.service, &cfg.address, &s.models));
        }
        self.dirty |= topic::VIEW;
    }

    /// The key that was typed or pasted takes the place of the one before.
    pub fn keep_key(&mut self, text: &str) {
        self.dirty |= topic::VIEW | topic::EDIT;
        if text.is_empty() {
            return;
        }
        let Some(key) = Key::given(text) else {
            self.st.assistant.wrong = true;
            return;
        };
        self.commit_field();
        let cfg = &self.st.cfg.assistant;
        // It belongs to an address, so that one comes first.
        let Some(access) = Access::new(cfg.service, &cfg.address, Some(key)) else { return self.set_field(Some(Field::AiAddress)) };
        let sealed = access.bytes().and_then(|b| vault::seal_or_fail(&b).ok());
        self.ai.kept = sealed.is_some_and(|b| store::write_atomic(&file(KEY), &b).is_ok());
        if !self.ai.kept {
            // It would be the one before.
            let _ = std::fs::remove_file(file(KEY));
        }
        (self.ai.access, self.ai.unread) = (Some(access), false);
        self.set_field(None);
        self.forget_typed_key();
        self.ai_moved();
    }
    pub fn forget_key(&mut self) {
        (self.ai.access, self.ai.kept, self.ai.unread) = (None, false, false);
        match std::fs::remove_file(file(KEY)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => self.say(tr("That did not work"), &e.to_string()),
            _ => {}
        }
        self.forget_typed_key();
        self.ai_moved();
    }
    pub fn replace_key(&mut self) {
        self.st.assistant.replacing = true;
        self.st.drafts.insert(Field::AiKey, TextBox::default());
        self.set_field(Some(Field::AiKey));
        self.dirty |= topic::VIEW;
    }
    /// What was typed and not saved is not left lying around.
    pub fn forget_typed_key(&mut self) {
        self.st.drafts.remove(&Field::AiKey);
        let s = &mut self.st.assistant;
        (s.show, s.wrong, s.replacing) = (false, false, false);
        self.dirty |= topic::VIEW | topic::EDIT;
    }
    /// Another service, for which neither the key nor the model is any good.
    pub fn ai_service(&mut self, service: Service) {
        if service == self.st.cfg.assistant.service {
            return;
        }
        self.forget_key();
        self.ai_model(String::new());
        self.set(|c| c.assistant.service = service);
    }
    pub fn ai_model(&mut self, id: String) {
        self.st.drafts.insert(Field::AiModel, TextBox::new(&id));
        self.set(|c| c.assistant.model = id);
        self.dirty |= topic::VIEW | topic::EDIT;
    }
    /// The service, its address or the key is another one. What is on its way belongs to the one before, and so does what is known of it.
    pub fn ai_moved(&mut self) {
        (self.ai.answer, self.ai.look) = (None, None);
        let s = &mut self.st.assistant;
        (s.trying, s.tried) = (false, None);
        s.models.clear();
        self.writer.remove(file(MODELS));
        self.ai.show(&mut self.st);
        self.end_chat();
        self.clone_moved();
        self.dirty |= topic::VIEW;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Put together here, so that nobody who searches the source for lost keys is alarmed.
    fn key() -> Key {
        Key::given(&["sk", "proj", "a7Kq2Zx9Lm4Tb8Wd1Rf6"].join("-")).unwrap()
    }
    fn with(service: Service, address: &str, key: Option<Key>) -> (Gate, State) {
        let mut st = crate::ui::tests::state();
        (st.cfg.assistant.service, st.cfg.assistant.address) = (service, address.into());
        let g = Gate { access: key.and_then(|k| Access::new(service, address, Some(k))), ..Gate::default() };
        g.show(&mut st);
        (g, st)
    }
    #[test]
    fn without_a_key_nothing_is_ready_except_what_needs_none() {
        for s in [Service::OpenAi, Service::Gemini, Service::Claude] {
            assert!(!with(s, "", None).1.assistant.ready, "{s:?}");
        }
        assert!(with(Service::Other, "http://localhost:11434", None).1.assistant.ready);
        assert!(!with(Service::Other, "", None).1.assistant.ready);
        assert!(!with(Service::Other, "http://example.com", None).1.assistant.ready);
    }
    #[test]
    fn a_key_does_not_follow_to_another_address() {
        let (g, mut st) = with(Service::Other, "https://api.example.com", Some(key()));
        assert!(st.assistant.ready && !st.assistant.again);
        for (service, address) in [(Service::Other, "https://api.example.org"), (Service::Other, "http://localhost:1"), (Service::OpenAi, "https://api.example.com")] {
            (st.cfg.assistant.service, st.cfg.assistant.address) = (service, address.into());
            g.show(&mut st);
            assert!(g.access(&st.cfg.assistant).is_none() && !st.assistant.ready && st.assistant.again, "{service:?} {address}");
        }
    }
    #[test]
    fn the_key_is_in_nothing_that_is_shown_or_written_in_clear() {
        let (_, st) = with(Service::OpenAi, "", Some(key()));
        assert_eq!(st.assistant.tail.as_deref(), Some("1Rf6"));
        let all = format!("{:?} {}", st.assistant, st.cfg.text().unwrap());
        assert!(st.assistant.ready && !all.contains("a7Kq"), "{all}");
    }
    #[test]
    fn a_key_is_hidden_while_it_is_typed_and_never_copied_out() {
        let mut st = crate::ui::tests::state();
        assert!(st.masked(Field::AiKey) && Field::AiKey.secret());
        st.assistant.show = true;
        assert!(!st.masked(Field::AiKey) && st.masked(Field::WifiPassword), "each has an eye of its own");
        assert!(Field::AiKey.secret(), "seen is not copied");
        assert!(!Field::AiAddress.secret() && !Field::AiModel.secret());
    }
    #[test]
    fn what_was_stopped_or_is_over_is_not_heard_any_more() {
        let mut g = Gate::default();
        let word = || Event::Text("a".into());
        let (first, stop) = g.next();
        g.answer = Some(Running { turn: first, stop });
        assert!(g.hears(first, &word()) && !g.hears(first + 1, &word()));
        g.answer = None;
        let (second, stop) = g.next();
        g.answer = Some(Running { turn: second, stop });
        assert!(!g.hears(first, &word()) && !g.hears(first, &Event::End(Why::Done)));
        assert!(g.hears(second, &word()) && g.hears(second, &Event::End(Why::Done)));
        assert!(!g.hears(second, &word()), "after the end comes nothing");
    }
}
