//! The chat with an AI: what is asked, where the answer goes, and what of it is kept. Which conversation opens and what belongs to a
//! question is decided in `core::chat`. Nothing is sent before somebody presses Send, and nothing an answer says is ever done. What it
//! asks for with a tool goes through `core::deeds`, which does nothing by itself that needs a click.
use crate::acts::At;
use crate::ai::Unasked;
use crate::app::{file, App, Tick};
use crate::jobs::Msg;
use crate::overlay::Slot;
use crate::runs::sum;
use crate::state::*;
use crate::surface::Page as Sheet;
use crate::views::chat::{written, Laid};
use crate::views::topic;
use smooth_compose::Bitmap;
use smooth_core::ai::commands::{self, Command};
use smooth_core::ai::tools::{self, How, Offers};
use smooth_core::ai::{Event, Failure, Fault, Model};
use smooth_core::chat::{self, number, room, weight, Chat, Chats, Heard, Hurdle, Index, Piece, Room, Said, DRAFT, PICTURES};
use smooth_core::config::{Island, KeepChats};
use smooth_core::date::Date;
use smooth_core::deeds::{self, Deal, Hands, Next};
use smooth_core::edit::{Row, TextBox};
use smooth_core::i18n::tr;
use smooth_core::runs::{Live, State as Stands, Wish};
use smooth_core::select::Selection;
use smooth_core::steps::{Shell, Step, What as Does};
use smooth_core::store;
use smooth_core::workspaces::{Workspace, Workspaces};
use smooth_platform::clipboard::{self, Clip};
use smooth_platform::image::{self, Pixels};
use smooth_platform::{runs, util, vault, wins};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const PANEL: What = What::Widget(Island::Chat);
/// The folder with a file for each conversation, and a folder for its pictures.
const FOLDER: &str = "chats";
const INDEX: &str = "index.json";
/// So many characters fit in one message: a long log, but not a whole book by mistake.
const LONG: usize = 50_000;
/// While an answer comes, it is painted again after so many milliseconds, and written down after so many.
const PAINT: u64 = 100;
const SAVE: u64 = 10_000;
/// So long the buttons of a card do nothing: whoever was typing or clicking when it came has not read it.
const RIPE: u64 = 600;
/// The longer side of a picture that is sent, and of the small one that is shown.
const SIDE: u32 = 1600;
const LOOK: u32 = 320;
/// More than that is taken by no service.
const HEAVY: usize = 3_500_000;

/// What the views see of it.
#[derive(Default)]
pub struct Shown {
    pub all: Chats,
    /// The pictures next to what is being written, by their numbers under `DRAFT`.
    pub pictures: Vec<u32>,
    /// So many more are on their way.
    pub loading: usize,
    /// Small ones, by their conversation and number.
    pub looks: HashMap<(u64, u32), Rc<Bitmap>>,
    /// The list of the conversations is in the place of one.
    pub list: bool,
    /// The one on the screen that was chosen in that list, until the list comes again.
    pub chosen: Option<u64>,
    /// The end of the conversation is out of sight.
    pub away: bool,
    /// Nothing is written down, so it is there until Smooth ends.
    pub passing: bool,
    /// There are files of conversations that are not in the list: nobody looked yet, or Windows cannot open them any more.
    pub left: bool,
    pub note: Option<Note>,
    /// What was copied last: the number of the message, and of the piece of code in it.
    pub copied: Option<(usize, Option<usize>)>,
    /// What of the messages is selected.
    pub picked: Option<Selection>,
    /// The card that has been there for a moment, by its conversation and number.
    pub ripe: Option<(u64, u32)>,
    /// The card with something to look at twice, after the first click. It takes a second one.
    pub sure: Option<(u64, u32)>,
    /// The commands whose output can be read.
    pub unfolded: BTreeSet<(u64, u32)>,
    /// The model that turned out to know no tools.
    pub plain: Option<String>,
    /// How far the field is scrolled.
    pub top: Cell<f32>,
    pub laid: RefCell<Laid>,
    pub slash: crate::slash::Shown,
}
/// Something about what is being written, until it is changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    /// The end of it did not fit.
    Cut,
    Unread,
    Many,
}
/// What can be done in the chat.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    New,
    Show(u64),
    List,
    Large,
    Star(u64),
    Forget(u64),
    ForgetAll,
    Send,
    Stop,
    /// Ask the last question again.
    Again,
    /// Take it back into the field.
    Edit,
    Copy(usize, Option<usize>, String),
    /// Copy what is selected in the messages, or quote it in the field.
    CopyWords,
    AskWords,
    /// Take away one of the pictures that were not sent yet.
    Drop(u32),
    End,
    /// What is on the card of that number is to be done, or not, or by hand.
    Accept(u32),
    Refuse(u32),
    ByHand(u32),
    Undo(u32),
    /// The command on the card is to run in a window.
    InWindow(u32),
    /// Show what a command has written, or hide it.
    Unfold(u32),
    /// End a command, or all that an AI has started.
    Halt(u32),
    HaltAll,
    /// Put the picture in that file next to what is being written.
    Take(String),
    /// What the list above the field offers under that key.
    Pick(String),
    /// Send what looks like a command all the same.
    AsIs,
}

impl Shown {
    /// What was written is not sent for this reason.
    pub fn hurdle(&self, text: &str, model: Option<&Model>) -> Option<Hurdle> {
        chat::hurdle(self.all.shown(), text, self.pictures.len(), model)
    }
    /// The card that waits in the conversation on the screen.
    pub fn card(&self) -> Option<(u64, u32)> {
        let c = self.all.shown();
        c.waiting().map(|d| (c.id, d.no))
    }
    /// There is something to delete, also when nobody can ask any more.
    pub fn any(&self) -> bool {
        self.left || !self.all.index.chats.is_empty()
    }
    pub fn room(&self, text: &str, model: Option<&Model>) -> Room {
        room(self.all.shown().size(), weight(text, self.pictures.len()), model.and_then(|m| m.room))
    }
}
impl State {
    /// What the service has told of the chosen model, if it ever was asked.
    pub fn model(&self) -> Option<&Model> {
        self.assistant.models.iter().find(|m| m.id == self.cfg.assistant.model)
    }
    pub fn can_send(&self) -> bool {
        let (c, text) = (&self.chat, self.draft(Field::Chat));
        let something = !text.trim().is_empty() || !c.pictures.is_empty();
        something && c.loading == 0 && self.can_ask() && c.hurdle(text, self.model()).is_none()
    }
    /// Whether the AI gets tools with a question.
    pub fn has_tools(&self) -> bool {
        self.assistant.ready && self.offers().any() && self.chat.plain.as_ref() != Some(&self.cfg.assistant.model)
    }
    /// What the switches say. What we start would have the rights of an administrator if we have them, so then there are no commands.
    pub fn offers(&self) -> Offers {
        let cfg = &self.cfg.assistant;
        Offers { workspaces: cfg.workspaces, commands: cfg.commands && !wins::raised() }
    }
    /// The commands of an AI that are running, by the numbers of their runs.
    pub fn commanded(&self) -> impl Iterator<Item = &Live> {
        self.runs.iter().filter(|l| l.alive() && commands::whose(l.workspace.id).is_some())
    }
    fn can_ask(&self) -> bool {
        self.assistant.ready && !self.cfg.assistant.model.is_empty() && self.chat.all.turn().is_none()
    }
}

/// The part of it that is not for the views.
#[derive(Default)]
pub struct Talk {
    /// The files were read. Nobody needs them before the panel opens for the first time.
    loaded: bool,
    /// The panel is there.
    open: bool,
    session: String,
    /// Windows can seal here. Without that nothing is written at all.
    sealed: bool,
    /// And somebody wants it to be written. Looked at when the panel opens, so that a slip in the settings costs nothing.
    keeps: bool,
    bytes: HashMap<(u64, u32), Arc<[u8]>>,
    /// What is newer than its file.
    chats: BTreeSet<u64>,
    pictures: BTreeSet<(u64, u32)>,
    index: bool,
    /// Conversations the writer has not written yet, with the number of the last time it was given something of them.
    unwritten: HashMap<u64, u64>,
    times: u64,
    /// What could not be deleted, and whether that was told.
    left: BTreeSet<PathBuf>,
    told: bool,
    /// The number of the next picture that is not sent yet.
    next: u32,
    /// Go to the end of the conversation once it is painted.
    down: bool,
    /// Where up and down aim at in the field.
    goal: Option<f32>,
    /// The question on its way offers tools.
    tools: bool,
    /// It has started something, and the panel of that is where to look.
    started: bool,
    /// The card whose moment is running.
    card: Option<(u64, u32)>,
    /// The commands that are running, by the numbers of their runs.
    commands: HashMap<u64, Timed>,
}
/// How long a command has been running, and what was done about it.
struct Timed {
    since: Instant,
    /// The AI has heard that it goes on.
    told: bool,
    /// It took too long, and was asked to end, and then ended.
    late: bool,
    forced: bool,
    /// The user has stopped it.
    by_hand: bool,
}
impl Timed {
    fn new() -> Timed {
        Timed { since: Instant::now(), told: false, late: false, forced: false, by_hand: false }
    }
}

/// Where a picture comes from.
pub enum From {
    File(String),
    Bytes(Vec<u8>),
    Pixels(Pixels),
}
/// A picture as it is sent, and a small one to look at. To write it anew also takes out what is hidden in it, as the place of a photo.
fn prepared(from: From) -> Option<(Vec<u8>, Pixels)> {
    /// Nobody means to send more, and it has to fit into memory.
    const MOST: u64 = 100 << 20;
    let small = |p: &Pixels, side: u32| {
        let k = (side as f32 / p.w.max(p.h).max(1) as f32).min(1.0);
        p.shrink(((p.w as f32 * k) as u32).max(1), ((p.h as f32 * k) as u32).max(1))
    };
    let p = match from {
        From::File(f) if vault::ours(&f) => image::decode(&vault::read(&f).ok()?, SIDE).ok()?,
        From::File(f) if std::fs::metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= MOST) => image::load(&f, SIDE).ok()?,
        From::File(_) => return None,
        From::Bytes(b) => image::decode(&b, SIDE).ok()?,
        From::Pixels(p) => small(&p, SIDE),
    };
    let png = [SIDE, 1200, 900, 600].into_iter().find_map(|side| image::png(&small(&p, side)).ok().filter(|b| b.len() <= HEAVY))?;
    Some((png, small(&p, LOOK)))
}

fn folder() -> PathBuf {
    file(FOLDER)
}
fn chat_file(id: u64) -> PathBuf {
    folder().join(format!("{id}.json"))
}
fn picture_file(id: u64, n: u32) -> PathBuf {
    folder().join(id.to_string()).join(format!("{n}.png"))
}
/// Conversations can be more private than anything else here: sealed, or not on the disk.
fn sealed(b: Vec<u8>) -> std::io::Result<Vec<u8>> {
    vault::seal_or_fail(&b)
}
/// One that Windows cannot open here any more is left alone, and nobody waits for it.
fn opens(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|b| vault::unseal_only(b).is_ok())
}
fn read_chat(id: u64) -> Option<Chat> {
    let path = chat_file(id);
    opens(&path).then(|| store::load_with::<Chat>(&path, vault::unseal_only)).filter(|c| !c.is_empty())
}
/// All that is in the folder.
fn names() -> Vec<String> {
    std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}
fn read_picture(id: u64, n: u32) -> Option<Vec<u8>> {
    vault::unseal_only(std::fs::read(picture_file(id, n)).ok()?).ok()
}
/// Whether any conversation is on the disk, without reading one.
pub fn left() -> bool {
    std::fs::read_dir(folder()).into_iter().flatten().flatten().any(|e| e.file_name().to_str().and_then(number).is_some_and(|n| n != DRAFT))
}
/// What the AI is told besides the question. Nothing about whoever asks, or the computer.
fn system(today: Date, has: Offers) -> String {
    // Without them it would only say that it cannot, and nobody would find out that there is a switch.
    let switch = |s: &'static str| [tr("Settings"), tr("Assistant"), tr(s)].join(" → ");
    let mut role = if has.workspaces { tools::role().to_string() } else { String::new() };
    if has.commands {
        role += commands::role();
    } else {
        if !has.workspaces {
            role += &tools::without(&switch("The AI may manage my workspaces"));
        }
        role += &commands::without(&switch("The AI may propose commands"));
    }
    format!("You answer in the small chat panel of a desktop. Answer briefly and in the language of the user. Simple Markdown is shown. Today is {:04}-{:02}-{:02}.{role}", today.y, today.m, today.d)
}

impl App {
    /// The panel has come or gone. Asked before anything is painted, so that no way to do that is missed.
    pub fn watch_chat(&mut self) {
        self.watch_slash();
        let here = self.panel() == Some(&PANEL);
        if std::mem::replace(&mut self.talk.open, here) == here {
            return;
        }
        if here {
            self.chat_comes();
        } else {
            self.chat_goes();
        }
        self.dirty |= topic::CHAT | topic::EDIT;
    }
    fn chat_comes(&mut self) {
        self.load_chats();
        self.chats_kept();
        let (now, keeps) = (util::now(), self.talk.keeps);
        let c = &mut self.st.chat;
        c.all.arrive(now, &self.talk.session, self.st.cfg.chat.wait(), |id| keeps.then(|| read_chat(id)).flatten());
        (c.list, c.away, c.copied, c.note, c.passing) = (false, false, None, None, !keeps);
        let days = (self.st.cfg.chat.keep == KeepChats::Month).then_some(30);
        for id in self.st.chat.all.old(now, days) {
            self.forget_chat(id);
        }
        self.st.now = util::local_now();
        self.turn_to_chat();
    }
    fn chat_goes(&mut self) {
        self.cancel(Tick::Chat);
        self.cancel(Tick::ChatCard);
        (self.st.chat.ripe, self.st.chat.sure, self.talk.card) = (None, None, None);
        // When it opens again, things may not be as they are on the card any more.
        if self.st.chat.all.expire(util::now()) {
            self.talk.chats.insert(self.st.chat.all.shown().id);
        }
        self.st.chat.all.leave(util::now(), &self.talk.session);
        self.talk.index = true;
        self.save_chats();
        (self.st.chat.laid, self.st.chat.picked) = Default::default();
    }
    /// Another conversation is on the screen: its pictures are needed, and those of the others are not.
    fn turn_to_chat(&mut self) {
        self.save_chats();
        let c = &mut self.st.chat;
        (c.list, c.chosen, c.copied, c.picked) = (false, None, None, None);
        self.close_chats();
        self.look_at_pictures();
        self.dirty |= topic::CHAT;
    }
    /// Lets go of the conversations that are on the disk by now.
    fn close_chats(&mut self) {
        let (c, t) = (&mut self.st.chat, &mut self.talk);
        if !t.keeps {
            return;
        }
        c.all.close_others(&t.chats.iter().chain(t.unwritten.keys()).copied().chain(t.pictures.iter().map(|k| k.0)).chain(t.commands.keys().filter_map(|r| Some(commands::whose(*r)?.0))).collect());
        let held = |k: &(u64, u32)| k.0 == DRAFT || c.all.get(k.0).is_some();
        t.bytes.retain(|k, _| held(k));
        c.looks.retain(|k, _| held(k));
    }
    /// What failed of it was told before, and is to be written again.
    pub fn chat_saved(&mut self, time: u64) {
        self.talk.unwritten.retain(|_, t| *t > time);
        self.close_chats();
    }
    pub fn chat_found(&mut self, c: &Chat) {
        if self.talk.keeps {
            self.st.chat.all.index.found(c);
            self.talk.index = true;
            self.dirty |= topic::CHAT;
        }
    }
    /// Get small pictures for those that are on the screen.
    fn look_at_pictures(&self) {
        let c = &self.st.chat;
        let chat = c.all.shown();
        let all = chat.turns.iter().flat_map(Said::pictures).map(|n| (chat.id, n)).chain(c.pictures.iter().map(|n| (DRAFT, *n)));
        let wanted: Vec<_> = all.filter(|k| !c.looks.contains_key(k)).map(|k| (k, self.talk.bytes.get(&k).cloned())).collect();
        if wanted.is_empty() {
            return;
        }
        let (link, keeps) = (self.link.clone(), self.talk.keeps);
        util::thread("chat pictures", move || {
            for ((id, n), bytes) in wanted {
                let bytes = bytes.or_else(|| keeps.then(|| read_picture(id, n)).flatten().map(Arc::from));
                if let Some(p) = bytes.and_then(|b| image::decode(&b, LOOK).ok()) {
                    link.send(Msg::ChatLook(id, n, p));
                }
            }
        });
    }
    pub fn chat_look(&mut self, id: u64, n: u32, p: Pixels) {
        // It may be deleted by now.
        let there = if id == DRAFT { self.st.chat.pictures.contains(&n) } else { self.st.chat.all.get(id).is_some() };
        if there {
            self.st.chat.looks.insert((id, n), Bitmap::new(p.w, p.h, p.bgra));
            self.dirty |= topic::CHAT;
        }
    }

    // The files.

    pub fn load_chats(&mut self) {
        if std::mem::replace(&mut self.talk.loaded, true) {
            return;
        }
        let t = &mut self.talk;
        t.session = util::sign_in();
        t.sealed = vault::seal_or_fail(b"chat").is_ok();
        t.keeps = t.sealed;
        if !t.sealed {
            return;
        }
        let path = folder().join(INDEX);
        let mut index: Index = if opens(&path) { store::load_with(&path, vault::unseal_only) } else { Index::default() };
        let names: Vec<String> = names();
        let files: Vec<u64> = names.iter().filter_map(|n| number(n)).collect();
        let folders: Vec<u64> = names.iter().filter_map(|n| n.parse().ok()).collect();
        let lost = index.mend(&files, &folders);
        self.st.chat.left = !lost.is_empty();
        if !lost.is_empty() {
            let link = self.link.clone();
            util::thread("chats", move || {
                for id in lost {
                    if let Some(c) = read_chat(id) {
                        link.send(Msg::ChatFound(Chat { id, ..c }));
                    }
                }
            });
        }
        for id in &index.gone {
            self.writer.remove(chat_file(*id));
            self.writer.remove(folder().join(id.to_string()));
        }
        self.st.chat.all = Chats::new(index);
        // What was being written when Smooth ended.
        let Some(s) = read_chat(DRAFT).and_then(|c| c.turns.into_iter().next()) else { return };
        if self.st.draft(Field::Chat).is_empty() {
            self.st.drafts.insert(Field::Chat, TextBox::new(&s.text()));
        }
        for n in s.pictures() {
            if let Some(b) = read_picture(DRAFT, n) {
                self.talk.bytes.insert((DRAFT, n), b.into());
                self.st.chat.pictures.push(n);
                self.talk.next = self.talk.next.max(n.saturating_add(1));
            }
        }
    }
    /// The settings may have another wish than when the panel was there last.
    fn chats_kept(&mut self) {
        let keeps = self.talk.sealed && self.st.cfg.chat.keep != KeepChats::Not;
        if std::mem::replace(&mut self.talk.keeps, keeps) == keeps {
            return;
        }
        let id = self.st.chat.all.shown().id;
        if keeps {
            // All of it is in memory.
            self.talk.chats.extend(self.st.chat.all.open().map(|c| c.id).chain([DRAFT]));
            self.talk.pictures.extend(self.talk.bytes.keys().copied());
        } else {
            self.load_pictures(id);
            self.writer.remove(folder());
            self.st.chat.all.only_open();
            self.talk.chats.clear();
            self.talk.pictures.clear();
        }
        self.talk.index = keeps;
    }
    /// Write down what is new. It happens on another thread, and there it is sealed.
    pub fn save_chats(&mut self) {
        self.cancel(Tick::ChatSave);
        if !self.talk.loaded {
            return;
        }
        for p in std::mem::take(&mut self.talk.left) {
            if self.is_left(&p) {
                self.writer.remove(p);
            }
        }
        if self.talk.open {
            // Smooth may end before the panel closes.
            self.st.chat.all.leave(util::now(), &self.talk.session);
        }
        if !self.talk.keeps {
            return;
        }
        // The pictures first: a conversation that names one that is missing would be the worse half.
        let time = self.talk.times + 1;
        for (id, n) in std::mem::take(&mut self.talk.pictures) {
            if let Some(b) = self.talk.bytes.get(&(id, n)) {
                self.writer.write_sealed(picture_file(id, n), b.to_vec(), sealed);
                self.talk.unwritten.insert(id, time);
            }
        }
        for id in std::mem::take(&mut self.talk.chats) {
            let bytes = if id == DRAFT {
                let parts: Vec<Piece> = self.st.chat.pictures.iter().map(|n| Piece::Picture(*n)).chain([Piece::Text(self.st.draft(Field::Chat).into())]).collect();
                serde_json::to_vec(&Chat { turns: vec![Said::new(smooth_core::ai::Who::User, parts, util::now())], ..Default::default() })
            } else {
                let Some(c) = self.st.chat.all.get(id).filter(|c| !c.is_empty()) else { continue };
                serde_json::to_vec(c)
            };
            if let Ok(b) = bytes {
                self.writer.write_sealed(chat_file(id), b, sealed);
                self.talk.unwritten.insert(id, time);
            }
            self.talk.index = true;
        }
        if std::mem::take(&mut self.talk.index) {
            if let Ok(b) = serde_json::to_vec(&self.st.chat.all.index) {
                self.writer.write_sealed(folder().join(INDEX), b, sealed);
            }
        }
        if self.talk.unwritten.values().any(|t| *t == time) {
            self.talk.times = time;
            let link = self.link.clone();
            self.writer.then(move || link.send(Msg::ChatSaved(time)));
        }
    }
    /// Whether a file that could not be deleted is still to go. Its name may belong to something new by now.
    fn is_left(&self, path: &Path) -> bool {
        let Ok(p) = path.strip_prefix(folder()) else { return false };
        if !self.talk.keeps {
            return true;
        }
        let (c, mut names) = (&self.st.chat, p.iter().filter_map(|n| n.to_str()));
        match (names.next(), names.next()) {
            (Some(id), Some(n)) => {
                let Some((id, n)) = id.parse::<u64>().ok().zip(n.strip_suffix(".png").and_then(|n| n.parse().ok())) else { return true };
                let used = |chat: &Chat| chat.turns.iter().flat_map(Said::pictures).any(|p| p == n);
                if id == DRAFT {
                    !c.pictures.contains(&n)
                } else {
                    c.all.index.gone.contains(&id) || c.all.get(id).is_some_and(|c| !used(c))
                }
            }
            (Some(name), None) => match number(name).or(name.parse().ok()) {
                Some(id) => c.all.index.gone.contains(&id) || number(name).is_some() && c.all.get(id).is_some_and(Chat::is_empty),
                None => name != INDEX,
            },
            // All of it goes only while nothing is kept.
            _ => false,
        }
    }
    /// Something of it is still on the disk. It is tried again, and after the next start too.
    pub fn chat_not_removed(&mut self, path: PathBuf) {
        if !self.is_left(&path) {
            return;
        }
        self.talk.left.insert(path);
        if !std::mem::replace(&mut self.talk.told, true) {
            self.say(tr("That did not work"), tr("Delete"));
        }
        if !self.waiting(Tick::ChatSave) {
            self.after(Tick::ChatSave, 30_000);
        }
    }
    /// One of the files could not be written. `true` if it was one of these.
    pub fn chat_not_saved(&mut self, path: &Path) -> bool {
        let Ok(p) = path.strip_prefix(folder()) else { return false };
        let mut names = p.iter().filter_map(|n| n.to_str());
        match (names.next(), names.next()) {
            (Some(id), Some(n)) => {
                let key = id.parse().ok().zip(n.strip_suffix(".png").and_then(|n| n.parse().ok()));
                self.talk.pictures.extend(key.filter(|k| self.talk.bytes.contains_key(k)));
            }
            (Some(INDEX), None) => self.talk.index = true,
            (Some(n), None) => self.talk.chats.extend(number(n)),
            _ => {}
        }
        if !self.waiting(Tick::ChatSave) {
            self.after(Tick::ChatSave, 30_000);
        }
        true
    }
    fn chat_changed(&mut self, id: u64, soon: u64) {
        self.talk.chats.insert(id);
        if !self.waiting(Tick::ChatSave) {
            self.after(Tick::ChatSave, soon);
        }
    }
    /// The bytes of the pictures of a conversation, before they go somewhere else.
    fn load_pictures(&mut self, id: u64) {
        let Some(c) = self.st.chat.all.get(id) else { return };
        let missing: Vec<u32> = c.turns.iter().flat_map(Said::pictures).filter(|n| !self.talk.bytes.contains_key(&(id, *n))).collect();
        for n in missing {
            if let Some(b) = read_picture(id, n) {
                self.talk.bytes.insert((id, n), b.into());
            }
        }
    }
    fn forget_chat(&mut self, id: u64) {
        // Nobody could see any more what they do.
        self.halt(|of, _| of == id);
        self.st.chat.unfolded.retain(|k| k.0 != id);
        if let Some(turn) = self.st.chat.all.forget(id, util::now()) {
            self.stop_ai(turn);
            self.cancel(Tick::Chat);
        }
        self.talk.chats.remove(&id);
        self.talk.unwritten.remove(&id);
        self.talk.told = false;
        self.talk.pictures.retain(|k| k.0 != id);
        self.talk.bytes.retain(|k, _| k.0 != id);
        self.st.chat.looks.retain(|k, _| k.0 != id);
        if self.talk.keeps {
            self.writer.remove(chat_file(id));
            self.writer.remove(folder().join(id.to_string()));
        }
        self.talk.index = true;
    }
    fn forget_all_chats(&mut self) {
        self.load_chats();
        self.chats_kept();
        let all: Vec<u64> = self.st.chat.all.index.chats.iter().map(|h| h.id).collect();
        for id in all {
            self.forget_chat(id);
        }
        // Also what nobody could read any more. What is being written was not said yet, and stays.
        if self.talk.keeps {
            for name in names() {
                let id = number(&name).or(name.parse().ok());
                if name != INDEX && id != Some(DRAFT) {
                    self.st.chat.all.index.gone.extend(id);
                    self.writer.remove(folder().join(name));
                }
            }
        } else {
            self.writer.remove(folder());
        }
        self.st.chat.left = false;
        self.talk.index = true;
        self.save_chats();
    }

    // Asking and answering.

    fn send_chat(&mut self) {
        if !self.st.can_send() {
            return;
        }
        let text = self.st.draft(Field::Chat).to_string();
        let now = util::now();
        let c = &mut self.st.chat;
        let old = std::mem::take(&mut c.pictures);
        let new = c.all.say(&text, old.len(), now);
        let id = c.all.shown().id;
        for (o, n) in old.into_iter().zip(&new) {
            self.move_picture((DRAFT, o), (id, *n));
        }
        self.st.drafts.insert(Field::Chat, TextBox::default());
        (self.st.chat.note, self.talk.goal) = (None, None);
        self.talk.chats.insert(DRAFT);
        self.dirty |= topic::EDIT;
        self.talk.started = false;
        let direct = if new.is_empty() && self.st.cfg.assistant.workspaces { tools::direct(&text, &self.st.workspaces) } else { None };
        match direct {
            // Nobody has to be asked, or paid, to understand that.
            Some(w) => {
                self.with_chat(id, |c, hands, now| deeds::directly(c, w, hands, now));
                self.card_came(id, true);
                // A card goes to the middle by itself, where it is read from its beginning.
                self.talk.down = self.st.chat.card().is_none();
                self.save_chats();
            }
            None => self.ask_chat(),
        }
    }
    fn move_picture(&mut self, from: (u64, u32), to: (u64, u32)) {
        if let Some(b) = self.talk.bytes.remove(&from) {
            self.talk.bytes.insert(to, b);
            self.talk.pictures.insert(to);
        }
        if let Some(l) = self.st.chat.looks.remove(&from) {
            self.st.chat.looks.insert(to, l);
        }
        self.talk.pictures.remove(&from);
        if self.talk.keeps {
            self.writer.remove(picture_file(from.0, from.1));
        }
    }
    /// Ask the last question of the conversation on the screen.
    fn ask_chat(&mut self) {
        self.ask_in(self.st.chat.all.shown().id);
        (self.st.chat.copied, self.talk.down) = (None, true);
    }
    /// The same for any conversation. After a tool was used the AI goes on, whoever is looking.
    fn ask_in(&mut self, id: u64) {
        let (now, keeps) = (util::now(), self.talk.keeps);
        let Some(chat) = self.st.chat.all.get(id).cloned() else { return };
        self.talk.tools = self.st.has_tools();
        let offers = if self.talk.tools { self.st.offers() } else { Offers::default() };
        let tools = offers.tools();
        let system = system(self.st.today(), offers);
        let held: HashMap<u32, Arc<[u8]>> = self.talk.bytes.iter().filter(|(k, _)| k.0 == id).map(|(k, b)| (k.1, b.clone())).collect();
        let picture = move |n| held.get(&n).cloned().or_else(|| keeps.then(|| read_picture(id, n)).flatten().map(Arc::from));
        let asked = self.ask_ai(move || chat.ask(system, tools, picture));
        let all = &mut self.st.chat.all;
        match asked {
            Ok(turn) => all.answer_in(id, turn, now),
            Err(Unasked::NotReady) => all.fail_in(id, Failure::new(Fault::Key), now),
            Err(Unasked::NoModel) => all.fail_in(id, Failure::new(Fault::Unknown), now),
            // Something else is being answered; the question stays, and can be asked again.
            Err(Unasked::Busy) => all.fail_in(id, Failure::new(Fault::Limit), now),
        }
        self.talk.chats.insert(id);
        self.save_chats();
        self.dirty |= topic::CHAT;
    }
    /// A piece of the answer, or its end.
    pub fn chat_hears(&mut self, turn: u64, e: &Event) {
        let all = &self.st.chat.all;
        let seen = self.talk.open && !self.st.chat.list && all.busy_here();
        match self.st.chat.all.hear(turn, e, util::now(), seen) {
            Heard::Nothing => {}
            Heard::More(id) => {
                // A word at a time would be far more often than anybody can read.
                if seen && !self.waiting(Tick::Chat) {
                    self.after(Tick::Chat, PAINT);
                }
                self.chat_changed(id, SAVE);
            }
            Heard::End(id) => {
                self.cancel(Tick::Chat);
                self.talk.chats.insert(id);
                match self.after_answer(id) {
                    Next::Ask => self.ask_in(id),
                    Next::Wait => self.card_came(id, seen),
                    Next::Over => {}
                }
                self.save_chats();
                self.dirty |= topic::CHAT;
                if self.st.chat.all.writing() == Some(id) || self.st.chat.all.get(id).is_some_and(|c| c.waiting().is_some()) {
                    return;
                }
                let Some(s) = self.st.chat.all.get(id).and_then(|c| c.turns.last()).cloned() else { return };
                let failed = match &s.state {
                    chat::State::Failed(f) => Some(f.fault.text()),
                    _ => None,
                };
                if seen {
                    return crate::uia::announce(self, failed.unwrap_or(&s.text()));
                }
                // Never what it says: others may be looking at the screen.
                if (!self.talk.started || failed.is_some()) && !self.quiet() && !smooth_platform::privacy::shared() {
                    let title = self.st.chat.all.index.get(id).map_or(String::new(), |h| h.title.clone());
                    self.say_long(failed.unwrap_or(tr("The answer is here")), &title, To::Chat(id));
                }
            }
        }
    }
    /// An answer is complete. What it asks for is done, as far as that needs no click.
    fn after_answer(&mut self, id: u64) -> Next {
        let Some(s) = self.st.chat.all.get(id).and_then(|c| c.turns.last()) else { return Next::Over };
        match &s.state {
            // It was refused before a word of it was answered, so to ask once more costs nothing twice.
            chat::State::Failed(f) if self.talk.tools && s.silent() && tools::unknown_to(f) => {
                self.st.chat.plain = Some(self.st.cfg.assistant.model.clone());
                Next::Ask
            }
            chat::State::Whole if self.talk.tools && self.st.offers().any() => self.with_chat(id, deeds::go_on).unwrap_or(Next::Over),
            // Some make up a tool that nobody has offered, and somebody may have switched them off by now.
            _ => {
                self.with_chat(id, |c, _, now| c.interrupt("There are no tools", now));
                Next::Over
            }
        }
    }
    /// Does something with a conversation that may also change the workspaces.
    fn with_chat<R>(&mut self, id: u64, f: impl FnOnce(&mut Chat, &mut dyn Hands, i64) -> R) -> Option<R> {
        let mut c = self.st.chat.all.take(id)?;
        let before = self.st.workspaces.clone();
        let r = f(&mut c, self, util::now());
        self.st.chat.all.put(c);
        if self.st.workspaces != before {
            let gone: Vec<u64> = before.iter().map(|w| w.id).filter(|id| self.st.workspaces.by_id(*id).is_none()).collect();
            gone.into_iter().for_each(|id| self.forget_run(id));
            for l in &mut self.st.runs {
                if let Some(w) = self.st.workspaces.by_id(l.workspace.id) {
                    l.workspace.name.clone_from(&w.name);
                }
            }
            self.workspaces_changed();
        }
        self.talk.chats.insert(id);
        self.dirty |= topic::CHAT;
        Some(r)
    }
    /// Something waits for a click.
    fn card_came(&mut self, id: u64, seen: bool) {
        if self.st.chat.all.get(id).is_none_or(|c| c.waiting().is_none()) {
            return;
        }
        let asks = tr("Waiting for your answer");
        if seen {
            // What had the focus may be one of its buttons now.
            self.show_focus(None);
            return crate::uia::announce(self, asks);
        }
        if !self.quiet() && !smooth_platform::privacy::shared() {
            let title = self.st.chat.all.index.get(id).map_or(String::new(), |h| h.title.clone());
            self.say_long(asks, &title, To::Chat(id));
        }
    }
    /// A card is on the screen, and would go with the panel.
    pub fn card_shown(&self) -> bool {
        self.talk.open && self.st.chat.card().is_some()
    }
    pub fn card_ripe(&mut self) {
        self.st.chat.ripe = self.talk.card.take().filter(|c| self.talk.open && !self.st.chat.list && self.st.chat.card() == Some(*c));
        self.dirty |= topic::CHAT;
    }
    /// The moment begins when a card is painted for the first time, not when it comes.
    fn watch_card(&mut self) {
        let card = self.st.chat.card().filter(|_| self.talk.open && !self.st.chat.list);
        if card.is_none() {
            self.st.chat.ripe = None;
            if self.talk.card.take().is_some() {
                self.cancel(Tick::ChatCard);
            }
        } else if self.st.chat.sure.is_some() && self.st.chat.sure != card {
            (self.st.chat.sure, self.st.chat.ripe) = (None, None);
            self.dirty |= topic::CHAT;
        } else if self.st.chat.ripe != card && self.talk.card != card {
            self.talk.card = card;
            self.later(Tick::ChatCard, RIPE);
        }
    }
    fn answer_card(&mut self, d: Do) {
        let (Do::Accept(no) | Do::Refuse(no) | Do::ByHand(no) | Do::InWindow(no)) = d else { return };
        // Whatever clicked, a mouse, a key or a screen reader.
        let Some((id, _)) = self.st.chat.ripe.filter(|r| r.1 == no && Some(*r) == self.st.chat.card()) else { return };
        self.st.chat.ripe = None;
        let sure = self.st.chat.sure.take() == Some((id, no));
        let careful = self.st.chat.all.get(id).and_then(|c| c.deed(no)?.card.as_ref()).is_some_and(|c| !c.warnings.is_empty());
        if careful && !sure && matches!(d, Do::Accept(_) | Do::InWindow(_)) {
            // The moment begins anew, and the buttons change places.
            self.st.chat.sure = Some((id, no));
            return;
        }
        if let Do::InWindow(_) = d {
            self.with_chat(id, |c, _, _| deeds::in_window(c, no));
        }
        match d {
            Do::Accept(_) | Do::InWindow(_) => match self.with_chat(id, |c, hands, now| deeds::accept(c, no, hands, now)) {
                // Somebody may have switched the tools off while it was there.
                Some(Next::Ask) if self.st.has_tools() => {
                    self.ask_in(id);
                    self.talk.down = true;
                }
                Some(Next::Wait) => self.card_came(id, true),
                _ => {}
            },
            Do::ByHand(_) => {
                let card = self.st.chat.all.get(id).and_then(|c| c.deed(no)?.card.clone());
                self.with_chat(id, |c, _, now| deeds::refuse(c, no, true, now));
                if let Some((card, now)) = card.and_then(|c| Some((c.clone(), c.now?))) {
                    let was = card.was.filter(|_| card.deal == Deal::Change);
                    // It may have been changed since, and what somebody has changed is not to be lost.
                    if was.as_ref().is_some_and(|w| self.st.workspaces.by_id(w.id) != Some(w)) {
                        return self.say(&now.name, tr("That did not work"));
                    }
                    self.edit_proposal(was, now);
                }
            }
            _ => drop(self.with_chat(id, |c, _, now| deeds::refuse(c, no, false, now))),
        }
        self.save_chats();
    }

    // The commands.

    /// The user ends those.
    fn halt(&mut self, which: impl Fn(u64, u32) -> bool) {
        let all: Vec<u64> = self.st.commanded().map(|l| l.workspace.id).filter(|r| commands::whose(*r).is_some_and(|(id, no)| which(id, no))).collect();
        for run in all {
            self.talk.commands.entry(run).or_insert_with(Timed::new).by_hand = true;
            self.wish(run, Wish::Stop);
        }
    }
    /// Whoever ends it in its own panel has ended it, too.
    pub fn command_by_hand(&mut self, run: u64) {
        if let Some(t) = self.talk.commands.get_mut(&run) {
            t.by_hand = true;
        }
    }
    /// What a command has written, and how it is doing, as it is told to the AI.
    fn said_of(&self, run: u64) -> Option<String> {
        let l = self.st.live(run)?;
        let (step, stage) = (l.workspace.steps.first()?, l.stages.first()?);
        let secs = self.talk.commands.get(&run).map_or(0, |t| t.since.elapsed().as_secs());
        if matches!(step.what, Does::Run { shown: true, .. }) {
            return Some(format!("{} in a window of its own. What it has written was not read.", if l.alive() { "It runs" } else { "It ran" }));
        }
        // In English, whatever the user reads: it is the AI that has to understand it.
        let how = match &stage.state {
            Stands::Failed(smooth_core::runs::Why::Ended(Some(c))) => format!("It ended with the code {c}"),
            Stands::Failed(smooth_core::runs::Why::NotStarted(e)) => return Some(format!("It could not be started: {e}")),
            Stands::Done => "It ended with the code 0".into(),
            _ if l.alive() => "It is still running".into(),
            _ => "It has ended".into(),
        };
        let late = if self.talk.commands.get(&run).is_some_and(|t| t.late) { "Smooth has stopped it, as it took too long. " } else { "" };
        let (start, end) = runs::ends(&crate::runs::out_of(run, 1));
        Some(format!("{late}{}", commands::told(&how, secs, &commands::shortened(&start, &end))))
    }
    /// Whether the user has this conversation in front of them.
    fn has_open(&self, id: u64) -> bool {
        self.talk.open && !self.st.chat.list && self.st.chat.all.shown().id == id
    }
    /// What comes after there is news of a command. An AI never goes on by itself while nobody is looking.
    fn command_next(&mut self, id: u64, next: Next) {
        match next {
            Next::Ask if self.has_open(id) && self.st.has_tools() && self.st.chat.all.turn().is_none() => {
                self.ask_in(id);
                self.talk.down = true;
            }
            Next::Wait => self.card_came(id, self.has_open(id)),
            _ => {}
        }
        self.save_chats();
    }
    fn bring_chat(&mut self, id: u64) -> bool {
        self.load_chats();
        let keeps = self.talk.keeps;
        self.st.chat.all.bring(id, |id| keeps.then(|| read_chat(id)).flatten())
    }
    /// Nothing of it is running any more.
    pub fn command_over(&mut self, run: u64) {
        let Some((id, no)) = commands::whose(run) else { return };
        if self.st.live(run).is_none_or(|l| l.alive()) {
            return;
        }
        let report = self.said_of(run).unwrap_or_default();
        let good = self.st.live(run).is_some_and(|l| l.failed().is_none());
        let by_hand = self.talk.commands.remove(&run).is_some_and(|t| t.by_hand);
        if self.bring_chat(id) {
            let next = self.with_chat(id, |c, hands, now| deeds::ended(c, no, report, good, by_hand, hands, now)).unwrap_or(Next::Over);
            self.command_next(id, next);
            if !self.has_open(id) && !by_hand && next == Next::Ask && !self.quiet() && !smooth_platform::privacy::shared() {
                let title = self.st.chat.all.index.get(id).map_or(String::new(), |h| h.title.clone());
                self.say_long(tr(if good { "Finished" } else { "That did not work" }), &title, To::Chat(id));
            }
        }
        if self.panel() != Some(&What::Run(run)) {
            self.forget_run(run);
        }
        self.dirty |= topic::CHAT;
    }
    /// One that was found again after a start of ours.
    pub fn command_found(&mut self, run: u64) {
        if commands::whose(run).is_some() {
            self.talk.commands.entry(run).or_insert_with(Timed::new);
            self.watch_commands();
        }
    }
    /// Whose time is over? Asked only when it is for one of them.
    pub fn watch_commands(&mut self) {
        const AFTER: u64 = 15;
        let mut due: Vec<(u64, bool, u64)> = vec![];
        let mut next: Option<Instant> = None;
        for (run, t) in &self.talk.commands {
            let Some(Does::Run { shown: false, lasts, .. }) = self.st.live(*run).filter(|l| l.alive()).and_then(|l| l.workspace.steps.first()).map(|s| &s.what) else { continue };
            let secs = |n| t.since + Duration::from_secs(n);
            let first = if *lasts { commands::SETTLES } else { commands::PATIENCE };
            let when = if !t.told {
                secs(first)
            } else if *lasts || t.forced {
                continue;
            } else if !t.late {
                secs(commands::MOST)
            } else {
                secs(commands::MOST + AFTER)
            };
            if when <= Instant::now() {
                due.push((*run, t.told, u64::from(t.late)));
            } else {
                next = Some(next.map_or(when, |n| n.min(when)));
            }
        }
        if let Some(when) = next {
            self.at(Tick::Commands, when);
        }
        for (run, told, late) in due {
            let Some(t) = self.talk.commands.get_mut(&run) else { continue };
            if !told {
                t.told = true;
                self.still_running(run);
            } else if late == 0 {
                t.late = true;
                self.wish(run, Wish::Stop);
            } else {
                // It was started for the AI alone, and it was said that it may not take longer.
                t.forced = true;
                self.wish(run, Wish::Force);
            }
            self.after(Tick::Commands, 100);
        }
    }
    fn still_running(&mut self, run: u64) {
        let (Some((id, no)), Some(report)) = (commands::whose(run), self.said_of(run)) else { return };
        if self.bring_chat(id) {
            let next = self.with_chat(id, |c, hands, now| deeds::still(c, no, report, hands, now)).unwrap_or(Next::Over);
            self.command_next(id, next);
        }
    }
    /// Nothing more comes of the answer, and it must not look as if something did.
    pub fn end_chat(&mut self) {
        let here = self.talk.open && self.st.chat.all.busy_here();
        let Some(turn) = self.st.chat.all.turn() else { return };
        self.stop_ai(turn);
        self.cancel(Tick::Chat);
        if let Some(id) = self.st.chat.all.stop(util::now(), here) {
            self.talk.chats.insert(id);
        }
        self.save_chats();
        self.dirty |= topic::CHAT;
    }

    // What can be clicked.

    pub fn do_chat(&mut self, d: Do, at: At) {
        // All of this works without a key, except what asks the AI: `Send`, `AsIs` and `Again` look for one.
        self.dirty |= topic::CHAT | topic::EDIT;
        match d {
            Do::Pick(key) => self.slash_pick(&key, false, at),
            Do::Send if self.slash_send(at) => {}
            // Commands do without, and what was written is not lost.
            Do::Send | Do::AsIs if !self.st.assistant.ready => {
                if !self.st.draft(Field::Chat).trim().is_empty() || !self.st.chat.pictures.is_empty() {
                    self.slash_keyless();
                }
            }
            Do::AsIs => {
                self.st.chat.slash.said = None;
                self.send_chat();
            }
            Do::New => {
                self.st.chat.all.begin(util::now());
                self.turn_to_chat();
                self.set_field(Some(Field::Chat));
            }
            Do::Show(id) => {
                if !self.talk.open {
                    self.open(PANEL, Some(at.monitor), None);
                    self.watch_chat();
                }
                let (keeps, listed) = (self.talk.keeps, self.st.chat.list);
                if self.st.chat.all.show(id, |id| keeps.then(|| read_chat(id)).flatten()) {
                    self.turn_to_chat();
                    self.st.chat.chosen = listed.then_some(id);
                } else if keeps && chat_file(id).exists() {
                    self.say(tr("That did not work"), "");
                } else {
                    self.forget_chat(id);
                    self.save_chats();
                }
                self.set_field((!self.st.chat.list).then_some(Field::Chat));
            }
            Do::List => {
                self.st.chat.list ^= true;
                self.st.chat.chosen = None;
                self.st.now = util::local_now();
                self.set_field((!self.st.chat.list).then_some(Field::Chat));
            }
            Do::Large => {
                self.set(|c| {
                    c.chat.large ^= true;
                    // Whatever size it was pulled to.
                    if let Some(p) = c.general.panels.get_mut("chat") {
                        p.size = None;
                    }
                });
                self.talk.down = !self.st.chat.away;
            }
            Do::Star(id) => {
                self.st.chat.all.star(id);
                self.talk.index = true;
                if self.st.chat.all.get(id).is_some() {
                    self.talk.chats.insert(id);
                }
                self.save_chats();
            }
            Do::Forget(id) => {
                self.forget_chat(id);
                self.save_chats();
            }
            Do::ForgetAll => self.forget_all_chats(),
            Do::Send => self.send_chat(),
            Do::Stop => self.end_chat(),
            Do::Again => {
                if self.st.can_ask() && chat::hurdle(self.st.chat.all.shown(), "", 0, self.st.model()).is_none() {
                    self.st.chat.picked = None;
                    self.ask_chat();
                }
            }
            Do::Edit => {
                self.st.chat.picked = None;
                self.take_back()
            }
            Do::Accept(_) | Do::Refuse(_) | Do::ByHand(_) | Do::InWindow(_) => self.answer_card(d),
            Do::Unfold(no) => {
                let key = (self.st.chat.all.shown().id, no);
                if !self.st.chat.unfolded.remove(&key) {
                    self.st.chat.unfolded.insert(key);
                }
            }
            Do::Halt(no) => {
                let id = self.st.chat.all.shown().id;
                self.halt(|of, n| (of, n) == (id, no));
            }
            Do::HaltAll => {
                self.end_chat();
                self.halt(|_, _| true);
            }
            Do::Undo(no) => {
                let id = self.st.chat.all.shown().id;
                let name = self.st.chat.all.shown().deed(no).map_or(String::new(), |d| d.name.clone());
                if self.with_chat(id, |c, hands, now| deeds::undo(c, no, hands, now)) != Some(true) {
                    self.say(&name, tr("That did not work"));
                }
                self.save_chats();
            }
            Do::Copy(n, piece, text) => {
                // The panel stays, and the sign on the button says that it is done.
                if self.copy(&text) {
                    self.st.chat.copied = Some((n, piece));
                }
            }
            Do::CopyWords => _ = self.copy(&self.chosen_words()),
            Do::AskWords => self.ask_words(),
            Do::Drop(n) => {
                self.st.chat.pictures.retain(|p| *p != n);
                self.talk.bytes.remove(&(DRAFT, n));
                self.talk.pictures.remove(&(DRAFT, n));
                self.st.chat.looks.remove(&(DRAFT, n));
                self.st.chat.note = None;
                if self.talk.keeps {
                    self.writer.remove(picture_file(DRAFT, n));
                }
                self.chat_changed(DRAFT, 1000);
            }
            Do::End => self.talk.down = true,
            Do::Take(path) => {
                self.open(PANEL, Some(at.monitor), None);
                self.watch_chat();
                self.add_pictures(vec![From::File(path)]);
            }
        }
    }
    /// The last question goes back into the field, in front of what is being written there.
    fn take_back(&mut self) {
        let id = self.st.chat.all.shown().id;
        self.load_pictures(id);
        let Some((text, pictures)) = self.st.chat.all.take_back() else { return };
        for n in pictures {
            let new = self.talk.next.max(1);
            self.talk.next = new + 1;
            self.move_picture((id, n), (DRAFT, new));
            self.st.chat.pictures.push(new);
        }
        let now = self.st.draft(Field::Chat);
        let all = if now.trim().is_empty() { text } else { format!("{text}\n{now}") };
        self.st.drafts.insert(Field::Chat, TextBox::new(&all));
        if self.st.chat.all.shown().is_empty() {
            self.talk.chats.remove(&id);
            if self.talk.keeps {
                self.writer.remove(chat_file(id));
            }
        } else {
            self.talk.chats.insert(id);
        }
        (self.talk.index, self.st.chat.copied) = (true, None);
        self.talk.chats.insert(DRAFT);
        self.save_chats();
        self.set_field(Some(Field::Chat));
    }
    /// Put pictures next to what is being written. They are made ready on another thread.
    pub fn add_pictures(&mut self, mut from: Vec<From>) {
        let c = &mut self.st.chat;
        let free = PICTURES.saturating_sub(c.pictures.len() + c.loading);
        c.note = (from.len() > free).then_some(Note::Many);
        from.truncate(free);
        c.loading += from.len();
        self.dirty |= topic::CHAT;
        if from.is_empty() {
            return;
        }
        let link = self.link.clone();
        util::thread("chat pictures", move || {
            for f in from {
                link.send(Msg::ChatPicture(prepared(f)));
            }
        });
    }
    pub fn chat_picture(&mut self, p: Option<(Vec<u8>, Pixels)>) {
        let c = &mut self.st.chat;
        c.loading = c.loading.saturating_sub(1);
        self.dirty |= topic::CHAT;
        let Some((bytes, look)) = p else {
            c.note = Some(Note::Unread);
            return;
        };
        let n = self.talk.next.max(1);
        self.talk.next = n + 1;
        c.pictures.push(n);
        c.looks.insert((DRAFT, n), Bitmap::new(look.w, look.h, look.bgra));
        self.talk.bytes.insert((DRAFT, n), bytes.into());
        self.talk.pictures.insert((DRAFT, n));
        self.chat_changed(DRAFT, 1000);
    }
    /// Something was dropped on the panel or its island.
    pub fn chat_gets(&mut self, monitor: isize, files: Vec<String>, pictures: Vec<Vec<u8>>, text: Option<String>) {
        self.open(PANEL, Some(monitor), None);
        self.watch_chat();
        if !files.is_empty() {
            self.add_pictures(files.into_iter().map(From::File).collect());
        } else if !pictures.is_empty() {
            self.add_pictures(pictures.into_iter().map(From::Bytes).collect());
        } else if let Some(t) = text {
            self.write_chat(&t);
        }
    }

    // The field.

    /// What was typed, pasted or composed comes to the caret, with its lines.
    pub fn write_chat(&mut self, s: &str) {
        let all = self.st.drafts.entry(Field::Chat).or_default().insert_lines(s, LONG);
        self.dirty |= topic::EDIT;
        self.edited(Field::Chat);
        if !all {
            self.st.chat.note = Some(Note::Cut);
        }
    }
    /// The text in the field is another one.
    pub fn chat_edited(&mut self) {
        (self.st.chat.note, self.talk.goal, self.words.here) = (None, None, false);
        // A crash must not cost what is being written either.
        self.chat_changed(DRAFT, SAVE / 2);
    }
    /// The screen and the surface the panel is on.
    fn chat_place(&self) -> Option<(usize, Slot)> {
        let m = self.shown.panel.as_ref().filter(|p| p.what == PANEL)?.monitor;
        let n = self.screens.iter().position(|s| s.m.id == m)?;
        let slot = [Slot::Pop, Slot::Sheet, Slot::Bar(Island::Chat)].into_iter().find(|s| self.screens[n].surface(*s).is_some_and(|f| f.what == PANEL))?;
        Some((n, slot))
    }
    /// The caret goes to where somebody points.
    pub fn point_in_chat(&mut self, n: usize, slot: Slot, (x, y): (f32, f32), select: bool) {
        let Some((r, _)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(Field::Chat).map(|(r, q)| (r.offset(s.rect.x, s.rect.y), q))) else { return };
        let Some(t) = self.st.drafts.get_mut(&Field::Chat) else { return };
        let Some(p) = written(&self.gfx.shared, self.st.rtl, &t.text, r.w) else { return };
        t.place(chars(&t.text, p.at(x - r.x, y - r.y)), select);
        self.talk.goal = None;
        self.leave_words();
        self.dirty |= topic::EDIT;
    }
    /// A key while the panel is open; `true` if that was all it was for.
    pub fn chat_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if self.panel() != Some(&PANEL) || self.shown.menu.is_some() {
            return false;
        }
        let at = self.keyboard();
        match k {
            _ if self.slash_key(k, ctrl, shift) => {}
            VK_ESCAPE if self.st.chat.list => self.do_chat(Do::List, at),
            VK_N if ctrl => self.do_chat(Do::New, at),
            VK_PRIOR | VK_NEXT => {
                let Some((n, slot)) = self.chat_place() else { return true };
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.leaf(cx, &PANEL, k == VK_NEXT));
                if self.chat_scrolled() {
                    self.dirty |= topic::CHAT;
                }
            }
            _ if ctrl && self.words_key(k) => {}
            _ if self.st.field != Some(Field::Chat) || self.focus.is_some() => return false,
            VK_RETURN if shift => self.write_chat("\n"),
            VK_RETURN => self.do_chat(Do::Send, at),
            VK_UP | VK_DOWN => self.chat_row(if k == VK_UP { Row::Up } else { Row::Down }, shift),
            VK_HOME | VK_END if !ctrl => self.chat_row(if k == VK_HOME { Row::Start } else { Row::End }, shift),
            VK_V if ctrl => {
                let host = self.link_host();
                if let Some(t) = clipboard::read_text(host) {
                    self.write_chat(&t);
                } else if let Some(c) = clipboard::read_picture(host) {
                    self.add_pictures(match c {
                        Clip::Files(f) => f.into_iter().map(From::File).collect(),
                        Clip::Image(p) => vec![From::Pixels(p)],
                        Clip::Png(b) => vec![From::Bytes(b)],
                        Clip::Text(_) => vec![],
                    });
                }
            }
            _ => {
                self.talk.goal = None;
                return false;
            }
        }
        true
    }
    fn chat_row(&mut self, m: Row, select: bool) {
        let Some(w) = self.chat_place().and_then(|(n, slot)| self.screens[n].surface(slot)?.page.edit(Field::Chat)).map(|e| e.0.w) else { return };
        let Some(t) = self.st.drafts.get_mut(&Field::Chat) else { return };
        let Some(p) = written(&self.gfx.shared, self.st.rtl, &t.text, w) else { return };
        let text = t.text.clone();
        let lines = p.lines();
        let rows: Vec<usize> = lines.iter().map(|u| chars(&text, *u)).collect();
        // The column stays the same over a short line.
        let x = self.talk.goal.unwrap_or_else(|| p.caret(units(&text, t.caret)).0);
        t.go_row(m, &rows, select, |row| {
            let (_, y, h) = p.caret(lines[row]);
            chars(&text, p.at(x, y + h / 2.0))
        });
        self.talk.goal = matches!(m, Row::Up | Row::Down).then_some(x);
        self.dirty |= topic::EDIT;
    }

    // Scrolling.

    /// After something was painted: go to the end if that was asked for. `true` if the button that leads there has to come or go.
    pub fn chat_painted(&mut self) -> bool {
        self.watch_card();
        if std::mem::take(&mut self.talk.down) {
            if let Some((n, slot)) = self.chat_place() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.show_end(cx, &PANEL));
            }
        }
        self.chat_scrolled()
    }
    pub fn chat_scrolled(&mut self) -> bool {
        let Some((n, slot)) = self.chat_place().filter(|_| !self.st.chat.list) else { return false };
        let away = self.screens[n].surface(slot).is_some_and(|s| Sheet::away(&s.page));
        std::mem::replace(&mut self.st.chat.away, away) != away
    }
}

/// What an AI gets done goes the way it goes by hand.
impl Hands for App {
    fn have(&self) -> &Workspaces {
        &self.st.workspaces
    }
    fn allowed(&self, w: &Workspace) -> bool {
        w.accepted == sum(w)
    }
    fn accept(&self, w: &Workspace) -> String {
        sum(w)
    }
    fn live(&self, id: u64) -> Option<&Live> {
        self.st.live(id)
    }
    fn start(&mut self, id: u64) -> Result<(), String> {
        let w = self.st.workspaces.by_id(id).ok_or("It is gone")?;
        self.talk.started = true;
        if w.steps.is_empty() {
            // The chat stays.
            self.arrange_windows(w.name.clone());
        } else {
            self.run_workspace(id, true);
        }
        Ok(())
    }
    fn stop(&mut self, id: u64, how: How) {
        let wish = match how {
            How::Servers => Wish::Stop,
            How::Everything => Wish::Close,
            How::Force => Wish::Force,
        };
        self.wish(id, wish);
    }
    fn list(&mut self) -> &mut Workspaces {
        &mut self.st.workspaces
    }
    fn offers(&self) -> Offers {
        self.st.offers()
    }
    fn local(&self, c: &Command) -> bool {
        // PowerShell does not look there. Nobody waits for a folder on another computer.
        let near = c.folder.as_bytes().get(1) == Some(&b':');
        let ends = ["", ".exe", ".cmd", ".bat", ".com"];
        c.shell == Shell::Cmd && near && commands::programs(c).iter().any(|p| ends.iter().any(|e| Path::new(&c.folder).join(format!("{p}{e}")).is_file()))
    }
    fn busy(&self, c: &Command) -> Option<String> {
        let all = || self.st.commanded();
        if all().count() >= commands::AT_ONCE {
            return Some(format!("{} commands are running already. Wait for one, or stop one", commands::AT_ONCE));
        }
        // Two at once in the same place get in each other's way. A server is there for the others.
        let same = |l: &&Live| l.workspace.folder.eq_ignore_ascii_case(&c.folder) && l.workspace.steps.iter().any(|s| !s.what.lasts());
        let other = all().filter(same).find_map(|l| commands::whose(l.workspace.id));
        other.filter(|_| !c.folder.is_empty() && !c.lasts).map(|(_, no)| format!("The command {no} is still working in this folder"))
    }
    fn launch(&mut self, run: u64, c: &Command) -> Result<(), String> {
        if wins::raised() {
            return Err("Smooth runs with the rights of an administrator".into());
        }
        let what = Does::Run { line: c.line.clone(), shell: c.shell, shown: c.shown, lasts: c.lasts };
        let name: String = c.line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        let w = Workspace { id: run, name, folder: c.folder.clone(), steps: vec![Step { id: 1, ..Step::new(what) }], ..Default::default() };
        self.talk.commands.insert(run, Timed::new());
        self.begin_run(w);
        self.after(Tick::Commands, 1000);
        Ok(())
    }
    fn report(&self, run: u64) -> Option<String> {
        self.said_of(run)
    }
}

/// Windows counts in units of UTF-16, a field in characters.
pub fn units(text: &str, at: usize) -> u32 {
    text.chars().take(at).map(|c| c.len_utf16() as u32).sum()
}
pub fn chars(text: &str, at: u32) -> usize {
    let mut n = 0;
    text.chars()
        .take_while(|c| {
            n += c.len_utf16() as u32;
            n <= at
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::ai::Why;
    fn state(images: Option<bool>, most: Option<u32>) -> State {
        let mut st = crate::ui::tests::state();
        st.assistant.ready = true;
        st.assistant.models = vec![Model { id: "m".into(), name: "M".into(), images, room: most, ..Default::default() }];
        st.cfg.assistant.model = "m".into();
        st.drafts.insert(Field::Chat, TextBox::new("What is this?"));
        st
    }
    #[test]
    fn places_are_counted_in_units_and_in_characters() {
        let text = "a😀é\nb";
        for (c, u) in [(0, 0), (1, 1), (2, 3), (3, 4), (4, 5), (5, 6)] {
            assert_eq!((units(text, c), chars(text, u)), (u, c));
        }
        assert_eq!(chars(text, 2), 1, "not into the middle of a sign");
        assert_eq!(chars(text, 99), 5);
    }
    #[test]
    fn a_picture_is_held_back_only_from_a_model_that_is_known_not_to_see() {
        for (images, sends) in [(Some(true), true), (None, true), (Some(false), false)] {
            let mut st = state(images, None);
            assert!(st.can_send());
            st.chat.pictures.push(1);
            assert_eq!(st.can_send(), sends, "{images:?}");
            assert_eq!((st.draft(Field::Chat), st.chat.pictures.len()), ("What is this?", 1), "nothing of it is lost");
        }
    }
    #[test]
    fn nothing_is_sent_while_it_could_not_be_or_something_is_missing() {
        let mut st = state(None, None);
        st.chat.loading = 1;
        assert!(!st.can_send(), "a picture is still on its way");
        st.chat.loading = 0;
        st.chat.all.say("a", 0, 1);
        st.chat.all.answer(7, 1);
        assert!(!st.can_send(), "one answer after the other");
        st.chat.all.hear(7, &Event::Text("b".into()), 2, true);
        st.chat.all.hear(7, &Event::End(Why::Done), 2, true);
        assert!(st.can_send());
        st.drafts.insert(Field::Chat, TextBox::new(" \n"));
        assert!(!st.can_send());
        let mut st = state(None, Some(3));
        assert!(!st.can_send(), "more than the model takes");
        st.cfg.assistant.model.clear();
        st.assistant.models.clear();
        assert!(!st.can_send(), "no model");
    }
    #[test]
    fn a_question_says_nothing_about_whoever_asks() {
        let of = |workspaces, commands| system(Date { y: 2027, m: 1, d: 2 }, Offers { workspaces, commands });
        let (s, without) = (of(true, true), of(false, false));
        assert!(s.contains("2027-01-02") && without.contains(tr("The AI may manage my workspaces")), "without tools it knows where the switch is");
        assert!([of(true, false), without.clone()].iter().all(|t| t.contains(tr("The AI may propose commands"))) && !s.contains(tr("The AI may propose commands")));
        for private in [util::user_name(), std::env::var("COMPUTERNAME").unwrap_or_default()] {
            assert!(private.len() < 4 || !s.contains(&private) && !without.contains(&private));
        }
    }
}
