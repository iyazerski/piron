use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Image, TextEdit, Tx, WakeKey};
use rune_kit::diff::{self, DiffState};
use rune_kit::{FileNode, FileTree, TreeModel};
use rustc_hash::FxHashMap;

use super::ModelSelectorState;
use super::attach::Attached;
use super::draft::Draft;
use super::review::{CommentDraft, ReviewComment};
use crate::client::Subscription;
use crate::data::{
    Chat, ComposerInfo, Dialog, DialogKind, Message, Part, Project, Queued, Role, Run, Skill,
    ToolState, TurnChanges,
};
use crate::dictation::Listening;
const INFO_EVERY: Duration = Duration::from_secs(8);
const COPIED_FOR: Duration = Duration::from_secs(2);
/// How much earlier than its send a message's own timestamp may be.
const CLOCK_SLACK_MS: i64 = 2000;

pub struct ChatPage {
    pub nav: u64,
    pub target: Target,
    pub composer: TextEdit,
    pub info: Option<ComposerInfo>,
    pub(super) info_req: u64,
    pub overlay: Overlay,
    pub model_picker: ModelSelectorState,
    pub completions: Completions,
    pub(super) searching_files: bool,
    pub queue_edit: Option<QueueEdit>,
    pub attached: Vec<Attached>,
    pub review_comments: Vec<ReviewComment>,
    pub comment_draft: Option<CommentDraft>,
    pub far_from_bottom: bool,
    pub transcript_height: f32,
    pub voice: Voice,
    /// Edits aimed at a field that's gone (an answered question) land here.
    pub(super) scratch: TextEdit,
    pub(super) next_dictation: u64,
    /// Cached composer Markdown markup keyed by source text.
    pub composer_markup: RefCell<(String, crate::markup::Markup)>,
}

pub enum Voice {
    Idle,
    Note(String),
    Authorizing,
    Listening(Dictating),
    Transcribing,
}

impl Voice {
    pub fn active(&self) -> bool {
        !matches!(self, Self::Idle | Self::Note(_))
    }

    pub fn listening(&self) -> Option<&Dictating> {
        match self {
            Self::Listening(d) => Some(d),
            Self::Idle | Self::Note(_) | Self::Authorizing | Self::Transcribing => None,
        }
    }
}

pub struct Dictating {
    pub id: u64,
    pub session: Listening,
    pub started: Instant,
    pub(super) _limit: crate::api::Timer,
    pub levels: VecDeque<f32>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "the page is boxed whole, and is either one for its life"
)]
pub enum Target {
    New(Draft),
    Existing(Existing),
}

pub struct Existing {
    pub id: String,
    pub chat: Option<Chat>,
    pub(super) feed: Option<Subscription>,
    pub page: Option<Vec<Message>>,
    pub before: Vec<Message>,
    pub older_remaining: usize,
    pub(super) loading_earlier: bool,
    pub turn_changes: Vec<TurnChanges>,
    pub before_changes: Vec<TurnChanges>,
    pub run: Option<Run>,
    pub queued: Vec<Queued>,
    pub error: Option<String>,
    pub pending: Vec<Pending>,
    /// The locally sent prompt held at the top.
    pub top: Option<Top>,
    /// The folds the user opened (`true`) or closed, by key; the rest show
    /// as their kind does by default.
    pub open_groups: HashMap<String, bool>,
    pub wrapped_code: HashSet<String>,
    pub tool_outputs: HashMap<String, Option<Result<crate::data::ToolOutput, String>>>,
    pub question: Option<QuestionForm>,
    pub thumbs: HashMap<(String, usize), Option<Image>>,
    pub file_links: FileLinks,
    pub file_links_gen: u64,
    pub prepared: PreparedCache,
    pub reveal: ReplyReveal,
    pub(super) info_at: Option<Instant>,
    pub(super) copied: Option<(String, Instant)>,
    pub changes: Option<Changes>,
    pub changes_of: ChangeTarget,
    pub changes_loading: bool,
    pub(super) changes_req: u64,
    pub details_open: bool,
    pub details: Option<Result<crate::data::ChatDetails, String>>,
    pub(super) details_loading: bool,
    pub(super) details_dirty: bool,
    pub(super) details_req: u64,
    pub(super) details_at: Option<Instant>,
    pub(super) details_reset: Option<crate::api::Timer>,
    pub(super) quota_revision: u64,
}

/// Rune asks for inline-code links while drawing; cache filesystem lookups within the frame.
pub type FileLinks = Rc<RefCell<FxHashMap<String, Option<String>>>>;

const REVEAL_WAKE: WakeKey = WakeKey::new(0x5245_564c);
const MAX_REVEAL_WORDS: usize = 80;
const MAX_REVEAL_WAIT: f64 = 2.0;

#[derive(Default)]
pub struct ReplyReveal {
    key: Option<String>,
    /// Byte prefix of the active text part already handed to Rune; `None` means all of it.
    shown_len: Option<usize>,
    /// Scheduled start time of the last word handed to Rune.
    until: f64,
    /// Scheduled fade-completion time of the last word handed to Rune.
    fade_until: f64,
    wake_armed: bool,
    pub fade: f32,
}

impl ReplyReveal {
    pub fn shown<'a>(&self, key: &str, text: &'a str) -> &'a str {
        if self.key.as_deref() != Some(key) {
            return text;
        }
        match self.shown_len {
            Some(len) if len < text.len() && text.is_char_boundary(len) => &text[..len],
            _ => text,
        }
    }

    pub(super) fn reset(&mut self, tx: &mut Tx) -> bool {
        let had_gate = self.shown_len.is_some();
        if self.wake_armed {
            tx.cancel_wake(REVEAL_WAKE);
        }
        *self = Self::default();
        had_gate
    }

    pub(super) fn update(&mut self, tx: &mut Tx, previous: Option<&Message>, reply: &Message) {
        let Some(Part::Text { text }) = reply.parts.last() else {
            self.reset(tx);
            return;
        };
        let now = tx.clock();
        let part_index = reply.parts.len() - 1;
        let same_part = matches_reveal_key(self.key.as_deref(), &reply.id, part_index)
            && previous.is_some_and(|m| {
                m.id == reply.id
                    && m.parts.len() == reply.parts.len()
                    && matches!(m.parts.last(), Some(Part::Text { text: old }) if text.starts_with(old.as_str()))
            });

        let shown = if same_part {
            self.shown_len
                .unwrap_or_else(|| match previous.and_then(|m| m.parts.last()) {
                    Some(Part::Text { text: old }) => old.len(),
                    _ => 0,
                })
                .min(text.len())
        } else {
            self.key = Some(format!("{}#{part_index}", reply.id));
            self.shown_len = None;
            self.until = now;
            self.fade_until = now;
            0
        };

        let shown = if text.is_char_boundary(shown) {
            shown
        } else {
            0
        };
        self.apply(now, text, shown, tx);
    }

    pub(super) fn advance(&mut self, now: f64, reply: &Message, tx: &mut Tx) -> bool {
        let Some(shown) = self.shown_len else {
            return false;
        };
        let Some(Part::Text { text }) = reply.parts.last() else {
            return self.reset(tx);
        };
        if !matches_reveal_key(self.key.as_deref(), &reply.id, reply.parts.len() - 1) {
            return self.reset(tx);
        }
        if now < self.fade_until {
            return false;
        }
        let shown = shown.min(text.len());
        if !text.is_char_boundary(shown) {
            return self.reset(tx);
        }
        self.apply(now, text, shown, tx)
    }

    fn apply(&mut self, now: f64, text: &str, shown: usize, tx: &mut Tx) -> bool {
        // Show very large bursts whole rather than falling behind the stream.
        let remaining = (self.fade_until - now).max(0.0);
        let backlog = text[shown..]
            .split_whitespace()
            .take(MAX_REVEAL_WORDS)
            .count();
        if backlog >= MAX_REVEAL_WORDS
            || estimate_reveal_wait(text, shown, remaining, MAX_REVEAL_WAIT) > MAX_REVEAL_WAIT
        {
            let changed = self.shown_len.is_some();
            self.shown_len = None;
            self.until = now;
            self.fade_until = now;
            self.fade = 0.0;
            self.set_wake(tx, None);
            return changed;
        }

        let waiting = now < self.fade_until;
        let next = next_reveal_end(text, shown, waiting);
        let changed = next != shown;
        if changed {
            let words = text[shown..next].split_whitespace().count();
            self.schedule(now, words);
        }
        if next < text.len() {
            self.shown_len = Some(next);
            self.set_wake(tx, Some(self.fade_until));
        } else {
            self.shown_len = None;
            self.set_wake(tx, None);
        }
        changed
    }

    fn schedule(&mut self, now: f64, words: usize) {
        if words == 0 {
            return;
        }
        // Mirror Rune's RevealPhase / RevealChain timing so fade_until matches
        // when the last revealed word finishes fading to alpha 1.0.
        let chain_at = self.until.max(now);
        let queued_words = ((chain_at - now) / 0.0055) as usize;
        let stagger = word_stagger(words + queued_words);
        let first_start = if chain_at > now {
            chain_at + stagger
        } else {
            now
        };
        let last_start = first_start + (words - 1) as f64 * stagger;
        let span = last_start - now;
        let next_fade = fade_for_span(span);
        // Never shorten the fade while earlier words are still fading, or new
        // words can finish ahead of them.
        self.fade = if now < self.fade_until {
            self.fade.max(next_fade)
        } else {
            next_fade
        };
        self.until = last_start;
        self.fade_until = self.fade_until.max(last_start + f64::from(self.fade));
    }

    fn set_wake(&mut self, tx: &mut Tx, due: Option<f64>) {
        match due {
            Some(at) => {
                tx.wake_at_key(REVEAL_WAKE, at);
                self.wake_armed = true;
            }
            None if self.wake_armed => {
                tx.cancel_wake(REVEAL_WAKE);
                self.wake_armed = false;
            }
            None => {}
        }
    }
}

fn matches_reveal_key(current: Option<&str>, id: &str, part_index: usize) -> bool {
    let Some(current) = current else {
        return false;
    };
    let Some((cur_id, cur_idx)) = current.rsplit_once('#') else {
        return false;
    };
    cur_id == id && cur_idx.parse::<usize>().ok() == Some(part_index)
}

fn word_stagger(pending: usize) -> f64 {
    let k = (pending as f32 / 24.0).clamp(0.0, 1.0);
    f64::from(0.020 + (0.0055 - 0.020) * k)
}

fn fade_for_span(span: f64) -> f32 {
    if span < 0.12 {
        0.14
    } else if span < 0.28 {
        0.32
    } else {
        0.62
    }
}

fn estimate_reveal_wait(text: &str, mut shown: usize, mut remaining: f64, limit: f64) -> f64 {
    let mut first = true;
    while shown < text.len() {
        let next = next_reveal_end(text, shown, false);
        if next <= shown {
            break;
        }
        let words = text[shown..next].split_whitespace().count();
        if words > 0 {
            let stagger = word_stagger(words);
            let span = (words - 1) as f64 * stagger;
            remaining += span + f64::from(fade_for_span(span));
            if !first {
                remaining += stagger;
            }
            if remaining > limit {
                return remaining;
            }
            first = false;
        }
        shown = next;
    }
    remaining
}

fn opening_fence(line: &str) -> Option<(u8, usize)> {
    let bytes = line.as_bytes();
    let indent = bytes.iter().take(4).take_while(|&&b| b == b' ').count();
    if indent == 4 {
        return None;
    }
    let rest = &bytes[indent..];
    let ch = *rest.first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = rest.iter().take_while(|&&b| b == ch).count();
    if len < 3 || (ch == b'`' && rest[len..].contains(&b'`')) {
        return None;
    }
    Some((ch, len))
}

fn closes_fence(line: &str, ch: u8, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let indent = bytes.iter().take(4).take_while(|&&b| b == b' ').count();
    if indent == 4 {
        return false;
    }
    let rest = &bytes[indent..];
    let len = rest.iter().take_while(|&&b| b == ch).count();
    len >= min_len && rest[len..].iter().all(|b| b.is_ascii_whitespace())
}

/// Returns the byte offset up to which `text` may be revealed right now.
/// Advances at most one top-level block boundary (blank line outside fenced code blocks)
/// past `shown`, and holds at that boundary while `waiting` is true.
fn next_reveal_end(text: &str, shown: usize, waiting: bool) -> usize {
    let mut fence: Option<(u8, usize)> = None;
    let mut pos = 0;
    let mut in_blank = false;
    let mut seen_content = false;
    let mut block_end: Option<usize> = None;
    let mut released_next = false;

    for raw in text.split_inclusive('\n') {
        let start = pos;
        pos += raw.len();
        let line = raw.trim_end_matches(['\r', '\n']);

        if let Some((ch, len)) = fence {
            if closes_fence(line, ch, len) {
                fence = None;
            }
            in_blank = false;
            seen_content = true;
            continue;
        }

        let blank = line.bytes().all(|b| b.is_ascii_whitespace());
        if blank {
            if seen_content && !in_blank {
                block_end = Some(start);
            }
            in_blank = true;
            continue;
        }

        if in_blank && let Some(end) = block_end {
            if start < shown {
                // `shown` is already inside this block or later.
            } else if shown >= end {
                if waiting && !released_next {
                    return shown;
                }
                released_next = true;
            } else {
                return end;
            }
            block_end = None;
        }

        if let Some(opened) = opening_fence(line) {
            fence = Some(opened);
        }
        in_blank = false;
        seen_content = true;
    }

    text.len()
}

pub struct PreparedText {
    pub source: Rc<str>,
    pub shown: Rc<str>,
    pub modified: bool,
}

/// Cache user-message list-exit transforms across frames to skip per-frame Markdown parsing.
pub type PreparedCache = Rc<RefCell<FxHashMap<String, PreparedText>>>;

#[derive(Clone, PartialEq, Eq)]
pub enum ChangeTarget {
    Turn(String),
    Chat,
}

pub enum Changes {
    Loading,
    Ready(Box<DiffPage>),
    Failed(String),
}

pub struct ChangedFile {
    pub index: usize,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Default)]
pub struct DiffPage {
    pub diff: DiffState,
    pub files: TreeModel<FileNode<ChangedFile>>,
    pub show_files: Option<bool>,
    pub truncated: bool,
    pub marked_lines: Vec<(usize, rune_kit::diff::Side, u32)>,
}

impl DiffPage {
    pub fn new(patch: &str, truncated: bool) -> Self {
        let mut diff = DiffState::new(diff::parse(patch));
        diff.set_wrap(true);

        // The tree sorts by name, but navigation uses the original patch order.
        let entries = diff.files().iter().enumerate().map(|(index, file)| {
            let entry = ChangedFile {
                index,
                additions: file.additions() as u32,
                deletions: file.deletions() as u32,
            };
            (file.path(), entry)
        });
        let mut files = FileTree::new().key("changed-files").build(entries);
        files.expand_all();
        Self {
            diff,
            files,
            show_files: None,
            truncated,
            marked_lines: Vec::new(),
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum Overlay {
    Closed,
    Menu,
    OpenIn,
}

#[derive(Default)]
pub struct Completions {
    pub skills: SkillList,
    pub files: Option<FileSearch>,
    pub hovered: Option<usize>,
    pub active: usize,
    pub dismissed: Option<(usize, u8)>,
    pub(super) skill_key: String,
}

pub struct FileSearch {
    pub query: std::sync::Arc<str>,
    pub result: Option<Result<Vec<String>, String>>,
    pub(super) timer: Option<crate::api::Timer>,
}

#[derive(Default)]
pub enum SkillList {
    #[default]
    Loading,
    Ready(Vec<Skill>),
    Failed(String),
}

pub struct QueueEdit {
    pub id: String,
    pub draft: TextEdit,
    pub attached: Vec<Attached>,
    pub images: usize,
    pub saving: bool,
}

pub struct Top {
    /// Matches the pending prompt's send time, then pi's timestamp once it's written.
    pub at: i64,
    /// The send time. It keys the prompt's bubble, so pi's copy takes the pending one's place.
    pub sent: i64,
    /// Whether the bubble has laid out and started rising into view. While false, the
    /// transcript holds off bottom-pinning so the send glides smoothly to the new turn.
    pub shown: bool,
}

impl Top {
    pub(super) fn new(at: i64) -> Self {
        Self {
            at,
            sent: at,
            shown: false,
        }
    }
}

pub struct Pending {
    pub text: String,
    pub images: Vec<Option<Image>>,
    /// When it was sent, in epoch milliseconds, so an older message with the
    /// same text doesn't stand for it.
    pub at: i64,
}

pub struct QuestionForm {
    pub dialog: Dialog,
    pub field: TextEdit,
    pub sending: bool,
    /// Whether the card has risen into view (see `Top::shown`).
    pub shown: bool,
}

impl ChatPage {
    pub(super) fn new(nav: u64, target: Target, composer: TextEdit) -> Self {
        Self {
            nav,
            target,
            composer,
            info: None,
            info_req: 0,
            overlay: Overlay::Closed,
            model_picker: ModelSelectorState::default(),
            completions: Completions::default(),
            searching_files: false,
            queue_edit: None,
            attached: Vec::new(),
            review_comments: Vec::new(),
            comment_draft: None,
            far_from_bottom: false,
            transcript_height: 0.0,
            voice: Voice::Idle,
            scratch: TextEdit::default(),
            next_dictation: 0,
            composer_markup: RefCell::default(),
        }
    }

    pub fn project(&self) -> Option<&Project> {
        match &self.target {
            Target::New(draft) => draft.selected_project(),
            Target::Existing(chat) => chat.chat.as_ref()?.project.as_ref(),
        }
    }

    pub fn existing(&self) -> Option<&Existing> {
        match &self.target {
            Target::Existing(chat) => Some(chat),
            Target::New(_) => None,
        }
    }

    pub fn existing_mut(&mut self) -> Option<&mut Existing> {
        match &mut self.target {
            Target::Existing(chat) => Some(chat),
            Target::New(_) => None,
        }
    }

    pub fn draft(&self) -> Option<&Draft> {
        match &self.target {
            Target::New(draft) => Some(draft),
            Target::Existing(_) => None,
        }
    }

    pub fn draft_mut(&mut self) -> Option<&mut Draft> {
        match &mut self.target {
            Target::New(draft) => Some(draft),
            Target::Existing(_) => None,
        }
    }

    pub fn is_working(&self) -> bool {
        self.existing()
            .and_then(|c| c.chat.as_ref())
            .is_some_and(Chat::is_working)
    }

    pub fn can_send(&self) -> bool {
        !self
            .existing()
            .and_then(|c| c.chat.as_ref())
            .is_some_and(|c| c.open_elsewhere)
    }

    pub fn cancel_queue_edit(&mut self) {
        if let Some(edit) = self.queue_edit.take() {
            self.composer = edit.draft;
            self.attached = edit.attached;
        }
    }
}

impl Target {
    pub(super) fn key(&self) -> &str {
        match self {
            Self::New(_) => "new",
            Self::Existing(chat) => &chat.id,
        }
    }
}

impl Existing {
    pub fn copied_key(&self) -> Option<&str> {
        self.copied
            .as_ref()
            .filter(|(_, at)| at.elapsed() < COPIED_FOR)
            .map(|(key, _)| key.as_str())
    }

    pub fn just_copied(&self, id: &str) -> bool {
        self.copied_key() == Some(id)
    }

    pub(super) fn expire_copied(&mut self) -> bool {
        let expired = self
            .copied
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= COPIED_FOR);
        if expired {
            self.copied = None;
        }
        expired
    }

    pub fn messages(&self) -> impl Iterator<Item = &Message> {
        self.before.iter().chain(self.page.iter().flatten())
    }

    pub fn shows_clock(&self) -> bool {
        let working = self.chat.as_ref().is_some_and(Chat::is_working);
        working
            && self.question.is_none()
            && self.page.as_ref().is_some_and(|page| {
                page.last().is_none_or(|m| {
                    m.role == Role::User
                        || !m.parts.iter().any(|p| match p {
                            Part::Text { .. } => true,
                            Part::Tool { state, .. } => *state == ToolState::Running,
                            Part::Thinking { .. }
                            | Part::Image { .. }
                            | Part::Error { .. }
                            | Part::Note { .. } => false,
                        })
                })
            })
    }

    pub(super) fn new(id: String, chat: Option<Chat>) -> Self {
        Self {
            id,
            chat,
            feed: None,
            page: None,
            before: Vec::new(),
            older_remaining: 0,
            loading_earlier: false,
            turn_changes: Vec::new(),
            before_changes: Vec::new(),
            run: None,
            queued: Vec::new(),
            error: None,
            pending: Vec::new(),
            top: None,
            open_groups: HashMap::new(),
            wrapped_code: HashSet::new(),
            tool_outputs: HashMap::new(),
            question: None,
            thumbs: HashMap::new(),
            file_links: FileLinks::default(),
            file_links_gen: 0,
            prepared: PreparedCache::default(),
            reveal: ReplyReveal::default(),
            info_at: None,
            copied: None,
            changes: None,
            changes_of: ChangeTarget::Chat,
            changes_loading: false,
            changes_req: 0,
            details_open: false,
            details: None,
            details_loading: false,
            details_dirty: true,
            details_req: 0,
            details_at: None,
            details_reset: None,
            quota_revision: 0,
        }
    }

    pub(super) fn invalidate_details(&mut self) {
        self.details_at = None;
        self.details_dirty = true;
    }

    pub(super) fn info_due(&self) -> bool {
        self.info_at.is_none_or(|t| t.elapsed() >= INFO_EVERY)
    }

    pub fn confirm_pending(&mut self, run: Option<&Run>) {
        let page = self.page.as_deref().unwrap_or_default();
        let queued = |text: &str| {
            run.into_iter()
                .flat_map(|r| r.steering.iter().chain(&r.follow_up))
                .any(|t| t.trim() == text)
        };
        if let Some(top) = &mut self.top
            && let Some(pending) = self.pending.iter().find(|p| p.at == top.at)
        {
            if let Some(message) = page.iter().find(|m| pending.matches(m)) {
                top.at = message.created_at;
            } else if pending.images.is_empty() && queued(&pending.text) {
                self.top = None;
            }
        }
        self.pending.retain(|p| {
            let arrived = page.iter().any(|m| p.matches(m));
            !arrived && !(p.images.is_empty() && queued(&p.text))
        });
    }
}

impl Pending {
    fn matches(&self, m: &Message) -> bool {
        if m.role != Role::User
            || m.created_at < self.at - CLOCK_SLACK_MS
            || m.images().count() != self.images.len()
        {
            return false;
        }
        let mut texts = m.parts.iter().filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        });
        match (texts.next(), texts.next()) {
            (None, _) => self.text.is_empty(),
            (Some(only), None) => only.trim() == self.text,
            (Some(_), Some(_)) => m.text().trim() == self.text,
        }
    }
}

impl QuestionForm {
    pub(super) fn new(dialog: Dialog) -> Self {
        let typed = match dialog.dialog {
            DialogKind::Input | DialogKind::Editor => dialog.prefill.clone().unwrap_or_default(),
            DialogKind::Select | DialogKind::Confirm => String::new(),
        };
        Self {
            field: TextEdit::new(typed),
            dialog,
            sending: false,
            shown: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::MessageStatus;

    #[test]
    fn previews_clear_only_after_matching_delivery() {
        let typed = "[Image 1](</tmp/image.png>) - review this.\nPlease $commit the fix";
        let mut chat = Existing::new("chat".into(), None);
        chat.pending.push(Pending {
            text: typed.into(),
            images: vec![None],
            at: 10_000,
        });
        let message = Message {
            id: "user".into(),
            role: Role::User,
            created_at: 1,
            ended_at: 10_100,
            status: MessageStatus::Complete,
            parts: vec![Part::Text { text: typed.into() }, Part::Image { index: 0 }],
        };
        chat.page = Some(vec![message]);
        chat.confirm_pending(None);
        assert_eq!(chat.pending.len(), 1, "an old message is not this send");

        let m = &mut chat.page.as_mut().unwrap()[0];
        m.created_at = 10_100;
        m.parts.pop();
        chat.confirm_pending(None);
        assert_eq!(chat.pending.len(), 1, "the attachment has not arrived");

        chat.page.as_mut().unwrap()[0]
            .parts
            .push(Part::Image { index: 0 });
        chat.confirm_pending(None);
        assert!(
            chat.pending.is_empty(),
            "the delivered skill still has a preview"
        );
        chat.confirm_pending(None);
        assert!(
            chat.pending.is_empty(),
            "later frames keep the preview cleared"
        );

        chat.pending.push(Pending {
            text: "please $commit".into(),
            images: Vec::new(),
            at: 10_000,
        });
        chat.page = Some(Vec::new());
        chat.confirm_pending(None);
        assert_eq!(chat.pending.len(), 1, "keep the preview until delivery");
        chat.confirm_pending(Some(&Run {
            steering: vec!["please $commit".into()],
            ..Run::default()
        }));
        assert!(chat.pending.is_empty(), "pi already shows the queued send");
    }
}
