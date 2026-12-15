//! Chatbox approval queue shared by the desktop window and the VR overlay.
//!
//! A finalized translated sentence is only sent after the user approves it.
//! Kagi writes a back-translation so the user can check meaning before the
//! message reaches VRChat. A prompt expires after five seconds.

use crate::kagi::{self, Kagi};
use eframe::egui;
use parking_lot::Mutex;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc::UnboundedSender;

const REVIEW_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub original: String,
    pub translated: String,
    pub reverse: String,
    pub error: String,
}
impl Prompt {
    pub fn can_send(&self) -> bool {
        !self.reverse.trim().is_empty() && self.error.is_empty()
    }
}

#[derive(Clone)]
pub struct Review {
    inner: Arc<Inner>,
}
struct Inner {
    pending: Arc<Mutex<Option<Prompt>>>,
    jobs: Sender<Job>,
    decisions: Sender<(String, bool)>,
    enabled: AtomicBool,
    generation: AtomicU64,
    settings: Mutex<Settings>,
    send: UnboundedSender<String>,
    ctx: Option<egui::Context>,
}
#[derive(Clone)]
struct Settings {
    key: String,
    model: String,
    target: String,
}
struct Job {
    generation: u64,
    src: String,
    dst: String,
    source: String,
    target: String,
}

impl Review {
    pub fn new(
        enabled: bool,
        key: String,
        model: String,
        target: String,
        send: UnboundedSender<String>,
        ctx: Option<egui::Context>,
    ) -> Self {
        let (jobs, job_rx) = mpsc::channel();
        let (decisions, decision_rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            pending: Arc::default(),
            jobs,
            decisions,
            enabled: AtomicBool::new(enabled),
            generation: AtomicU64::new(1),
            settings: Mutex::new(Settings { key, model, target }),
            send,
            ctx,
        });
        let worker = inner.clone();
        thread::Builder::new()
            .name("vrclt-review".into())
            .spawn(move || run(worker, job_rx, decision_rx))
            .ok();
        Self { inner }
    }

    pub fn configure(&self, enabled: bool, key: String, model: String, target: String) {
        let changed = {
            let mut settings = self.inner.settings.lock();
            let changed = settings.target != target;
            settings.key = key;
            settings.model = model;
            settings.target = target;
            changed
        };
        let was = self.inner.enabled.swap(enabled, Ordering::AcqRel);
        if !enabled || changed || was != enabled {
            self.invalidate();
        }
    }

    pub fn enabled(&self) -> bool {
        self.inner.enabled.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> Option<Prompt> {
        self.inner.pending.lock().clone()
    }

    pub fn offer(&self, src: &str, dst: &str, source: &str) {
        if !self.enabled() || dst.trim().is_empty() {
            return;
        }
        let target = self.inner.settings.lock().target.clone();
        let _ = self.inner.jobs.send(Job {
            generation: self.inner.generation.load(Ordering::Acquire),
            src: src.trim().into(),
            dst: dst.trim().into(),
            source: source.trim().into(),
            target,
        });
    }

    /// Return true when this approval actually belonged to the visible prompt.
    pub fn decide(&self, id: &str, approve: bool) -> bool {
        let visible = self
            .inner
            .pending
            .lock()
            .as_ref()
            .is_some_and(|p| p.id == id);
        if !visible {
            return false;
        }
        let _ = self.inner.decisions.send((id.into(), approve));
        true
    }

    pub fn invalidate(&self) {
        self.inner.generation.fetch_add(1, Ordering::AcqRel);
        if self.clear() {
            self.wake();
        }
    }

    fn clear(&self) -> bool {
        self.inner.pending.lock().take().is_some()
    }

    fn wake(&self) {
        if let Some(ctx) = &self.inner.ctx {
            crate::platform::wake_console(ctx);
        }
    }
}

fn run(inner: Arc<Inner>, jobs: Receiver<Job>, decisions: Receiver<(String, bool)>) {
    while let Ok(job) = jobs.recv() {
        if job.generation != inner.generation.load(Ordering::Acquire)
            || !inner.enabled.load(Ordering::Acquire)
        {
            continue;
        }
        let settings = inner.settings.lock().clone();
        let prompt = prepare(&settings, &job);
        if job.generation != inner.generation.load(Ordering::Acquire)
            || !inner.enabled.load(Ordering::Acquire)
        {
            continue;
        }
        *inner.pending.lock() = Some(prompt.clone());
        if let Some(ctx) = &inner.ctx {
            crate::platform::wake_console(ctx);
        }
        let deadline = std::time::Instant::now() + REVIEW_TIMEOUT;
        let mut approved = false;
        while std::time::Instant::now() < deadline {
            if job.generation != inner.generation.load(Ordering::Acquire)
                || !inner.enabled.load(Ordering::Acquire)
            {
                break;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match decisions.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok((id, yes)) if id == prompt.id => {
                    approved = yes && prompt.can_send();
                    break;
                }
                Ok(_) => continue,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if approved {
            let _ = inner.send.send(prompt.translated.clone());
        }
        if let Some(mut current) = inner.pending.lock().take()
            && current.id == prompt.id
        {
            current.reverse.clear();
        }
        if let Some(ctx) = &inner.ctx {
            crate::platform::wake_console(ctx);
        }
    }
}

fn prepare(settings: &Settings, job: &Job) -> Prompt {
    let id = next_id();
    let mut source = job.source.trim().to_owned();
    let mut reverse = String::new();
    let mut error = String::new();
    if job.src.is_empty() {
        error = "review_missing_original".into();
    } else if settings.key.trim().is_empty() {
        error = "err_kagi_api_key_empty".into();
    } else if let Some(client) = Kagi::new(&settings.key, &settings.model) {
        if !valid_language(&source) || source.eq_ignore_ascii_case("und") {
            match client.detect_language(&job.src) {
                Ok(code) => source = code,
                Err(_) => error = "review_reverse_failed".into(),
            }
        }
        if error.is_empty() && source.is_empty() {
            error = "review_reverse_failed".into();
        }
        if error.is_empty() {
            match client.translate(&job.dst, &job.target, &source, &kagi::context("")) {
                Ok(text) => reverse = text,
                Err(_) => error = "review_reverse_failed".into(),
            }
        }
    } else {
        error = "err_kagi_api_key_empty".into();
    }
    Prompt {
        id,
        original: job.src.clone(),
        translated: job.dst.clone(),
        reverse,
        error,
    }
}

fn valid_language(code: &str) -> bool {
    let mut parts = code.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    (2..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|part| {
            !part.is_empty() && part.len() <= 8 && part.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

fn next_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:x}{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_are_validated_before_detection() {
        for code in ["ko", "en", "zh-Hans", "pt-BR", "yue"] {
            assert!(valid_language(code), "{code}");
        }
        for code in ["", "k", "한국어", "en--US"] {
            assert!(!valid_language(code), "{code}");
        }
        // `und` is a BCP-47 tag but means undetermined; prepare() sends it to
        // Kagi's detector instead of using it as a source language.
        assert!(valid_language("und"));
    }
}
