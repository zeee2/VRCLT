//! Chatbox approval queue shared by the desktop window and the VR overlay.
//!
//! A finalized translated sentence is sent to VRChat after approval or
//! automatically when simultaneous LLM self-review marks it safe (`ok: true`)
//! and `review.auto_send_if_ok` is enabled. Otherwise Kagi (or the pre-computed
//! LLM back-translation) is shown in a 5-second approval dialog.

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

pub const TIMEOUT_SECS: f32 = 5.0;
const REVIEW_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreReview {
    pub reverse: String,
    pub ok: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub original: String,
    pub translated: String,
    pub reverse: String,
    pub reason: String,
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
    deadline: Mutex<Option<(String, std::time::Instant)>>,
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
    auto_send_if_ok: bool,
    source_hint: String,
    backend: String,
}

fn normalize_backend(backend: &str) -> String {
    match backend.trim().to_ascii_lowercase().as_str() {
        "llm" => "llm".into(),
        "kagi" => "kagi".into(),
        _ => "auto".into(),
    }
}
struct Job {
    generation: u64,
    src: String,
    dst: String,
    source: String,
    target: String,
    pre_review: Option<PreReview>,
}

impl Review {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        enabled: bool,
        key: String,
        model: String,
        target: String,
        auto_send_if_ok: bool,
        source_hint: String,
        send: UnboundedSender<String>,
        ctx: Option<egui::Context>,
    ) -> Self {
        let (jobs, job_rx) = mpsc::channel();
        let (decisions, decision_rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            pending: Arc::default(),
            deadline: Mutex::new(None),
            jobs,
            decisions,
            enabled: AtomicBool::new(enabled),
            generation: AtomicU64::new(1),
            settings: Mutex::new(Settings {
                key,
                model,
                target,
                auto_send_if_ok,
                source_hint,
                backend: "auto".into(),
            }),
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

    pub fn configure(
        &self,
        enabled: bool,
        key: String,
        model: String,
        target: String,
        auto_send_if_ok: bool,
        source_hint: String,
    ) {
        let changed = {
            let mut settings = self.inner.settings.lock();
            let changed = settings.target != target;
            settings.key = key;
            settings.model = model;
            settings.target = target;
            settings.auto_send_if_ok = auto_send_if_ok;
            settings.source_hint = source_hint;
            changed
        };
        let was = self.inner.enabled.swap(enabled, Ordering::AcqRel);
        if !enabled || changed || was != enabled {
            self.invalidate();
        }
    }

    pub fn set_backend(&self, backend: &str) {
        let next = normalize_backend(backend);
        let changed = {
            let mut settings = self.inner.settings.lock();
            let changed = settings.backend != next;
            settings.backend = next;
            changed
        };
        if changed {
            self.invalidate();
        }
    }

    #[cfg(test)]
    pub fn backend(&self) -> String {
        self.inner.settings.lock().backend.clone()
    }

    pub fn remaining_sec(&self, id: &str) -> Option<f32> {
        let guard = self.inner.deadline.lock();
        guard.as_ref().and_then(|(pid, deadline)| {
            (pid == id).then(|| {
                deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .as_secs_f32()
            })
        })
    }

    pub fn enabled(&self) -> bool {
        self.inner.enabled.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> Option<Prompt> {
        self.inner.pending.lock().clone()
    }

    pub fn offer_reviewed(
        &self,
        src: &str,
        dst: &str,
        source: &str,
        pre_review: Option<PreReview>,
    ) {
        let src_trimmed = src.trim();
        let dst_trimmed = dst.trim();
        if !self.enabled() || dst_trimmed.is_empty() {
            return;
        }
        let settings = self.inner.settings.lock().clone();
        let force_kagi = settings.backend == "kagi";
        let pre_review = if force_kagi { None } else { pre_review };
        if !force_kagi
            && let Some(pr) = &pre_review
            && settings.auto_send_if_ok
            && pr.ok
            && !src_trimmed.is_empty()
            && !pr.reverse.trim().is_empty()
            && pr.reason.trim().is_empty()
        {
            let _ = self.inner.send.send(dst_trimmed.to_owned());
            self.wake();
            return;
        }
        let _ = self.inner.jobs.send(Job {
            generation: self.inner.generation.load(Ordering::Acquire),
            src: src_trimmed.into(),
            dst: dst_trimmed.into(),
            source: source.trim().into(),
            target: settings.target,
            pre_review,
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
        *self.inner.deadline.lock() = None;
        self.inner.pending.lock().take().is_some()
    }

    fn wake(&self) {
        if let Some(ctx) = &self.inner.ctx {
            crate::platform::wake_console(ctx);
        }
    }
}

fn run(inner: Arc<Inner>, jobs: Receiver<Job>, decisions: Receiver<(String, bool)>) {
    let mut cached_kagi: Option<(String, String, Kagi)> = None;
    while let Ok(job) = jobs.recv() {
        if job.generation != inner.generation.load(Ordering::Acquire)
            || !inner.enabled.load(Ordering::Acquire)
        {
            continue;
        }
        let settings = inner.settings.lock().clone();
        let prompt = prepare(&settings, &job, &mut cached_kagi);
        if job.generation != inner.generation.load(Ordering::Acquire)
            || !inner.enabled.load(Ordering::Acquire)
        {
            continue;
        }
        let deadline = std::time::Instant::now() + REVIEW_TIMEOUT;
        *inner.deadline.lock() = Some((prompt.id.clone(), deadline));
        *inner.pending.lock() = Some(prompt.clone());
        if let Some(ctx) = &inner.ctx {
            crate::platform::wake_console(ctx);
        }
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
        {
            let mut guard = inner.deadline.lock();
            if guard.as_ref().is_some_and(|(id, _)| id == &prompt.id) {
                *guard = None;
            }
        }
        if let Some(ctx) = &inner.ctx {
            crate::platform::wake_console(ctx);
        }
    }
}

fn prepare(
    settings: &Settings,
    job: &Job,
    cached_kagi: &mut Option<(String, String, Kagi)>,
) -> Prompt {
    let id = next_id();
    if settings.backend != "kagi"
        && let Some(pr) = &job.pre_review
    {
        let reverse = pr.reverse.trim().to_owned();
        let reason = pr.reason.trim().to_owned();
        let error = if job.src.is_empty() {
            "review_missing_original".into()
        } else if reverse.is_empty() {
            "review_reverse_failed".into()
        } else {
            String::new()
        };
        return Prompt {
            id,
            original: job.src.clone(),
            translated: job.dst.clone(),
            reverse,
            reason,
            error,
        };
    }

    let mut source = job.source.trim().to_owned();
    if (!valid_language(&source) || source.eq_ignore_ascii_case("und"))
        && valid_language(settings.source_hint.trim())
        && !settings.source_hint.trim().eq_ignore_ascii_case("und")
    {
        source = settings.source_hint.trim().to_owned();
    }

    let mut reverse = String::new();
    let mut error = String::new();
    if job.src.is_empty() {
        error = "review_missing_original".into();
    } else if settings.key.trim().is_empty() {
        error = "err_kagi_api_key_empty".into();
    } else {
        let cache_hit = cached_kagi
            .as_ref()
            .is_some_and(|(k, m, _)| k == settings.key.trim() && m == settings.model.trim());
        if !cache_hit {
            *cached_kagi = Kagi::new(&settings.key, &settings.model).map(|client| {
                (
                    settings.key.trim().into(),
                    settings.model.trim().into(),
                    client,
                )
            });
        }
        if let Some((_, _, client)) = cached_kagi.as_ref() {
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
    }
    Prompt {
        id,
        original: job.src.clone(),
        translated: job.dst.clone(),
        reverse,
        reason: String::new(),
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

    #[test]
    fn auto_send_dispatches_clean_pre_review_without_prompt() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let review = Review::new(
            true,
            String::new(),
            "standard".into(),
            "en".into(),
            true,
            "ko".into(),
            tx,
            None,
        );
        review.offer_reviewed(
            "V수면 하러 갈게",
            "I'm going to VR sleep.",
            "ko",
            Some(PreReview {
                reverse: "VR 수면하러 갈게.".into(),
                ok: true,
                reason: String::new(),
            }),
        );
        assert_eq!(rx.try_recv().unwrap(), "I'm going to VR sleep.");
        assert!(review.snapshot().is_none());
    }

    #[test]
    fn flagged_pre_review_opens_manual_prompt_immediately_with_reason() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let review = Review::new(
            true,
            String::new(),
            "standard".into(),
            "ja".into(),
            true,
            "ko".into(),
            tx,
            None,
        );
        review.offer_reviewed(
            "브이수이 갈게",
            "V水行くね",
            "ko",
            Some(PreReview {
                reverse: "V물 갈게".into(),
                ok: false,
                reason: "V睡 오인식 가능성".into(),
            }),
        );
        assert!(rx.try_recv().is_err());
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let prompt = loop {
            if let Some(p) = review.snapshot() {
                break p;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for prompt"
            );
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(prompt.reason, "V睡 오인식 가능성");
        assert!(prompt.can_send());
        assert!(review.decide(&prompt.id, true));

        let send_deadline = std::time::Instant::now() + Duration::from_secs(2);
        let sent = loop {
            if let Ok(msg) = rx.try_recv() {
                break msg;
            }
            assert!(
                std::time::Instant::now() < send_deadline,
                "timed out waiting for manual approval send"
            );
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(sent, "V水行くね");
    }

    #[test]
    fn kagi_backend_ignores_pre_review_and_never_auto_sends() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let review = Review::new(
            true,
            String::new(),
            "standard".into(),
            "ja".into(),
            true,
            "ko".into(),
            tx,
            None,
        );
        assert_eq!(review.backend(), "auto");
        review.set_backend("kagi");
        assert_eq!(review.backend(), "kagi");

        // Even with auto_send_if_ok=true and clean PreReview (ok: true),
        // Kagi backend must ignore PreReview and never auto-send.
        review.offer_reviewed(
            "안녕",
            "こんにちは",
            "ko",
            Some(PreReview {
                reverse: "안녕".into(),
                ok: true,
                reason: String::new(),
            }),
        );
        assert!(rx.try_recv().is_err());

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let prompt = loop {
            if let Some(p) = review.snapshot() {
                break p;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for Kagi prompt"
            );
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(prompt.error, "err_kagi_api_key_empty");
        assert!(prompt.reverse.is_empty());
        assert!(prompt.reason.is_empty());
        assert!(!prompt.can_send());
        assert!(review.remaining_sec(&prompt.id).is_some());
        assert!(rx.try_recv().is_err());

        review.set_backend("llm");
        assert_eq!(review.backend(), "llm");
        review.set_backend("unknown");
        assert_eq!(review.backend(), "auto");
    }
}
