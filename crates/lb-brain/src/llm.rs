//! OpenAI-compatible chat client.
//!
//! Works with any endpoint that implements `POST {base}/chat/completions`:
//! the xAI Grok API this deployment ships with (`https://api.x.ai/v1`), a self-hosted vLLM/Ollama
//! gateway, or a local mock during tests. Streaming (SSE) is used when
//! available so the interface can show text as it is produced; the client
//! always returns the complete text plus token accounting.

use lb_json::Json;
use lb_net::client::HttpClient;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct LlmConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub timeout_secs: u64,
    pub max_tokens: u32,
    pub temperature: f32,
    pub stream: bool,
}

impl Default for LlmConfig {
    fn default() -> Self {
        LlmConfig {
            base_url: "https://api.x.ai/v1".to_string(),
            model: "grok-4.7".to_string(),
            api_key: String::new(),
            timeout_secs: 120,
            max_tokens: 1600,
            temperature: 0.2,
            stream: true,
        }
    }
}

impl LlmConfig {
    pub fn from_env() -> LlmConfig {
        let mut cfg = LlmConfig::default();
        if let Ok(v) = std::env::var("LB_LLM_BASE_URL") {
            let v = v.trim().trim_end_matches('/').to_string();
            if !v.is_empty() {
                cfg.base_url = v;
            }
        }
        if let Ok(v) = std::env::var("LB_LLM_MODEL") {
            if !v.trim().is_empty() {
                cfg.model = v.trim().to_string();
            }
        }
        // The key may come from the environment, the project's secrets file or
        // a private build; see `crate::secrets`.
        if let Some(key) = crate::secrets::lookup("LB_LLM_API_KEY")
            .or_else(|| crate::secrets::lookup("XAI_API_KEY"))
        {
            cfg.api_key = key;
        }
        if let Ok(v) = std::env::var("LB_LLM_TIMEOUT_SECS") {
            if let Ok(secs) = v.trim().parse::<u64>() {
                if secs >= 5 {
                    cfg.timeout_secs = secs;
                }
            }
        }
        if let Ok(v) = std::env::var("LB_LLM_MAX_TOKENS") {
            if let Ok(n) = v.trim().parse::<u32>() {
                if n >= 64 {
                    cfg.max_tokens = n;
                }
            }
        }
        if let Ok(v) = std::env::var("LB_LLM_TEMPERATURE") {
            if let Ok(n) = v.trim().parse::<f32>() {
                if (0.0..=1.5).contains(&n) {
                    cfg.temperature = n;
                }
            }
        }
        if let Ok(v) = std::env::var("LB_LLM_STREAM") {
            cfg.stream = !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no");
        }
        cfg
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    pub role: &'static str,
    pub content: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Message {
        Message { role: "system", content: content.into() }
    }

    pub fn user(content: impl Into<String>) -> Message {
        Message { role: "user", content: content.into() }
    }

    pub fn assistant(content: impl Into<String>) -> Message {
        Message { role: "assistant", content: content.into() }
    }
}

#[derive(Clone, Debug)]
pub struct GenOptions {
    pub max_tokens: u32,
    pub temperature: f32,
    pub stream: bool,
}

impl Default for GenOptions {
    fn default() -> Self {
        GenOptions { max_tokens: 1600, temperature: 0.2, stream: true }
    }
}

#[derive(Clone, Debug)]
pub struct Completion {
    pub text: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct LlmError {
    pub message: String,
    /// True when the failure is worth retrying (timeout, 5xx, connection).
    pub retryable: bool,
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LlmError {}

#[derive(Clone)]
pub struct LlmClient {
    pub config: LlmConfig,
    http: HttpClient,
}

impl LlmClient {
    pub fn new(config: LlmConfig) -> LlmClient {
        let http = HttpClient::new(Duration::from_secs(config.timeout_secs));
        LlmClient { config, http }
    }

    pub fn from_env() -> LlmClient {
        LlmClient::new(LlmConfig::from_env())
    }

    pub fn is_configured(&self) -> bool {
        !self.config.api_key.is_empty() || self.config.base_url.starts_with("http://127.0.0.1")
            || self.config.base_url.starts_with("http://localhost")
    }

    pub fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.config.base_url.trim_end_matches('/'))
    }

    /// Run one chat completion. `on_delta` receives streamed text as it arrives.
    pub fn complete(
        &self,
        messages: &[Message],
        options: &GenOptions,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<Completion, LlmError> {
        if messages.is_empty() {
            return Err(LlmError { message: "no messages to send".into(), retryable: false });
        }
        let mut attempt = 0;
        let mut last_error = None;
        while attempt < 2 {
            attempt += 1;
            let result = if options.stream {
                self.stream_once(messages, options, on_delta)
            } else {
                self.blocking_once(messages, options)
            };
            match result {
                Ok(completion) => {
                    if options.stream && completion.text.trim().is_empty() {
                        // Some gateways accept `stream: true` but send a single
                        // non-SSE body; retry without streaming.
                        return self.blocking_once(messages, options);
                    }
                    return Ok(completion);
                }
                Err(err) => {
                    last_error = Some(err.clone());
                    if !err.retryable || attempt >= 2 {
                        return Err(err);
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
        Err(last_error.unwrap_or(LlmError {
            message: "model call failed".into(),
            retryable: false,
        }))
    }

    fn payload(&self, messages: &[Message], options: &GenOptions, stream: bool) -> String {
        let msgs = Json::Arr(
            messages
                .iter()
                .map(|m| Json::obj([("role", Json::from(m.role)), ("content", Json::from(m.content.clone()))]))
                .collect(),
        );
        let mut body = Json::obj([
            ("model", Json::from(self.config.model.clone())),
            ("messages", msgs),
            ("max_tokens", Json::from(options.max_tokens as u64)),
            ("temperature", Json::from(options.temperature as f64)),
            ("stream", Json::from(stream)),
        ]);
        if stream {
            body.set("stream_options", Json::obj([("include_usage", Json::from(true))]));
        }
        body.render()
    }

    fn stream_once(
        &self,
        messages: &[Message],
        options: &GenOptions,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<Completion, LlmError> {
        let payload = self.payload(messages, options, true);
        let mut response = self.post(&payload).map_err(|e| LlmError {
            message: e,
            retryable: true,
        })?;
        if response.status != 200 {
            let body = response.read_all(64 * 1024).unwrap_or_default();
            return Err(LlmError {
                message: format!(
                    "model endpoint returned HTTP {}: {}",
                    response.status,
                    truncate(&String::from_utf8_lossy(&body), 400)
                ),
                retryable: response.status >= 500 || response.status == 429,
            });
        }
        let mut text = String::new();
        let mut prompt_tokens = 0u64;
        let mut completion_tokens = 0u64;
        let mut model = self.config.model.clone();
        let mut saw_data = false;
        loop {
            let line = match response.read_line() {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(err) => {
                    return Err(LlmError {
                        message: format!("stream read failed: {err}"),
                        retryable: true,
                    })
                }
            };
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let data = match line.strip_prefix("data:") {
                Some(d) => d.trim(),
                None => continue,
            };
            if data == "[DONE]" {
                break;
            }
            saw_data = true;
            let Ok(chunk) = Json::parse(data) else { continue };
            if let Some(usage) = chunk.get("usage") {
                prompt_tokens = usage.get_u64("prompt_tokens");
                completion_tokens = usage.get_u64("completion_tokens");
            }
            if let Some(m) = chunk.get("model").and_then(|v| v.as_str()) {
                if !m.is_empty() {
                    model = m.to_string();
                }
            }
            let delta = chunk
                .get_path(&["choices", "0", "delta", "content"])
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !delta.is_empty() {
                text.push_str(delta);
                on_delta(delta);
            }
        }
        if !saw_data {
            return Err(LlmError {
                message: "model endpoint returned an empty stream".into(),
                retryable: true,
            });
        }
        if prompt_tokens == 0 {
            prompt_tokens = estimate_tokens(&messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n"));
        }
        if completion_tokens == 0 {
            completion_tokens = estimate_tokens(&text);
        }
        Ok(Completion { text, prompt_tokens, completion_tokens, model })
    }

    fn blocking_once(
        &self,
        messages: &[Message],
        options: &GenOptions,
    ) -> Result<Completion, LlmError> {
        let payload = self.payload(messages, options, false);
        let mut response = self.post(&payload).map_err(|e| LlmError {
            message: e,
            retryable: true,
        })?;
        let body = response.read_all(8 * 1024 * 1024).map_err(|e| LlmError {
            message: format!("reading model response failed: {e}"),
            retryable: true,
        })?;
        if response.status != 200 {
            return Err(LlmError {
                message: format!(
                    "model endpoint returned HTTP {}: {}",
                    response.status,
                    truncate(&String::from_utf8_lossy(&body), 400)
                ),
                retryable: response.status >= 500 || response.status == 429,
            });
        }
        let value = Json::parse(&String::from_utf8_lossy(&body)).map_err(|e| LlmError {
            message: format!("model response is not JSON: {e}"),
            retryable: false,
        })?;
        let text = value
            .get_path(&["choices", "0", "message", "content"])
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if text.trim().is_empty() {
            return Err(LlmError {
                message: "model returned an empty completion".into(),
                retryable: false,
            });
        }
        let usage = value.get_obj("usage");
        let mut prompt_tokens = usage.get_u64("prompt_tokens");
        let mut completion_tokens = usage.get_u64("completion_tokens");
        if prompt_tokens == 0 {
            prompt_tokens = estimate_tokens(
                &messages
                    .iter()
                    .map(|m| m.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        if completion_tokens == 0 {
            completion_tokens = estimate_tokens(&text);
        }
        let model = value
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or(&self.config.model)
            .to_string();
        Ok(Completion { text, prompt_tokens, completion_tokens, model })
    }

    fn post(&self, payload: &str) -> Result<lb_net::ClientResponse, String> {
        let url = self.endpoint();
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Accept".to_string(), "text/event-stream".to_string()),
        ];
        if !self.config.api_key.is_empty() {
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", self.config.api_key),
            ));
        }
        self.http
            .send("POST", &url, &headers, Some(payload.as_bytes()))
            .map_err(|e| format!("cannot reach the model endpoint at {url}: {e}"))
    }
}

/// Cheap token estimate, used only when the provider does not report usage.
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as f64;
    // Persian text tokenises slightly worse per character than English.
    let persian = text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
    let divisor = if persian { 2.8 } else { 3.8 };
    (chars / divisor).ceil().max(1.0) as u64
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_are_sane() {
        let client = LlmClient::new(LlmConfig::default());
        assert!(client.config.base_url.starts_with("https://"));
        assert!(client.config.max_tokens >= 256);
        assert_eq!(client.endpoint(), "https://api.x.ai/v1/chat/completions");
    }

    #[test]
    fn token_estimates_are_positive_and_ordered() {
        assert!(estimate_tokens("") >= 1);
        let short = estimate_tokens("سلام");
        let long = estimate_tokens("سلام دنیا، این یک متن طولانی‌تر است");
        assert!(long > short);
    }

    #[test]
    fn payload_has_streaming_usage_option() {
        let client = LlmClient::new(LlmConfig::default());
        let payload = client.payload(
            &[Message::system("s"), Message::user("u")],
            &GenOptions { stream: true, ..Default::default() },
            true,
        );
        let value = Json::parse(&payload).unwrap();
        assert!(value.get_bool("stream"));
        assert!(value.get_path(&["stream_options", "include_usage"]).unwrap().as_bool().unwrap());
        assert_eq!(value.get_arr("messages").len(), 2);
    }
}
