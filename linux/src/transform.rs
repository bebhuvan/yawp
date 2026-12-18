//! On-demand AI text transforms for long-form Pages and History items:
//! - Generic OpenAI-compatible HTTP (BYOK: `OpenRouter`, Gemini, `OpenAI`, Ollama)
//!   driven through `curl` with headers in a `0600` temp file so keys never
//!   appear in `/proc/<pid>/cmdline`.
//! - Local CLI pipes (`stdin` -> `stdout`), such as `gemini`, `opencode`,
//!   `claude`, or `llm`.
//!
//! Never runs on the hot path of live voice typing; zero new Rust dependencies.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// Maximum time an external transform may take before being stopped.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Upper bound on stdout captured from an external transform or HTTP response (16 MiB).
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

/// Upper bound on stderr captured for error reporting (256 KiB).
const MAX_STDERR_BYTES: u64 = 256 * 1024;

/// Counter so concurrent temp config files never collide.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// How AI polishing is executed when the user clicks Polish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransformBackend {
    /// Any OpenAI-compatible `/chat/completions` endpoint (`OpenRouter`, Gemini,
    /// `OpenAI`, Groq, local Ollama/LM Studio).
    OpenAiCompatible {
        base_url: String,
        model: String,
        /// Literal key or `$ENV_VAR` (e.g. `$OPENROUTER_API_KEY`).
        api_key: String,
    },
    /// A local command that reads text on `stdin` and writes edited text to
    /// `stdout`; the prompt instruction is passed in `$YAWP_INSTRUCTION`.
    Cli { command: String },
}

impl Default for TransformBackend {
    fn default() -> Self {
        Self::OpenAiCompatible {
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "google/gemini-2.5-flash".into(),
            api_key: "$OPENROUTER_API_KEY".into(),
        }
    }
}

/// A reusable plain-text editing instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformPreset {
    pub name: String,
    pub instruction: String,
}

/// Writer-focused default presets that preserve the author's voice.
#[must_use]
pub fn default_presets() -> Vec<TransformPreset> {
    vec![
        TransformPreset {
            name: "Clean transcript".into(),
            instruction: "Clean up this spoken transcript: resolve self-corrections, remove \
                          verbal fillers, and fix punctuation. Preserve the author's exact voice, \
                          wording, and ideas. Return only the cleaned text."
                .into(),
        },
        TransformPreset {
            name: "Structure into paragraphs".into(),
            instruction: "Organize this spoken draft into clear paragraphs with concise Markdown \
                          headings where natural. Keep the author's voice and do not add new \
                          ideas. Return only the edited Markdown."
                .into(),
        },
        TransformPreset {
            name: "Line edit (cut 20%)".into(),
            instruction: "Tighten this spoken prose by roughly 20%, cutting repetition and filler \
                          while keeping every argument, example, and the author's voice. Return \
                          only the edited text."
                .into(),
        },
        TransformPreset {
            name: "Extract notes & TODOs".into(),
            instruction: "Extract the concrete ideas, reminders, and action items from this voice \
                          note as concise Markdown bullet points. Return only the bullets."
                .into(),
        },
    ]
}

/// Fetches the live model IDs offered by an OpenAI-compatible provider via
/// `GET <base_url>/models` (works with NVIDIA Build, `OpenRouter`, Gemini,
/// `OpenAI`, Groq, and local Ollama without hardcoding a catalog that goes stale).
///
/// # Errors
/// When the URL is invalid, the key env var is missing, or the request fails.
pub fn list_models(base_url: &str, api_key: &str) -> io::Result<Vec<String>> {
    let endpoint = models_url(base_url)?;
    let local = is_local_http(&endpoint);
    let key = resolve_secret(api_key)?;
    let config = SecretConfig::create(&endpoint, key.as_deref())?;

    let mut cmd = Command::new("curl");
    cmd.args([
        "--silent",
        "--show-error",
        "--fail-with-body",
        "--max-time",
        "20",
        "--connect-timeout",
        "10",
        "--config",
    ])
    .arg(&config.path);
    if !local {
        cmd.args(["--proto", "=https", "--proto-redir", "=https", "--tlsv1.2"]);
    }
    let output = run_with_stdin(&mut cmd, b"", "curl")?;
    parse_models_response(&output)
}

/// Runs `instruction` over `text` using `backend` and returns the edited text.
///
/// # Errors
/// When the backend is misconfigured, the network/CLI call fails, or the
/// response cannot be parsed.
pub fn run(backend: &TransformBackend, instruction: &str, text: &str) -> io::Result<String> {
    if text.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "there is no text to polish",
        ));
    }
    match backend {
        TransformBackend::OpenAiCompatible {
            base_url,
            model,
            api_key,
        } => run_openai(base_url, model, api_key, instruction, text),
        TransformBackend::Cli { command } => run_cli(command, instruction, text),
    }
}

fn run_openai(
    base_url: &str,
    model: &str,
    api_key: &str,
    instruction: &str,
    text: &str,
) -> io::Result<String> {
    let endpoint = completions_url(base_url)?;
    let local = is_local_http(&endpoint);
    let key = resolve_secret(api_key)?;
    if model.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "set a model name in Preferences › Polish",
        ));
    }

    let payload = build_chat_request(model.trim(), instruction, text)?;
    let config = SecretConfig::create(&endpoint, key.as_deref())?;

    let mut cmd = Command::new("curl");
    cmd.args([
        "--silent",
        "--show-error",
        "--fail-with-body",
        "--max-time",
        "60",
        "--connect-timeout",
        "15",
        "--config",
    ])
    .arg(&config.path)
    .args(["--data-binary", "@-"]);
    if !local {
        cmd.args(["--proto", "=https", "--proto-redir", "=https", "--tlsv1.2"]);
    }
    let output = run_with_stdin(&mut cmd, payload.as_bytes(), "curl")?;
    parse_chat_response(&output)
}

fn run_cli(command: &str, instruction: &str, text: &str) -> io::Result<String> {
    if command.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "set a CLI command in Preferences › Polish",
        ));
    }
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(command)
        .env("YAWP_INSTRUCTION", instruction);
    let out = run_with_stdin(&mut cmd, text.as_bytes(), "polish command")?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Err(io::Error::other("polish command returned empty output"));
    }
    Ok(trimmed.to_owned())
}

fn run_with_stdin(cmd: &mut Command, input: &[u8], label: &str) -> io::Result<String> {
    run_with_stdin_timeout(cmd, input, label, TIMEOUT)
}

fn run_with_stdin_timeout(
    cmd: &mut Command,
    input: &[u8],
    label: &str,
    timeout: Duration,
) -> io::Result<String> {
    run_with_stdin_limits(cmd, input, label, timeout, MAX_OUTPUT_BYTES)
}

fn run_with_stdin_limits(
    cmd: &mut Command,
    input: &[u8],
    label: &str,
    timeout: Duration,
    max_output_bytes: u64,
) -> io::Result<String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run {label}: {e}")))?;

    let stdin_pipe = child.stdin.take();
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let payload = input.to_vec();
    let stdin_thread = thread::spawn(move || -> io::Result<()> {
        if let Some(mut pipe) = stdin_pipe {
            pipe.write_all(&payload)?;
        }
        Ok(())
    });
    let stdout_thread = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            pipe.take(max_output_bytes + 1).read_to_end(&mut buf)?;
        }
        Ok(buf)
    });
    let stderr_thread = thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            pipe.take(MAX_STDERR_BYTES).read_to_end(&mut buf)?;
        }
        Ok(buf)
    });

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other(format!(
                "{label} timed out after {} s",
                timeout.as_secs()
            )));
        }
        thread::sleep(Duration::from_millis(10));
    };

    let stdin_res = stdin_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stdin writer panicked")));
    let stdout = stdout_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stdout reader panicked")))?;
    let stderr = stderr_thread
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stderr reader panicked")))?;

    if stdout.len() as u64 > max_output_bytes {
        return Err(io::Error::other(format!("{label} output exceeded limit")));
    }
    if !status.success() {
        let err = String::from_utf8_lossy(&stderr);
        let body = String::from_utf8_lossy(&stdout);
        let detail = if err.trim().is_empty() {
            body.trim()
        } else {
            err.trim()
        };
        return Err(io::Error::other(format!("{label} failed: {detail}")));
    }
    if let Err(e) = stdin_res
        && e.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(e);
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// Temporary `0600` curl config file so API keys never appear in `/proc/cmdline`.
struct SecretConfig {
    path: PathBuf,
}

impl SecretConfig {
    fn create(url: &str, api_key: Option<&str>) -> io::Result<Self> {
        use std::fmt::Write as _;
        let mut cfg = format!("url = \"{}\"\n", escape_curl_cfg(url)?);
        cfg.push_str("header = \"Content-Type: application/json\"\n");
        if let Some(key) = api_key {
            let escaped = escape_curl_cfg(key)?;
            let _ = writeln!(cfg, "header = \"Authorization: Bearer {escaped}\"");
        }
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nonce = {
            use std::collections::hash_map::RandomState;
            use std::hash::{BuildHasher, Hasher};
            RandomState::new().build_hasher().finish()
        };
        let dir = crate::paths::runtime_dir()
            .ok()
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(env::temp_dir);
        let path = dir.join(format!(
            "yawp-curl-{}-{id}-{nonce:016x}.cfg",
            std::process::id()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let secret = Self { path };
        file.write_all(cfg.as_bytes())?;
        Ok(secret)
    }
}

impl Drop for SecretConfig {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn escape_curl_cfg(value: &str) -> io::Result<String> {
    if value.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "value must not contain control characters",
        ));
    }
    Ok(value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn models_url(base: &str) -> io::Result<String> {
    let trimmed = base
        .trim()
        .trim_end_matches('/')
        .trim_end_matches("/chat/completions")
        .trim_end_matches("/models");
    let url = format!("{trimmed}/models");
    validate_endpoint(&url)?;
    Ok(url)
}

fn parse_models_response(raw: &str) -> io::Result<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad JSON reply: {e}")))?;
    let mut ids: Vec<String> = value
        .pointer("/data")
        .and_then(serde_json::Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(|item| item.get("id").and_then(serde_json::Value::as_str))
                .map(str::to_owned)
                .collect()
        });
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(io::Error::other("provider returned no models"));
    }
    Ok(ids)
}

fn completions_url(base: &str) -> io::Result<String> {
    let trimmed = base.trim().trim_end_matches('/');
    let url = if trimmed.ends_with("/chat/completions") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}/chat/completions")
    };
    validate_endpoint(&url)?;
    Ok(url)
}

fn validate_endpoint(url: &str) -> io::Result<()> {
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "base URL must not contain whitespace or control characters",
        ));
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "base URL must include a host",
            ));
        }
        return Ok(());
    }
    if is_local_http(url) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "base URL must use https:// (or http://localhost for local models)",
    ))
}

fn is_local_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(after) = authority.strip_prefix("[::1]") {
        return after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port);
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if !matches!(host, "localhost" | "127.0.0.1") {
        return false;
    }
    port.is_none_or(is_valid_port)
}

fn is_valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

fn resolve_secret(raw: &str) -> io::Result<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let resolved = if let Some(var) = trimmed.strip_prefix('$') {
        let value = env::var(var).map_err(|_| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("environment variable {var} is not set"),
            )
        })?;
        let value = value.trim();
        if value.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("environment variable {var} is empty"),
            ));
        }
        value.to_owned()
    } else {
        trimmed.to_owned()
    };
    if resolved.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "API key must not contain control characters",
        ));
    }
    Ok(Some(resolved))
}

fn build_chat_request(model: &str, instruction: &str, text: &str) -> io::Result<String> {
    let body = serde_json::json!({
        "model": model,
        "messages": [
            { "role": "system", "content": instruction },
            { "role": "user", "content": text }
        ]
    });
    serde_json::to_string(&body).map_err(io::Error::other)
}

fn parse_chat_response(raw: &str) -> io::Result<String> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad JSON reply: {e}")))?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| io::Error::other("model reply had no text content"))?;
    Ok(content.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_https_except_localhost() {
        assert_eq!(
            completions_url("https://openrouter.ai/api/v1")
                .ok()
                .as_deref(),
            Some("https://openrouter.ai/api/v1/chat/completions")
        );
        assert_eq!(
            completions_url("http://localhost:11434/v1").ok().as_deref(),
            Some("http://localhost:11434/v1/chat/completions")
        );
        assert!(completions_url("http://example.com/v1").is_err());
    }

    #[test]
    fn builds_and_parses_openai_chat_payloads() -> io::Result<()> {
        let req = build_chat_request("gemini-2.5-flash", "Clean up", "um hello")?;
        let parsed: serde_json::Value = serde_json::from_str(&req).map_err(io::Error::other)?;
        assert_eq!(parsed["model"], "gemini-2.5-flash");
        assert_eq!(parsed["messages"][0]["role"], "system");
        assert_eq!(parsed["messages"][1]["content"], "um hello");

        let reply = r#"{"choices":[{"message":{"content":"  Hello.  "}}]}"#;
        assert_eq!(parse_chat_response(reply)?, "Hello.");
        assert!(parse_chat_response(r#"{"choices":[]}"#).is_err());
        Ok(())
    }

    #[test]
    fn cli_backend_pipes_stdin_to_stdout_with_instruction_env() -> io::Result<()> {
        let backend = TransformBackend::Cli {
            command: "tr a-z A-Z".into(),
        };
        let out = run(&backend, "uppercase", "hello world")?;
        assert_eq!(out, "HELLO WORLD");
        Ok(())
    }

    #[test]
    fn derives_models_url_and_parses_live_catalog() -> io::Result<()> {
        assert_eq!(
            models_url("https://integrate.api.nvidia.com/v1")?,
            "https://integrate.api.nvidia.com/v1/models"
        );
        assert_eq!(
            models_url("https://openrouter.ai/api/v1/chat/completions")?,
            "https://openrouter.ai/api/v1/models"
        );
        let raw = r#"{"data":[{"id":"meta/llama-3.3-70b-instruct"},{"id":"deepseek-ai/deepseek-r1"},{"id":"meta/llama-3.3-70b-instruct"}]}"#;
        assert_eq!(
            parse_models_response(raw)?,
            vec![
                "deepseek-ai/deepseek-r1".to_owned(),
                "meta/llama-3.3-70b-instruct".to_owned(),
            ]
        );
        assert!(parse_models_response(r#"{"data":[]}"#).is_err());
        Ok(())
    }

    #[test]
    fn rejects_local_http_tls_bypass_and_control_char_injections() {
        for ok in [
            "http://localhost:11434/v1",
            "http://localhost/v1",
            "http://127.0.0.1:8080/v1",
            "http://127.0.0.1/v1",
            "http://[::1]:8080/v1",
            "http://[::1]/v1",
        ] {
            assert!(completions_url(ok).is_ok(), "should allow {ok}");
            assert!(models_url(ok).is_ok(), "should allow {ok}");
        }
        for bad in [
            "http://localhost@evil.com/v1",
            "http://localhost:11434@evil.com/v1",
            "http://localhost.evil.com/v1",
            "http://127.0.0.1@evil.com/v1",
            "http://127.0.0.1.evil.com/v1",
            "http://[::1]@evil.com/v1",
            "http://[::1].evil.com/v1",
            "http://localhost:/v1",
            "https://api.example.com/v1\noutput = /tmp/pwn",
            "https://api.example.com/v1\routput = /tmp/pwn",
            "https://api.example.com/v1\0evil",
        ] {
            assert!(completions_url(bad).is_err(), "must reject {bad}");
            assert!(models_url(bad).is_err(), "must reject {bad}");
        }
        assert!(resolve_secret("sk-abc\noutput = /tmp/pwn").is_err());
        assert!(resolve_secret("sk-abc\rfoo").is_err());
        assert!(resolve_secret("sk-abc\0foo").is_err());
        assert!(
            SecretConfig::create("https://api.example.com/v1", Some("sk\noutput = /tmp/pwn"))
                .is_err()
        );
        assert!(
            SecretConfig::create("https://api.example.com/v1\noutput = /tmp/pwn", None).is_err()
        );
    }

    #[test]
    fn large_stdin_over_64kib_completes_and_early_exit_reports_stderr() -> io::Result<()> {
        let large = "hello world ".repeat(12_000); // ~144 KiB (> 64 KiB pipe buffer)
        let out = run(
            &TransformBackend::Cli {
                command: "cat".into(),
            },
            "noop",
            &large,
        )?;
        assert_eq!(out, large.trim());

        let mut fail_cmd = Command::new("sh");
        fail_cmd.args(["-c", "echo 'explicit failure' >&2; exit 2"]);
        let Err(err) = run_with_stdin_timeout(
            &mut fail_cmd,
            large.as_bytes(),
            "test-cmd",
            Duration::from_secs(5),
        ) else {
            return Err(io::Error::other("expected command failure"));
        };
        assert!(
            err.to_string().contains("explicit failure"),
            "expected stderr message, got {err}"
        );

        let mut stall_cmd = Command::new("sh");
        stall_cmd.args(["-c", "sleep 5"]);
        let Err(err) = run_with_stdin_timeout(
            &mut stall_cmd,
            large.as_bytes(),
            "stall-cmd",
            Duration::from_millis(120),
        ) else {
            return Err(io::Error::other("expected timeout"));
        };
        assert!(
            err.to_string().contains("timed out"),
            "expected timeout on blocked >64KiB stdin, got {err}"
        );
        Ok(())
    }

    #[test]
    fn output_over_limit_is_rejected() -> io::Result<()> {
        let mut noisy = Command::new("sh");
        noisy.args(["-c", "printf '%02000d' 0"]);
        let Err(err) =
            run_with_stdin_limits(&mut noisy, b"", "noisy-cmd", Duration::from_secs(5), 1024)
        else {
            return Err(io::Error::other("expected output-limit error"));
        };
        assert!(
            err.to_string().contains("exceeded limit"),
            "expected limit error, got {err}"
        );
        Ok(())
    }
}
