use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

pub const ENGINES: [&str; 4] = ["gemini", "qwen", "openai", "soniox"];
/// Selectable Gemini translation models, newest (the default) first.
pub const GEMINI_MODELS: [(&str, &str); 2] = [
    ("gemini-4-live-translate", "4 Live Translate"),
    ("gemini-3.5-live-translate-preview", "3.5 Live Translate"),
];
pub const KAGI_MODELS: [&str; 3] = ["basic", "standard", "best"];
pub const LLM_PROVIDERS: [&str; 3] = crate::llm::PROVIDERS;
pub const LLM_STYLES: [&str; 4] = crate::llm::STYLES;
pub const CHATBOX_READER_MODES: [&str; 3] = ["vision", "yolox_ocr", "ocr"];
pub const REVIEW_BACKENDS: [&str; 3] = ["auto", "llm", "kagi"];

#[derive(Clone)]
pub struct Config {
    pub data: Value,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            data: serde_yaml_ng::from_str(include_str!("../config.example.yaml"))
                .expect("bundled defaults"),
        }
    }
}
fn merge(base: &mut Value, patch: Value) {
    if let (Some(a), Value::Object(b)) = (base.as_object_mut(), &patch) {
        for (key, value) in b {
            merge(a.entry(key).or_insert(Value::Null), value.clone());
        }
    } else {
        *base = patch;
    }
}
impl Config {
    pub fn voice_volume(&self) -> i32 {
        (self.n("/outbound/tts_gain", 1.).clamp(0., 2.) * 100.).round() as i32
    }
    pub fn nemotron_path(inbound: bool) -> &'static str {
        if inbound {
            "/inbound/nemotron_reuse"
        } else {
            "/outbound/nemotron_reuse"
        }
    }
    pub fn speech_filter_path(inbound: bool) -> &'static str {
        if inbound {
            "/inbound/speech_filter"
        } else {
            "/outbound/speech_filter"
        }
    }
    pub fn load(path: &Path) -> Result<Self> {
        let mut cfg = Self::default();
        let current = cfg.data["config_version"].clone();
        let contents = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(cfg),
            Err(e) => return Err(e.into()),
        };
        let saved: Value = serde_yaml_ng::from_str(&contents).map_err(|e| {
            let line = e.location().map(|l| l.line()).unwrap_or(1);
            anyhow::anyhow!("Invalid YAML (line {line})")
        })?;
        if !saved.is_object() {
            bail!("Expected a YAML mapping");
        }
        let version = saved["config_version"].as_u64().unwrap_or(0);
        for key in cfg.data.as_object().unwrap().keys() {
            if cfg.data[key].is_object() && saved.get(key).is_some_and(|v| !v.is_object()) {
                bail!("Invalid settings section: {key}");
            }
        }
        merge(&mut cfg.data, saved.clone());
        let mode = cfg.s("/app/mode").to_owned();
        if mode == "vrc_text" {
            cfg.data["app"]["mode"] = "vrchat".into();
            cfg.data["outbound"]["text_only"] = true.into();
        } else if mode != "vrchat" {
            let merged = cfg.clone();
            cfg.profile(&mode);
            merge(&mut cfg.data, saved);
            if !cfg.data["app"]["profiles"][&mode].is_object() {
                cfg = merged;
            }
        }
        if cfg.s("/soniox/model") == "stt-rt-v5" {
            cfg.data["soniox"]["model"] = "stt-rt-v6".into();
        }
        // Settings saved before 2.2 always carry the old default model, so move them
        // to the current one once. Choosing the older model afterwards is kept.
        if version < 1 && cfg.s("/model") == GEMINI_MODELS[1].0 {
            cfg.data["model"] = GEMINI_MODELS[0].0.into();
        }
        cfg.data["config_version"] = current;
        if let Some(lines) = cfg.data["outbound"]["glossary"].as_array() {
            let terms = lines
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            cfg.data["outbound"]["glossary"] = terms.into();
        }
        Ok(cfg)
    }
    pub fn path() -> PathBuf {
        if let Some(path) = env::var_os("VRCLT_CONFIG").filter(|s| !s.is_empty()) {
            return path.into();
        }
        PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
            .join("vrclt/config.yaml")
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(serde_yaml_ng::to_string(&self.data)?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)
            .context("Could not replace configuration")?;
        Ok(())
    }
    pub fn profile(&mut self, mode: &str) {
        let p = self.data["app"]["profiles"][mode].clone();
        if !p.is_object() {
            return;
        }
        self.data["app"]["mode"] = mode.into();
        for (key, section, dest) in [
            ("process", "inbound", "process"),
            ("ui_mode", "ui", "mode"),
            ("voice_output", "outbound", "voice_output"),
            ("chatbox", "outbound", "chatbox"),
            (
                "passthrough_while_translating",
                "outbound",
                "passthrough_while_translating",
            ),
            ("osc_control", "control", "enabled"),
            ("vr_overlay", "overlay", "enabled"),
            ("wrist_ui", "wrist_ui", "enabled"),
        ] {
            if let Some(v) = p.get(key).filter(|v| v.as_str() != Some("")) {
                self.data[section][dest] = v.clone();
            }
        }
        if mode != "vrchat" {
            self.data["outbound"]["text_only"] = false.into();
        }
    }
    pub fn s(&self, path: &str) -> &str {
        self.data
            .pointer(path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
    }
    pub fn b(&self, path: &str) -> bool {
        self.data
            .pointer(path)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    pub fn n(&self, path: &str, default: f64) -> f64 {
        self.data
            .pointer(path)
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }
    pub fn translation_active(&self, inbound: bool) -> bool {
        if inbound {
            self.b("/inbound/enabled") && self.b("/dashboard/subtitles_on")
        } else {
            self.b("/outbound/enabled") && self.b("/dashboard/translation_on")
        }
    }
    pub fn engine(&self, inbound: bool) -> &str {
        let p = self.s("/inbound/provider");
        if inbound && ENGINES.contains(&p) {
            return p;
        }
        let p = self.s("/provider");
        if ENGINES.contains(&p) { p } else { "gemini" }
    }
    pub fn soniox_region(&self) -> &str {
        match self.s("/soniox/region") {
            "eu" => "eu",
            "jp" => "jp",
            "in" => "in",
            _ => "us",
        }
    }
    /// A Soniox host such as `stt-rt` in the region the key belongs to.
    pub fn soniox_host(&self, service: &str) -> String {
        match self.s("/soniox/region") {
            region @ ("eu" | "jp" | "in") => format!("{service}.{region}.soniox.com"),
            _ => format!("{service}.soniox.com"),
        }
    }
    /// The selected Gemini model as shown to the user; an unlisted id is shown as is.
    pub fn gemini_model(&self) -> &str {
        let model = self.s("/model");
        GEMINI_MODELS
            .iter()
            .find(|m| m.0 == model)
            .map_or(model, |m| m.1)
    }
    pub fn use_kagi(&self, inbound: bool) -> bool {
        self.engine(inbound) == "soniox" && self.s("/soniox/translation_backend") == "kagi"
    }
    pub fn use_llm(&self, inbound: bool) -> bool {
        self.engine(inbound) == "soniox" && self.s("/soniox/translation_backend") == "llm"
    }
    pub fn soniox_max_endpoint_delay_ms(&self) -> u64 {
        self.n("/soniox/max_endpoint_delay_ms", 1200.0)
            .clamp(300.0, 3000.0)
            .round() as u64
    }
    pub fn kagi_model(&self) -> &str {
        let model = self.s("/kagi/model");
        if KAGI_MODELS.contains(&model) {
            model
        } else {
            "standard"
        }
    }
    pub fn llm_provider(&self) -> &str {
        let provider = self.s("/llm/provider");
        if LLM_PROVIDERS.contains(&provider) {
            provider
        } else {
            "gemini"
        }
    }
    pub fn llm_style(&self) -> &str {
        let style = self.s("/llm/style");
        if LLM_STYLES.contains(&style) {
            style
        } else {
            "friendly_vrc"
        }
    }
    pub fn llm_model(&self) -> String {
        let model = self.s("/llm/model");
        if model.is_empty() {
            crate::llm::default_model_for(self.llm_provider()).into()
        } else {
            model.into()
        }
    }
    pub fn llm_key(&self) -> String {
        let saved = self.s("/llm/api_key");
        if !saved.is_empty() {
            return saved.into();
        }
        match self.llm_provider() {
            "gemini" => self.key("gemini"),
            "openai" => self.key("openai"),
            _ => env::var("LLM_API_KEY").unwrap_or_default().trim().into(),
        }
    }
    pub fn llm_ready(&self) -> bool {
        let model = self.llm_model();
        if model.is_empty() {
            return false;
        }
        match self.llm_provider() {
            "openai_compatible" => !self.s("/llm/base_url").is_empty(),
            _ => !self.llm_key().is_empty(),
        }
    }
    pub fn chatbox_reader_mode(&self) -> &str {
        match self.s("/chatbox_reader/mode") {
            "yolox_ocr" => "yolox_ocr",
            "ocr" => "ocr",
            _ => "vision",
        }
    }
    pub fn chatbox_reader_interval_sec(&self) -> f64 {
        self.n("/chatbox_reader/interval_sec", 2.0).clamp(1.0, 10.0)
    }
    pub fn chatbox_reader_yolox_confidence(&self) -> f32 {
        self.n("/chatbox_reader/yolox_confidence", 0.75)
            .clamp(0.15, 0.95) as f32
    }
    pub fn chatbox_reader_process(&self) -> &str {
        let custom = self.s("/chatbox_reader/process");
        if !custom.is_empty() {
            return custom;
        }
        let inbound = self.s("/inbound/process");
        if !inbound.is_empty() {
            inbound
        } else {
            "VRChat.exe"
        }
    }
    pub fn review_backend(&self) -> &str {
        let backend = self.s("/review/backend");
        if REVIEW_BACKENDS.contains(&backend) {
            backend
        } else {
            "auto"
        }
    }
    pub fn wrist_auto_hide(&self) -> bool {
        self.data
            .pointer("/wrist_ui/auto_hide")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }
    pub fn wrist_show_angle_deg(&self) -> f32 {
        self.n("/wrist_ui/show_angle_deg", 40.0).clamp(10.0, 80.0) as f32
    }
    pub fn wrist_hide_angle_deg(&self) -> f32 {
        let show = self.wrist_show_angle_deg();
        (self.n("/wrist_ui/hide_angle_deg", 55.0) as f32)
            .clamp(15.0, 89.0)
            .max((show + 2.0).min(89.0))
    }
    pub fn wrist_gaze_angle_deg(&self) -> f32 {
        self.n("/wrist_ui/gaze_angle_deg", 28.0).clamp(10.0, 75.0) as f32
    }
    pub fn wrist_fade_in_ms(&self) -> u64 {
        self.n("/wrist_ui/fade_in_ms", 200.0)
            .clamp(0.0, 2000.0)
            .round() as u64
    }
    pub fn wrist_fade_out_ms(&self) -> u64 {
        self.n("/wrist_ui/fade_out_ms", 160.0)
            .clamp(0.0, 2000.0)
            .round() as u64
    }
    pub fn speaker_ids(&self, engine: &str) -> bool {
        match engine {
            "soniox" => true,
            "qwen" => self
                .s("/qwen/model")
                .to_ascii_lowercase()
                .split_once("qwen")
                .and_then(|(_, m)| m.split_once("-livetranslate"))
                .and_then(|(version, _)| version.split_once('.'))
                .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
                .is_some_and(|version| version >= (3, 8)),
            _ => false,
        }
    }
    pub fn key_path(p: &str) -> String {
        if p == "gemini" {
            "/api_key".into()
        } else {
            format!("/{p}/api_key")
        }
    }
    pub fn key(&self, p: &str) -> String {
        let saved = self.s(&Self::key_path(p));
        if !saved.is_empty() {
            return saved.into();
        }
        env::var(match p {
            "openai" => "OPENAI_API_KEY",
            "soniox" => "SONIOX_API_KEY",
            "qwen" => "DASHSCOPE_API_KEY",
            "kagi" => "KAGI_API_KEY",
            _ => "GEMINI_API_KEY",
        })
        .unwrap_or_default()
        .trim()
        .into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_and_preserves_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.yml");
        fs::write(
            &path,
            "app:\n  mode: discord\nsoniox:\n  model: stt-rt-v5\noutbound:\n  glossary: ['VR=브이알', ' 駅=역 ']\nfuture:\n  values: [1, 2]\n",
        )
        .unwrap();
        let cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.s("/inbound/process"), "Discord.exe");
        assert!(!cfg.b("/outbound/chatbox"));
        assert_eq!(cfg.s("/soniox/model"), "stt-rt-v6");
        assert_eq!(cfg.s("/outbound/glossary"), "VR=브이알\n駅=역");
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().data["future"]["values"][1], 2);
        // The model saved by earlier versions moves to the current one exactly once.
        fs::write(&path, "model: gemini-3.5-live-translate-preview\n").unwrap();
        let mut cfg = Config::load(&path).unwrap();
        assert_eq!(cfg.s("/model"), "gemini-4-live-translate");
        assert_eq!(cfg.gemini_model(), "4 Live Translate");
        cfg.data["model"] = GEMINI_MODELS[1].0.into();
        cfg.save(&path).unwrap();
        assert_eq!(
            Config::load(&path).unwrap().gemini_model(),
            "3.5 Live Translate"
        );
        fs::write(&path, "model: models/custom\n").unwrap();
        assert_eq!(Config::load(&path).unwrap().gemini_model(), "models/custom");
        fs::write(&path, "[").unwrap();
        assert!(Config::load(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[");
    }

    #[test]
    fn llm_config_fallbacks_and_endpoint_clamping() {
        let mut cfg = Config::default();
        assert!(!cfg.use_llm(false));
        assert_eq!(cfg.soniox_max_endpoint_delay_ms(), 1200);
        cfg.data["soniox"]["max_endpoint_delay_ms"] = 100.into();
        assert_eq!(cfg.soniox_max_endpoint_delay_ms(), 300);
        cfg.data["soniox"]["max_endpoint_delay_ms"] = 5000.into();
        assert_eq!(cfg.soniox_max_endpoint_delay_ms(), 3000);

        cfg.data["provider"] = "soniox".into();
        cfg.data["soniox"]["translation_backend"] = "llm".into();
        assert!(cfg.use_llm(false));
        assert!(cfg.use_llm(true));

        cfg.data["api_key"] = "gem-key".into();
        assert_eq!(cfg.llm_provider(), "gemini");
        assert_eq!(cfg.llm_key(), "gem-key");
        assert!(cfg.llm_ready());

        cfg.data["llm"]["provider"] = "openai".into();
        cfg.data["llm"]["model"] = "".into();
        cfg.data["openai"]["api_key"] = "oa-key".into();
        assert_eq!(cfg.llm_model(), "gpt-4.1-nano");
        assert_eq!(cfg.llm_key(), "oa-key");
        assert!(cfg.llm_ready());

        cfg.data["llm"]["provider"] = "openai_compatible".into();
        cfg.data["llm"]["base_url"] = "".into();
        assert!(!cfg.llm_ready());
        cfg.data["llm"]["base_url"] = "http://localhost:11434/v1".into();
        cfg.data["llm"]["model"] = "qwen2.5:7b".into();
        assert!(cfg.llm_ready());
    }

    #[test]
    fn chatbox_reader_config_defaults_and_clamping() {
        let mut cfg = Config::default();
        assert!(!cfg.b("/chatbox_reader/enabled"));
        assert_eq!(cfg.chatbox_reader_mode(), "vision");
        assert_eq!(cfg.chatbox_reader_interval_sec(), 2.0);
        assert!((cfg.chatbox_reader_yolox_confidence() - 0.75).abs() < 1e-6);
        assert_eq!(cfg.chatbox_reader_process(), "VRChat.exe");
        assert_eq!(cfg.s("/hotkeys/chatbox_scan"), "Ctrl+Alt+C");

        cfg.data["chatbox_reader"]["mode"] = "yolox_ocr".into();
        cfg.data["chatbox_reader"]["yolox_confidence"] = 0.05.into();
        assert_eq!(cfg.chatbox_reader_mode(), "yolox_ocr");
        assert!((cfg.chatbox_reader_yolox_confidence() - 0.15).abs() < 1e-6);

        cfg.data["chatbox_reader"]["yolox_confidence"] = 1.5.into();
        assert!((cfg.chatbox_reader_yolox_confidence() - 0.95).abs() < 1e-6);

        cfg.data["chatbox_reader"]["mode"] = "ocr".into();
        cfg.data["chatbox_reader"]["interval_sec"] = 0.2.into();
        assert_eq!(cfg.chatbox_reader_mode(), "ocr");
        assert_eq!(cfg.chatbox_reader_interval_sec(), 1.0);

        cfg.data["chatbox_reader"]["interval_sec"] = 30.0.into();
        assert_eq!(cfg.chatbox_reader_interval_sec(), 10.0);

        cfg.data["chatbox_reader"]["mode"] = "unknown".into();
        assert_eq!(cfg.chatbox_reader_mode(), "vision");

        cfg.data["inbound"]["process"] = "CustomGame.exe".into();
        assert_eq!(cfg.chatbox_reader_process(), "CustomGame.exe");
        cfg.data["chatbox_reader"]["process"] = "VRChatOverride.exe".into();
        assert_eq!(cfg.chatbox_reader_process(), "VRChatOverride.exe");
    }

    #[test]
    fn v5_schema_defaults_clamping_and_legacy_backcompat() {
        let mut cfg = Config::default();
        assert!(!cfg.b("/ui/sidebar_collapsed"));
        assert_eq!(cfg.review_backend(), "auto");
        assert!(cfg.wrist_auto_hide());
        assert!((cfg.wrist_show_angle_deg() - 40.0).abs() < 1e-5);
        assert!((cfg.wrist_hide_angle_deg() - 55.0).abs() < 1e-5);
        assert!((cfg.wrist_gaze_angle_deg() - 28.0).abs() < 1e-5);
        assert_eq!(cfg.wrist_fade_in_ms(), 200);
        assert_eq!(cfg.wrist_fade_out_ms(), 160);
        assert!((cfg.n("/wrist_ui/width_m", 0.0) - 0.14).abs() < 1e-6);
        assert!((cfg.n("/vr_console/width_m", 0.0) - 0.64).abs() < 1e-6);
        assert!((cfg.n("/vr_console/height_m", 0.0) - 0.36).abs() < 1e-6);
        assert!((cfg.n("/vr_console/distance_m", 0.0) - 0.85).abs() < 1e-6);
        assert!((cfg.n("/vr_console/below_m", 0.0) - 0.05).abs() < 1e-6);
        assert!((cfg.n("/vr_console/tilt_deg", 0.0) - (-6.0)).abs() < 1e-6);
        assert!(cfg.data["vr_console"]["transform"].is_null());

        cfg.data["review"]["backend"] = "kagi".into();
        assert_eq!(cfg.review_backend(), "kagi");
        cfg.data["review"]["backend"] = "llm".into();
        assert_eq!(cfg.review_backend(), "llm");
        cfg.data["review"]["backend"] = "invalid".into();
        assert_eq!(cfg.review_backend(), "auto");

        cfg.data["wrist_ui"]["auto_hide"] = false.into();
        assert!(!cfg.wrist_auto_hide());
        cfg.data["wrist_ui"]["show_angle_deg"] = 45.0.into();
        cfg.data["wrist_ui"]["hide_angle_deg"] = 30.0.into();
        assert!(cfg.wrist_hide_angle_deg() >= cfg.wrist_show_angle_deg() + 2.0);
        cfg.data["wrist_ui"]["fade_in_ms"] = 9999.into();
        assert_eq!(cfg.wrist_fade_in_ms(), 2000);

        // Legacy YAML without new keys still loads cleanly with defaults intact.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.yaml");
        fs::write(
            &path,
            "provider: soniox\nui:\n  lang: ko\nwrist_ui:\n  hand: right\n",
        )
        .unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded.s("/wrist_ui/hand"), "right");
        assert!(loaded.wrist_auto_hide());
        assert_eq!(loaded.review_backend(), "auto");
        assert!(!loaded.b("/ui/sidebar_collapsed"));
        assert!((loaded.n("/vr_console/width_m", 0.0) - 0.64).abs() < 1e-6);
    }
}
