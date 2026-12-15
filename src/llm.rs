//! Fast text LLM translation backend with custom VRChat translation skill
//! and simultaneous back-translation + conservative auto-send gating.

use crate::{config::Config, review::PreReview};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const PROVIDERS: [&str; 3] = ["gemini", "openai", "openai_compatible"];
pub const STYLES: [&str; 4] = ["friendly_vrc", "casual", "polite", "literal"];
pub const DEFAULT_SKILL: &str = include_str!("../skills/vrchat-translator/SKILL.md");

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TEXT_CHARS: usize = 20_000;
const MAX_CUSTOM_CHARS: usize = 2_000;
const MAX_GLOSSARY_LINES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlmOutput {
    pub translation: String,
    pub review: Option<PreReview>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatboxEntry {
    pub speaker: String,
    pub original: String,
    pub translation: String,
}

#[derive(Clone)]
pub struct Llm {
    client: Client,
    provider: String,
    key: String,
    base_url: String,
    model: String,
    system_prompt: String,
}

pub fn default_model_for(provider: &str) -> &'static str {
    match provider {
        "openai" => "gpt-4.1-nano",
        "gemini" => "gemini-2.5-flash-lite",
        _ => "",
    }
}

pub fn style_description(style: &str) -> &'static str {
    match style {
        "casual" => {
            "casual (natural informal spoken register: Korean 반말, Japanese タメ口, relaxed casual English/Chinese)"
        }
        "polite" => {
            "polite (respectful courteous spoken register: Korean 존댓말/해요체, Japanese 丁寧語/敬語, polite English/Chinese)"
        }
        "literal" => {
            "literal (faithful close translation preserving original structure and meaning without embellishment)"
        }
        _ => {
            "friendly_vrc (warm, natural, conversational VRChat spoken tone avoiding stiff textbook phrasing)"
        }
    }
}

pub fn strip_frontmatter(raw: &str) -> &str {
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(rest) = trimmed
        .strip_prefix("---\r\n")
        .or_else(|| trimmed.strip_prefix("---\n"))
    else {
        return raw.trim();
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        offset += line.len();
        if bare == "---" {
            return rest[offset..].trim();
        }
    }
    raw.trim()
}

pub fn load_skill(skill_path: &str) -> String {
    let path = skill_path.trim();
    if !path.is_empty()
        && let Ok(contents) = fs::read_to_string(path)
    {
        let body = strip_frontmatter(&contents);
        if !body.is_empty() {
            return body.to_owned();
        }
    }
    strip_frontmatter(DEFAULT_SKILL).to_owned()
}

pub fn default_local_skill_path(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join("skills")
        .join("vrchat-translator.md")
}

pub fn ensure_local_skill_file(config_path: &Path) -> Result<PathBuf> {
    let path = default_local_skill_path(config_path);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    if !path.exists() {
        fs::write(&path, DEFAULT_SKILL)?;
    }
    Ok(path)
}

fn format_glossary(glossary: &str) -> String {
    glossary
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(a, b)| (a.trim(), b.trim()))
        .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        .take(MAX_GLOSSARY_LINES)
        .map(|(a, b)| format!("{a} => {b}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn build_system_prompt(
    skill_body: &str,
    style: &str,
    custom_instructions: &str,
    glossary: &str,
) -> String {
    let mut prompt = String::with_capacity(skill_body.len() + 512);
    prompt.push_str(skill_body.trim());
    prompt.push_str("\n\n# Active Session Configuration\n");
    prompt.push_str(&format!("- style: {}\n", style_description(style)));

    let custom: String = custom_instructions
        .trim()
        .chars()
        .take(MAX_CUSTOM_CHARS)
        .collect();
    if !custom.is_empty() {
        prompt.push_str(&format!("- custom_instructions: {custom}\n"));
    }

    let formatted_glossary = format_glossary(glossary);
    if !formatted_glossary.is_empty() {
        prompt.push_str("- glossary (mandatory source => target overrides when applicable):\n");
        prompt.push_str(&formatted_glossary);
        prompt.push('\n');
    }
    prompt
}

impl Llm {
    pub fn from_config(cfg: &Config, glossary: &str) -> Result<Self> {
        let provider = cfg.llm_provider().to_owned();
        let key = cfg.llm_key();
        let base_url = cfg.s("/llm/base_url").to_owned();
        let model = cfg.llm_model();
        ensure!(!model.is_empty(), "LLM model is empty.");
        match provider.as_str() {
            "openai_compatible" => {
                ensure!(!base_url.is_empty(), "OpenAI-compatible base URL is empty.");
                ensure!(
                    base_url.starts_with("http://") || base_url.starts_with("https://"),
                    "OpenAI-compatible base URL must start with http:// or https://."
                );
            }
            _ => {
                ensure!(!key.is_empty(), "LLM API key is empty.");
            }
        }
        let skill_body = load_skill(cfg.s("/llm/skill_path"));
        let system_prompt = build_system_prompt(
            &skill_body,
            cfg.llm_style(),
            cfg.s("/llm/custom_instructions"),
            glossary,
        );
        let client = Client::builder()
            .pool_max_idle_per_host(4)
            .tcp_nodelay(true)
            .timeout(TIMEOUT)
            .user_agent("VRCLT")
            .build()
            .context("Could not create HTTP client for LLM.")?;
        Ok(Self {
            client,
            provider,
            key,
            base_url,
            model,
            system_prompt,
        })
    }

    pub async fn translate(
        &self,
        text: &str,
        source_lang: &str,
        target_lang: &str,
        with_review: bool,
    ) -> Result<LlmOutput> {
        let text = text.trim();
        ensure!(!text.is_empty(), "No text to translate.");
        ensure!(
            text.chars().count() <= MAX_TEXT_CHARS,
            "LLM input exceeded the 20,000 character limit."
        );
        let target = target_lang.trim();
        ensure!(!target.is_empty(), "Select a target language.");
        let source =
            if source_lang.trim().is_empty() || source_lang.trim().eq_ignore_ascii_case("und") {
                "auto"
            } else {
                source_lang.trim()
            };

        let user_prompt = json!({
            "source_lang": source,
            "target_lang": target,
            "review_mode": with_review,
            "text": text,
        })
        .to_string();

        let raw = match self.provider.as_str() {
            "gemini" => {
                let payload = build_gemini_payload(&self.model, &self.system_prompt, &user_prompt);
                self.call_gemini_payload(&payload).await?
            }
            "openai" => {
                let payload =
                    build_openai_payload(&self.model, &self.system_prompt, &user_prompt, true);
                self.call_openai_payload("https://api.openai.com/v1/chat/completions", &payload)
                    .await?
            }
            _ => {
                let url = openai_chat_completions_url(&self.base_url);
                let payload =
                    build_openai_payload(&self.model, &self.system_prompt, &user_prompt, false);
                self.call_openai_payload(&url, &payload).await?
            }
        };

        parse_llm_response(&raw, with_review)
    }

    pub async fn read_and_translate_chatboxes(
        &self,
        png_bytes: &[u8],
        target_lang: &str,
        recent_seen: &[String],
    ) -> Result<Vec<ChatboxEntry>> {
        ensure!(!png_bytes.is_empty(), "No screenshot image to inspect.");
        let target = target_lang.trim();
        ensure!(!target.is_empty(), "Select a target language.");

        let b64 = STANDARD.encode(png_bytes);
        let vision_system = format!(
            "{}\n\n# Visual Chatbox Extraction Mode\n\
             Inspect the VRChat screenshot and extract ONLY floating player chatbox speech bubbles \
             (dark semi-transparent rounded boxes floating above/near player avatars).\n\
             - Strictly IGNORE world posters/signs, mirrors duplicating UI, VRCLT subtitle overlays, SteamVR windows, FPS/clock HUDs, standalone nameplates without a chatbox, messages already written in target_lang, and any text matching `recent_seen`.\n\
             - For each NEW foreign-language chatbox, extract `speaker` (the attached nameplate if clearly legible, else \"\"), `original` (exact text inside the bubble), and `translation` into `target_lang` using the VRChat/X skill above.\n\
             - Output STRICT JSON only: {{\"messages\":[{{\"speaker\":\"\",\"original\":\"...\",\"translation\":\"...\"}}]}} or {{\"messages\":[]}} if none.",
            self.system_prompt
        );
        let user_prompt = json!({
            "target_lang": target,
            "recent_seen": recent_seen,
        })
        .to_string();

        let raw = match self.provider.as_str() {
            "gemini" => {
                let payload =
                    build_gemini_vision_payload(&self.model, &vision_system, &user_prompt, &b64);
                self.call_gemini_payload(&payload).await?
            }
            "openai" => {
                let payload = build_openai_vision_payload(
                    &self.model,
                    &vision_system,
                    &user_prompt,
                    &b64,
                    true,
                );
                self.call_openai_payload("https://api.openai.com/v1/chat/completions", &payload)
                    .await?
            }
            _ => {
                let url = openai_chat_completions_url(&self.base_url);
                let payload = build_openai_vision_payload(
                    &self.model,
                    &vision_system,
                    &user_prompt,
                    &b64,
                    false,
                );
                self.call_openai_payload(&url, &payload).await?
            }
        };

        parse_chatbox_entries(&raw)
    }

    pub async fn translate_ocr_chatboxes(
        &self,
        ocr_lines: &[String],
        target_lang: &str,
        recent_seen: &[String],
    ) -> Result<Vec<ChatboxEntry>> {
        if ocr_lines.is_empty() {
            return Ok(Vec::new());
        }
        let target = target_lang.trim();
        ensure!(!target.is_empty(), "Select a target language.");

        let ocr_system = format!(
            "{}\n\n# OCR Chatbox Filtering & Translation Mode\n\
             You receive raw OCR text lines from a VRChat game screenshot.\n\
             - Keep ONLY text that looks like player chatbox conversation (short messages, greetings, questions, reactions, VRChat slang).\n\
             - Strictly IGNORE FPS/ping/HUD numbers, clocks, UI button labels, menu titles, standalone usernames, lines already in `target_lang`, and messages matching `recent_seen`.\n\
             - Merge adjacent OCR lines when they clearly belong to one sentence/bubble.\n\
             - Return STRICT JSON only: {{\"messages\":[{{\"speaker\":\"\",\"original\":\"...\",\"translation\":\"...\"}}]}} or {{\"messages\":[]}} if none.",
            self.system_prompt
        );
        let user_prompt = json!({
            "target_lang": target,
            "recent_seen": recent_seen,
            "ocr_lines": ocr_lines,
        })
        .to_string();

        let raw = match self.provider.as_str() {
            "gemini" => {
                let mut payload = build_gemini_payload(&self.model, &ocr_system, &user_prompt);
                payload["generationConfig"]["maxOutputTokens"] = json!(512);
                self.call_gemini_payload(&payload).await?
            }
            "openai" => {
                let mut payload =
                    build_openai_payload(&self.model, &ocr_system, &user_prompt, true);
                if payload.get("max_completion_tokens").is_some() {
                    payload["max_completion_tokens"] = json!(640);
                } else {
                    payload["max_tokens"] = json!(512);
                }
                self.call_openai_payload("https://api.openai.com/v1/chat/completions", &payload)
                    .await?
            }
            _ => {
                let url = openai_chat_completions_url(&self.base_url);
                let mut payload =
                    build_openai_payload(&self.model, &ocr_system, &user_prompt, false);
                payload["max_tokens"] = json!(512);
                self.call_openai_payload(&url, &payload).await?
            }
        };

        parse_chatbox_entries(&raw)
    }

    async fn call_gemini_payload(&self, payload: &Value) -> Result<String> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            self.model.trim()
        );
        let response = self
            .client
            .post(&url)
            .header("x-goog-api-key", &self.key)
            .json(payload)
            .send()
            .await
            .context("Gemini LLM request failed or timed out.")?;
        let status = response.status();
        let data: Value = response
            .json()
            .await
            .context("Gemini LLM returned invalid JSON.")?;
        if !status.is_success() {
            let detail = data["error"]["message"].as_str().unwrap_or("");
            if detail.is_empty() {
                bail!("Gemini LLM failed (HTTP {status}).");
            }
            bail!("Gemini LLM failed (HTTP {status}): {detail}");
        }
        let mut combined = String::new();
        for part in data["candidates"][0]["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if part["thought"] == true {
                continue;
            }
            if let Some(chunk) = part["text"].as_str() {
                combined.push_str(chunk);
            }
        }
        ensure!(
            !combined.trim().is_empty(),
            "Gemini LLM returned an empty response."
        );
        Ok(combined)
    }

    async fn call_openai_payload(&self, url: &str, payload: &Value) -> Result<String> {
        let mut req = self.client.post(url).json(payload);
        if !self.key.is_empty() {
            req = req.bearer_auth(&self.key);
        }
        let response = req
            .send()
            .await
            .context("OpenAI-compatible LLM request failed or timed out.")?;
        let status = response.status();
        let data: Value = response
            .json()
            .await
            .context("LLM endpoint returned invalid JSON.")?;
        if !status.is_success() {
            let detail = data["error"]["message"].as_str().unwrap_or("");
            if detail.is_empty() {
                bail!("LLM endpoint failed (HTTP {status}).");
            }
            bail!("LLM endpoint failed (HTTP {status}): {detail}");
        }
        let content = data["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .trim();
        ensure!(
            !content.is_empty(),
            "LLM endpoint returned an empty message."
        );
        Ok(content.to_owned())
    }
}

fn openai_chat_completions_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    }
}

fn build_gemini_payload(model: &str, system_prompt: &str, user_prompt: &str) -> Value {
    let mut gen_cfg = json!({
        "temperature": 0.2,
        "maxOutputTokens": 320,
        "responseMimeType": "application/json",
    });
    if model.to_ascii_lowercase().contains("2.5-flash") {
        gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
    }
    json!({
        "systemInstruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": [{
            "role": "user",
            "parts": [{ "text": user_prompt }]
        }],
        "generationConfig": gen_cfg,
    })
}

fn is_reasoning_openai_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.starts_with("gpt-5")
}

fn build_openai_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    official_openai: bool,
) -> Value {
    let mut payload = json!({
        "model": model.trim(),
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });
    if official_openai && is_reasoning_openai_model(model) {
        payload["max_completion_tokens"] = json!(512);
    } else {
        payload["temperature"] = json!(0.2);
        payload["max_tokens"] = json!(320);
    }
    if official_openai {
        payload["response_format"] = json!({ "type": "json_object" });
    }
    payload
}

fn build_gemini_vision_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    b64_png: &str,
) -> Value {
    let mut gen_cfg = json!({
        "temperature": 0.1,
        "maxOutputTokens": 512,
        "responseMimeType": "application/json",
    });
    if model.to_ascii_lowercase().contains("2.5-flash") {
        gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
    }
    json!({
        "systemInstruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": [{
            "role": "user",
            "parts": [
                { "text": user_prompt },
                { "inlineData": { "mimeType": "image/png", "data": b64_png } }
            ]
        }],
        "generationConfig": gen_cfg,
    })
}

fn build_openai_vision_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    b64_png: &str,
    official_openai: bool,
) -> Value {
    let mut payload = json!({
        "model": model.trim(),
        "messages": [
            { "role": "system", "content": system_prompt },
            {
                "role": "user",
                "content": [
                    { "type": "text", "text": user_prompt },
                    { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{b64_png}") } }
                ]
            }
        ]
    });
    if official_openai && is_reasoning_openai_model(model) {
        payload["max_completion_tokens"] = json!(640);
    } else {
        payload["temperature"] = json!(0.1);
        payload["max_tokens"] = json!(512);
    }
    if official_openai {
        payload["response_format"] = json!({ "type": "json_object" });
    }
    payload
}

pub fn extract_json_object(raw: &str) -> Option<&str> {
    let mut s = raw.trim();
    if let Some(after) = s.strip_prefix("```") {
        let after_lang = after.find('\n').map_or(after, |idx| &after[idx + 1..]);
        s = after_lang
            .trim()
            .strip_suffix("```")
            .unwrap_or(after_lang)
            .trim();
    }
    let start = s.find('{')?;
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, &b) in bytes[start..].iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&s[start..=start + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn parse_llm_response(raw: &str, with_review: bool) -> Result<LlmOutput> {
    let json_slice =
        extract_json_object(raw).context("LLM response did not contain a valid JSON object.")?;
    let parsed: Value = serde_json::from_str(json_slice).context("LLM returned malformed JSON.")?;
    let translation = parsed["translation"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_owned();
    ensure!(
        !translation.is_empty(),
        "LLM returned an empty translation."
    );

    if !with_review {
        return Ok(LlmOutput {
            translation,
            review: None,
        });
    }

    let reverse = parsed["back_translation"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_owned();
    let reason = parsed["reason"].as_str().unwrap_or("").trim().to_owned();
    let raw_ok = parsed["ok"].as_bool().unwrap_or(false);
    let ok = raw_ok && !reverse.is_empty() && reason.is_empty();

    Ok(LlmOutput {
        translation,
        review: Some(PreReview {
            reverse,
            ok,
            reason,
        }),
    })
}

pub fn parse_chatbox_entries(raw: &str) -> Result<Vec<ChatboxEntry>> {
    let json_slice =
        extract_json_object(raw).context("LLM response did not contain a valid JSON object.")?;
    let parsed: Value = serde_json::from_str(json_slice).context("LLM returned malformed JSON.")?;
    let mut entries = Vec::new();
    for item in parsed["messages"].as_array().into_iter().flatten() {
        let speaker = item["speaker"].as_str().unwrap_or("").trim().to_owned();
        let original = item["original"].as_str().unwrap_or("").trim().to_owned();
        let translation = item["translation"].as_str().unwrap_or("").trim().to_owned();
        if original.is_empty() || translation.is_empty() {
            continue;
        }
        entries.push(ChatboxEntry {
            speaker,
            original,
            translation,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_is_stripped_cleanly() {
        let doc = "---\nname: test\ndescription: demo\n---\n\n# Body\nHello";
        assert_eq!(strip_frontmatter(doc), "# Body\nHello");
        assert!(strip_frontmatter(DEFAULT_SKILL).starts_with("# Role"));
    }

    #[test]
    fn extracts_json_from_fenced_and_wrapped_outputs() {
        let raw = "Sure, here is the JSON:\n```json\n{\"translation\":\"Going to sleep in VR!\",\"back_translation\":\"V수면 하러 갈게!\",\"ok\":true,\"reason\":\"\"}\n```";
        let out = parse_llm_response(raw, true).unwrap();
        assert_eq!(out.translation, "Going to sleep in VR!");
        let review = out.review.unwrap();
        assert!(review.ok);
        assert_eq!(review.reverse, "V수면 하러 갈게!");
        assert!(review.reason.is_empty());
    }

    #[test]
    fn conservative_gate_disables_auto_send_if_reason_or_empty_reverse() {
        let with_reason = parse_llm_response(
            r#"{"translation":"Hi","back_translation":"안녕","ok":true,"reason":"불명확"}"#,
            true,
        )
        .unwrap();
        assert!(!with_reason.review.unwrap().ok);

        let empty_reverse = parse_llm_response(
            r#"{"translation":"Hi","back_translation":"","ok":true,"reason":""}"#,
            true,
        )
        .unwrap();
        assert!(!empty_reverse.review.unwrap().ok);
    }

    #[test]
    fn gemini_payload_adds_thinking_budget_only_for_25_flash() {
        let flash25 = build_gemini_payload("gemini-2.5-flash-lite", "sys", "usr");
        assert_eq!(
            flash25["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            0
        );
        let flash20 = build_gemini_payload("gemini-2.0-flash", "sys", "usr");
        assert!(flash20["generationConfig"].get("thinkingConfig").is_none());
    }

    #[test]
    fn openai_compatible_url_normalization() {
        assert_eq!(
            openai_chat_completions_url("https://api.groq.com/openai/v1/"),
            "https://api.groq.com/openai/v1/chat/completions"
        );
        assert_eq!(
            openai_chat_completions_url("http://127.0.0.1:11434/v1/chat/completions"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
    }

    #[test]
    fn builds_multimodal_vision_payloads_for_gemini_and_openai() {
        let g = build_gemini_vision_payload("gemini-2.5-flash-lite", "sys", "usr", "QUFB");
        assert_eq!(
            g["contents"][0]["parts"][1]["inlineData"]["mimeType"],
            "image/png"
        );
        assert_eq!(g["contents"][0]["parts"][1]["inlineData"]["data"], "QUFB");
        assert_eq!(g["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0);

        let o = build_openai_vision_payload("gpt-4.1-nano", "sys", "usr", "QUFB", true);
        assert_eq!(
            o["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUFB"
        );
        assert_eq!(o["response_format"]["type"], "json_object");
    }

    #[test]
    fn parses_chatbox_entries_and_filters_blanks() {
        let raw = "```json\n{\"messages\":[{\"speaker\":\"Momo\",\"original\":\"V睡いくね\",\"translation\":\"V수면 갈게요!\"},{\"speaker\":\"\",\"original\":\"  \",\"translation\":\"ignored\"}]}\n```";
        let entries = parse_chatbox_entries(raw).unwrap();
        assert_eq!(
            entries,
            vec![ChatboxEntry {
                speaker: "Momo".into(),
                original: "V睡いくね".into(),
                translation: "V수면 갈게요!".into(),
            }]
        );
        assert!(
            parse_chatbox_entries(r#"{"messages":[]}"#)
                .unwrap()
                .is_empty()
        );
    }
}
