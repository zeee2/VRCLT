//! Kagi Translate text backend.
//!
//! Soniox still performs speech recognition and speech synthesis. Kagi only
//! translates finalized text, detects the source language for the review
//! screen, and writes the back-translation shown before a chatbox message is
//! approved.

use anyhow::{Context as _, Result, bail, ensure};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::time::Duration;

const TRANSLATE_URL: &str = "https://translate.kagi.com/api/translate";
const DETECT_URL: &str = "https://translate.kagi.com/api/detect";
const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_TEXT_CHARS: usize = 20_000;

pub const MODELS: [&str; 3] = ["basic", "standard", "best"];

#[derive(Clone)]
pub struct Kagi {
    client: Client,
    key: String,
    model: String,
}

impl Kagi {
    pub fn new(key: &str, model: &str) -> Option<Self> {
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let model = if MODELS.contains(&model) {
            model
        } else {
            "standard"
        };
        let client = Client::builder()
            .timeout(TIMEOUT)
            .user_agent("VRCLT")
            .build()
            .ok()?;
        Some(Self {
            client,
            key: key.into(),
            model: model.into(),
        })
    }

    pub fn translate(
        &self,
        text: &str,
        source: &str,
        target: &str,
        context: &str,
    ) -> Result<String> {
        let text = text.trim();
        ensure!(!text.is_empty(), "No text to translate");
        ensure!(
            text.chars().count() <= MAX_TEXT_CHARS,
            "Kagi input exceeded the 20,000 character limit."
        );
        let source = language(source);
        let target = language(target);
        ensure!(!target.is_empty(), "Select a target language");
        let mut payload = json!({
            "text": text,
            "source_lang": if source.is_empty() { "auto" } else { source.as_str() },
            "target_lang": target,
            "model": self.model,
            "skip_definition": true,
        });
        if !context.trim().is_empty() {
            payload["context"] = context.trim().into();
        }
        let data = self.post(TRANSLATE_URL, &payload)?;
        let translated = data["translation"].as_str().unwrap_or("").trim();
        ensure!(
            !translated.is_empty(),
            "Kagi returned an empty or invalid translation."
        );
        Ok(translated.into())
    }

    pub fn detect_language(&self, text: &str) -> Result<String> {
        let text = text.trim();
        ensure!(!text.is_empty(), "No text to inspect");
        let data = self.post(DETECT_URL, &json!({ "text": text }))?;
        let language = data["iso"].as_str().unwrap_or("").trim();
        ensure!(
            !language.is_empty() && language != "auto" && language != "und",
            "Kagi could not determine the original language."
        );
        Ok(language.into())
    }

    fn post(&self, url: &str, payload: &Value) -> Result<Value> {
        let response = self
            .client
            .post(url)
            .bearer_auth(&self.key)
            .json(payload)
            .send()
            .with_context(|| "Kagi translation request failed or timed out.")?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            bail!("Kagi Translate rejected the API key or access.");
        }
        if !status.is_success() {
            bail!("Kagi translation failed (HTTP {status}).");
        }
        response
            .json::<Value>()
            .context("Kagi returned an invalid response.")
    }
}

fn language(code: &str) -> String {
    let code = code.trim();
    if code.is_empty() {
        return String::new();
    }
    // The settings catalogue uses BCP-47-ish codes (zh-Hans, pt-BR). Kagi
    // accepts those directly; only trim accidental whitespace/case noise.
    code.to_owned()
}

pub fn context(glossary: &str) -> String {
    let terms = glossary
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(a, b)| (a.trim(), b.trim()))
        .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        .take(128)
        .map(|(a, b)| format!("{a} = {b}"))
        .collect::<Vec<_>>();
    if terms.is_empty() {
        String::new()
    } else {
        format!("Use this glossary when translating:\n{}", terms.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glossary_context_is_bounded_and_ignores_invalid_lines() {
        let text = (0..200)
            .map(|i| format!("source{i}=target{i}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\ninvalid\n = empty";
        let context = context(&text);
        assert!(context.starts_with("Use this glossary"));
        assert_eq!(context.matches('=').count(), 128);
    }

    #[test]
    fn empty_key_disables_the_client() {
        assert!(Kagi::new("", "standard").is_none());
        assert!(Kagi::new("   ", "standard").is_none());
    }
}
