use crate::config::Config;
use eframe::egui;
use rosc::{OscMessage, OscPacket, OscType};
use std::{collections::VecDeque, sync::mpsc::Sender, time::Duration};
use tokio::net::UdpSocket;

fn parts(src: &str, dst: &str) -> VecDeque<String> {
    let a: Vec<_> = src.trim().chars().collect();
    let b: Vec<_> = dst.trim().chars().collect();
    let count = (a.len() + b.len() + 2).div_ceil(143).max(1);
    (0..count)
        .filter_map(|i| {
            let a: String = a[i * a.len() / count..(i + 1) * a.len() / count]
                .iter()
                .collect();
            let b: String = b[i * b.len() / count..(i + 1) * b.len() / count]
                .iter()
                .collect();
            let s = [a.trim(), b.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            (!s.is_empty()).then_some(s)
        })
        .collect()
}
pub struct Chatbox {
    approved: tokio::sync::mpsc::UnboundedSender<String>,
    task: tokio::task::JoinHandle<()>,
}
impl Chatbox {
    pub fn start(rt: &tokio::runtime::Handle, c: &Config) -> Self {
        let (approved, rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            approved,
            task: rt.spawn(chatbox(c.clone(), rx)),
        }
    }
    pub fn approved(&self) -> tokio::sync::mpsc::UnboundedSender<String> {
        self.approved.clone()
    }
}
impl Drop for Chatbox {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn chatbox(c: Config, mut rx: tokio::sync::mpsc::UnboundedReceiver<String>) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return;
    };
    let dest = (c.s("/osc/ip"), c.n("/osc/port", 9000.) as u16);
    let throttle = Duration::from_secs_f64(c.n("/osc/throttle_sec", 1.5).clamp(1.5, 60.));
    let chunk = Duration::from_secs_f64(
        c.n("/osc/chunk_display_sec", 4.)
            .clamp(throttle.as_secs_f64(), 120.),
    );
    while let Some(text) = rx.recv().await {
        let lines = parts("", &text);
        let count = lines.len();
        for (index, line) in lines.into_iter().enumerate() {
            let msg = OscPacket::Message(OscMessage {
                addr: "/chatbox/input".into(),
                args: vec![
                    OscType::String(line),
                    OscType::Bool(true),
                    OscType::Bool(c.b("/osc/notification_sfx")),
                ],
            });
            if let Ok(bytes) = rosc::encoder::encode(&msg) {
                let _ = sock.send_to(&bytes, dest).await;
            }
            tokio::time::sleep(if index + 1 < count { chunk } else { throttle }).await;
        }
    }
}
#[derive(Debug, Clone)]
pub enum Action {
    VoiceVolume(i32),
    VoiceMonitor(String),
    SpeechFilter(bool),
    Nemotron(bool),
    TextOnly(bool),
    #[allow(dead_code)]
    StartSession,
    Interface(&'static str),
    SpeakerContext,
    Translation(bool),
    Hold(bool),
    ToggleTranslation,
    ToggleSubtitles,
    ToggleChatbox,
    ToggleReview,
    ToggleReviewAutoSend,
    SetReviewBackend(String),
    SetReviewWidth(f64),
    ToggleOscStreaming,
    ToggleOscShowSource,
    ScanChatbox,
    ToggleChatboxReader,
    SetChatboxReaderMode(String),
    SetChatboxReaderInterval(f64),
    SetChatboxOcrLang(String),
    ToggleWristAutoHide,
    ToggleWristHand,
    #[allow(dead_code)]
    ResetPanel(crate::vr::Panel),
    ReviewDecision(String, bool),
    Language(String),
    SubtitleLanguage(String),
    Engine(bool, String),
    CaptionDisplay(crate::vr::DisplayChange),
    PlacePanel(crate::vr::Placement),
    Microphone(String),
    Show,
    ToggleSession,
    OpenPage(u8),
    Quit,
    Warning(String),
}
pub async fn listen(
    health: std::sync::Arc<std::sync::atomic::AtomicU8>,
    c: Config,
    tx: Sender<Action>,
    ctx: egui::Context,
) {
    use std::sync::atomic::Ordering::Relaxed;
    let sock =
        match UdpSocket::bind(("127.0.0.1", c.n("/control/osc_listen_port", 9001.) as u16)).await {
            Ok(s) => s,
            Err(e) => {
                health.store(3, Relaxed);
                let _ = tx.send(Action::Warning(format!("OSC: {e}")));
                crate::platform::wake_console(&ctx);
                return;
            }
        };
    health.store(1, Relaxed);
    let enabled = format!("/avatar/parameters/{}", c.s("/control/param_enabled"));
    let lang = format!("/avatar/parameters/{}", c.s("/control/param_lang"));
    let mut buf = [0; 8192];
    while let Ok((n, _)) = sock.recv_from(&mut buf).await {
        let Ok((_, pkt)) = rosc::decoder::decode_udp(&buf[..n]) else {
            continue;
        };
        health.store(2, Relaxed);
        let mut packets = vec![pkt];
        while let Some(packet) = packets.pop() {
            match packet {
                OscPacket::Bundle(b) => packets.extend(b.content.into_iter().rev()),
                OscPacket::Message(m) => {
                    let a = match (m.addr.as_str(), m.args.first()) {
                        (addr, Some(OscType::Bool(v))) if addr == enabled => {
                            Some(Action::Translation(*v))
                        }
                        (addr, Some(OscType::Int(v))) if addr == enabled => {
                            Some(Action::Translation(*v != 0))
                        }
                        (addr, Some(OscType::Float(v))) if addr == enabled && v.is_finite() => {
                            Some(Action::Translation(*v != 0.))
                        }
                        (addr, Some(OscType::Int(i))) if addr == lang && *i >= 0 => {
                            c.data["control"]["languages"]
                                .get(*i as usize)
                                .and_then(|s| s.as_str())
                                .map(|s| Action::Language(s.into()))
                        }
                        _ => None,
                    };
                    if let Some(a) = a {
                        let _ = tx.send(a);
                        crate::platform::wake_console(&ctx);
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_approved_text_is_sent_and_long_text_is_split() {
        let probe = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = Config::default();
        cfg.data["osc"]["ip"] = "127.0.0.1".into();
        cfg.data["osc"]["port"] = probe.local_addr().unwrap().port().into();
        cfg.data["osc"]["throttle_sec"] = 0.1.into();
        cfg.data["osc"]["chunk_display_sec"] = 0.1.into();
        let chat = Chatbox::start(&tokio::runtime::Handle::current(), &cfg);
        let text = "안녕하세요".repeat(60);
        chat.approved().send(text.clone()).unwrap();
        let mut received = String::new();
        for _ in 0..3 {
            let mut bytes = [0; 2048];
            let (n, _) = tokio::time::timeout(Duration::from_secs(3), probe.recv_from(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            let (_, OscPacket::Message(msg)) = rosc::decoder::decode_udp(&bytes[..n]).unwrap()
            else {
                panic!("expected OSC message")
            };
            assert_eq!(msg.addr, "/chatbox/input");
            let OscType::String(line) = &msg.args[0] else {
                panic!("expected text")
            };
            received.push_str(line);
        }
        assert_eq!(received, text);
    }
    #[test]
    fn unicode_pairs_fit() {
        let s = "안녕하세요".repeat(55);
        let d = "日本語".repeat(181);
        let p = parts(&s, &d);
        assert!(p.iter().all(|x| x.chars().count() <= 144));
        assert_eq!(
            p.iter()
                .flat_map(|x| x.split('\n').nth(1))
                .collect::<String>(),
            d
        );
    }
}
