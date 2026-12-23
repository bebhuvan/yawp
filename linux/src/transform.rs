//! On-demand AI text transforms for long-form Pages and History items:
//! - Generic OpenAI-compatible HTTP (BYOK: `OpenRouter`, Gemini, `OpenAI`, Ollama)
//!   driven through `curl` with headers in a `0600` temp file so keys never
//!   appear in `/proc/<pid>/cmdline`.
//! - Local CLI pipes (`stdin` -> `stdout`), such as `gemini`, `opencode`,
//!   `claude`, or `llm`.
//!
//! Polish runs when clicked; Auto-clean, when switched on, after each dictation.
//! Zero new Rust dependencies.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// Maximum time an external transform may take before being stopped.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The model a fresh install asks for; also what a retired default becomes.
pub const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash";

/// How long Auto-clean may keep the user waiting before the words are typed as
/// heard. Longer text takes a model longer to write out.
fn auto_clean_timeout(text: &str) -> Duration {
    let per_character = Duration::from_millis(5) * u32::try_from(text.len()).unwrap_or(u32::MAX);
    Duration::from_millis(2500)
        .saturating_add(per_character)
        .min(Duration::from_secs(6))
}

const AUTO_CLEAN_BASE_INSTRUCTION: &str = "You clean up raw speech-to-text transcripts for a voice keyboard. \
     The speaker may use non-US or Indian English accents, proper names, or technical terms \
     that the speech recognizer phonetically mangled into unrelated words. \
     Fix phonetic mishearings using sentence context, restore proper names and technical terms, \
     fix punctuation (including question marks) and capitalization, and remove verbal fillers \
     and mid-sentence false starts. \
     Keep the speaker's exact wording, tone, and meaning. \
     Do not add new ideas, explanations, markdown, or surrounding quotes. \
     Return only the cleaned text.";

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
            model: DEFAULT_MODEL.into(),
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
    let key = resolve_secret(api_key)?;
    let config = SecretConfig::create(&endpoint, key.as_deref())?;

    let mut cmd = curl(&endpoint, &config);
    cmd.args(["--max-time", "20", "--connect-timeout", "10"]);
    let output = run_with_stdin(&mut cmd, b"", "curl")?;
    parse_models_response(&output)
}

/// Builds the Auto-clean system instruction, appending the user's personal
/// vocabulary when non-empty.
#[must_use]
pub fn build_auto_clean_instruction(vocabulary: &[String]) -> String {
    let mut terms: Vec<&str> = Vec::new();
    for raw in vocabulary {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && !terms
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            terms.push(trimmed);
        }
    }
    if terms.is_empty() {
        return AUTO_CLEAN_BASE_INSTRUCTION.to_owned();
    }
    format!(
        "{AUTO_CLEAN_BASE_INSTRUCTION}\n\n\
         Personal vocabulary (prefer these spellings when phonetically close in context):\n{}",
        terms.join(", ")
    )
}

/// Whether `backend` has enough configuration to attempt Auto-clean.
#[must_use]
pub fn can_auto_clean(backend: &TransformBackend) -> bool {
    match backend {
        TransformBackend::OpenAiCompatible {
            base_url,
            model,
            api_key,
        } => {
            let base = base_url.trim();
            let model = model.trim();
            if base.is_empty() || model.is_empty() {
                return false;
            }
            is_local_http(base) || !api_key.trim().is_empty()
        }
        TransformBackend::Cli { command } => !command.trim().is_empty(),
    }
}

/// Runs fast Auto-clean on dictated text, over `connection` when one was opened
/// ahead, disabling hidden reasoning on providers that support it and falling
/// back safely on degenerate replies.
///
/// # Errors
/// When the backend is misconfigured, times out, or fails.
pub fn auto_clean(
    backend: &TransformBackend,
    text: &str,
    vocabulary: &[String],
    connection: Option<Connection>,
) -> io::Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let instruction = build_auto_clean_instruction(vocabulary);
    let timeout = auto_clean_timeout(trimmed);
    let cleaned = match backend {
        TransformBackend::OpenAiCompatible {
            base_url, model, ..
        } => {
            let payload = build_chat_request_with_options(
                model.trim(),
                &instruction,
                trimmed,
                &completions_url(base_url)?,
                Some(0.0),
                true,
            )?;
            let connection = match connection {
                Some(open) => open,
                None => Connection::open(backend)?
                    .ok_or_else(|| io::Error::other("no provider to connect to"))?,
            };
            parse_chat_response(&connection.curl.finish(payload.as_bytes(), timeout)?)?
        }
        TransformBackend::Cli { command } => {
            run_cli_with_timeout(command, &instruction, trimmed, timeout)?
        }
    };
    Ok(accept_auto_clean_output(trimmed, cleaned.trim()))
}

/// Guardrail against replies that are blank, runaway (answering a dictated
/// question, say) or a summary: the words stay as heard.
#[must_use]
fn accept_auto_clean_output(raw: &str, cleaned: &str) -> String {
    // It is typed into whatever has focus, where an escape code or a line break
    // nobody spoke could run something in a terminal.
    let lines = raw.contains('\n');
    let cleaned: String = cleaned
        .chars()
        .map(|c| if c == '\n' && !lines { ' ' } else { c })
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let longest = raw.len().saturating_mul(3).saturating_add(80);
    // Fillers and false starts go, but most of a longer text must remain.
    let shortest = if raw.len() > 80 { raw.len() * 2 / 5 } else { 1 };
    if (shortest..=longest).contains(&cleaned.trim().len()) {
        cleaned
    } else {
        raw.to_owned()
    }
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
        TransformBackend::Cli { command } => {
            run_cli_with_timeout(command, instruction, text, TIMEOUT)
        }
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
    let key = resolve_secret(api_key)?;
    if model.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "set a model name in Preferences › Polish",
        ));
    }

    let payload =
        build_chat_request_with_options(model.trim(), instruction, text, &endpoint, None, false)?;
    let config = SecretConfig::create(&endpoint, key.as_deref())?;
    let max_time = TIMEOUT.as_secs().to_string();

    let mut cmd = curl(&endpoint, &config);
    cmd.args(["--max-time", &max_time, "--connect-timeout", "15"])
        .args(["--data-binary", "@-"]);
    let output = run_with_stdin_timeout(&mut cmd, payload.as_bytes(), "curl", TIMEOUT)?;
    parse_chat_response(&output)
}

fn run_cli_with_timeout(
    command: &str,
    instruction: &str,
    text: &str,
    timeout: Duration,
) -> io::Result<String> {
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
    let out = run_with_stdin_timeout(&mut cmd, text.as_bytes(), "polish command", timeout)?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Err(io::Error::other("polish command returned empty output"));
    }
    Ok(trimmed.to_owned())
}

fn run_with_stdin(cmd: &mut Command, input: &[u8], label: &'static str) -> io::Result<String> {
    run_with_stdin_timeout(cmd, input, label, TIMEOUT)
}

fn run_with_stdin_timeout(
    cmd: &mut Command,
    input: &[u8],
    label: &'static str,
    timeout: Duration,
) -> io::Result<String> {
    run_with_stdin_limits(cmd, input, label, timeout, MAX_OUTPUT_BYTES)
}

fn run_with_stdin_limits(
    cmd: &mut Command,
    input: &[u8],
    label: &'static str,
    timeout: Duration,
    max_output_bytes: u64,
) -> io::Result<String> {
    Running::start(cmd, label, max_output_bytes)?.finish(input, timeout)
}

type Reader = thread::JoinHandle<io::Result<Vec<u8>>>;

/// A started program that has not been given its input yet. Dropping it stops it.
#[derive(Debug)]
struct Running {
    child: Child,
    label: &'static str,
    max_output_bytes: u64,
    /// Taken when the output is collected.
    readers: Option<(Reader, Reader)>,
}

impl Running {
    fn start(cmd: &mut Command, label: &'static str, max_output_bytes: u64) -> io::Result<Self> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("cannot run {label}: {e}")))?;
        let readers = Some((
            read_in_background(child.stdout.take(), max_output_bytes + 1),
            read_in_background(child.stderr.take(), MAX_STDERR_BYTES),
        ));
        Ok(Self {
            child,
            label,
            max_output_bytes,
            readers,
        })
    }

    /// Sends `input`, waits at most `timeout` and returns the program's output.
    fn finish(mut self, input: &[u8], timeout: Duration) -> io::Result<String> {
        let label = self.label;
        let stdin_pipe = self.child.stdin.take();
        let payload = input.to_vec();
        let stdin_thread = thread::spawn(move || -> io::Result<()> {
            if let Some(mut pipe) = stdin_pipe {
                pipe.write_all(&payload)?;
            }
            Ok(())
        });

        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait()? {
                break status;
            }
            if started.elapsed() > timeout {
                return Err(io::Error::other(format!("{label} timed out")));
            }
            thread::sleep(Duration::from_millis(1));
        };

        let stdin_res = stdin_thread
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("stdin writer panicked")));
        let Some((stdout, stderr)) = self.readers.take() else {
            return Err(io::Error::other(format!("{label} was already read")));
        };
        let stdout = stdout
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("stdout reader panicked")))?;
        let stderr = stderr
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("stderr reader panicked")))?;

        if stdout.len() as u64 > self.max_output_bytes {
            return Err(io::Error::other(format!("{label} output exceeded limit")));
        }
        if !status.success() {
            let err = String::from_utf8_lossy(&stderr);
            let body = String::from_utf8_lossy(&stdout);
            // What a clean-up command printed as its answer may be the user's words, so
            // only its error output is repeated; a provider explains itself in the body.
            let detail = match err.trim() {
                "" if label == "curl" => body.trim(),
                "" => "it gave no reason",
                err => err,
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
}

impl Drop for Running {
    fn drop(&mut self) {
        // Already finished in the ordinary case, when both calls do nothing.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_in_background(pipe: Option<impl Read + Send + 'static>, limit: u64) -> Reader {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = pipe {
            pipe.take(limit).read_to_end(&mut buf)?;
        }
        Ok(buf)
    })
}

/// A request opened before its text is known, so the secure connection (a few
/// milliseconds, but sometimes a second) is ready by the time decoding is done.
/// Dropping it closes the connection with nothing sent.
#[derive(Debug)]
pub struct Connection {
    curl: Running,
    /// Read by curl as it starts; removed when the request is over.
    _config: SecretConfig,
}

impl Connection {
    /// Starts connecting to `backend`; `None` for a local command, which has
    /// nothing to connect to.
    ///
    /// # Errors
    /// When the backend is misconfigured or curl cannot be started.
    pub fn open(backend: &TransformBackend) -> io::Result<Option<Self>> {
        let TransformBackend::OpenAiCompatible {
            base_url, api_key, ..
        } = backend
        else {
            return Ok(None);
        };
        let endpoint = completions_url(base_url)?;
        let config = SecretConfig::create(&endpoint, resolve_secret(api_key)?.as_deref())?;
        let mut cmd = curl(&endpoint, &config);
        // Uploading from stdin connects first and reads the body when it comes;
        // `--data-binary @-` would wait for the body before connecting.
        cmd.args(["--request", "POST", "--upload-file", "-"])
            .args(["--header", "Expect:"]);
        Ok(Some(Self {
            curl: Running::start(&mut cmd, "curl", MAX_OUTPUT_BYTES)?,
            _config: config,
        }))
    }
}

/// A quiet curl for `endpoint`, held to HTTPS unless that is this computer.
fn curl(endpoint: &str, config: &SecretConfig) -> Command {
    let mut cmd = Command::new("curl");
    cmd.args(["--silent", "--show-error", "--fail-with-body", "--config"])
        .arg(&config.path);
    if !is_local_http(endpoint) {
        cmd.args(["--proto", "=https", "--proto-redir", "=https", "--tlsv1.2"]);
    }
    cmd
}

/// Temporary `0600` curl config file so API keys never appear in `/proc/cmdline`.
#[derive(Debug)]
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
        let dir = yawp_ctl::runtime_dir()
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

#[cfg(test)]
fn build_chat_request(model: &str, instruction: &str, text: &str) -> io::Result<String> {
    build_chat_request_with_options(model, instruction, text, "", None, false)
}

fn build_chat_request_with_options(
    model: &str,
    instruction: &str,
    text: &str,
    endpoint: &str,
    temperature: Option<f64>,
    disable_reasoning: bool,
) -> io::Result<String> {
    let mut map = serde_json::Map::new();
    map.insert("model".into(), serde_json::Value::String(model.to_owned()));
    if let Some(temp) = temperature
        && let Some(num) = serde_json::Number::from_f64(temp)
    {
        map.insert("temperature".into(), serde_json::Value::Number(num));
    }
    if disable_reasoning {
        let lower = endpoint.to_ascii_lowercase();
        if lower.contains("generativelanguage.googleapis.com") {
            map.insert(
                "reasoning_effort".into(),
                serde_json::Value::String("none".into()),
            );
        } else if lower.contains("openrouter.ai") {
            map.insert("reasoning".into(), serde_json::json!({ "effort": "none" }));
        }
    }
    map.insert(
        "messages".into(),
        serde_json::json!([
            { "role": "system", "content": instruction },
            { "role": "user", "content": text }
        ]),
    );
    serde_json::to_string(&serde_json::Value::Object(map)).map_err(io::Error::other)
}

fn parse_chat_response(raw: &str) -> io::Result<String> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad JSON reply: {e}")))?;
    let finish = value.pointer("/choices/0/finish_reason");
    if finish.and_then(serde_json::Value::as_str) == Some("length") {
        return Err(io::Error::other("the model's reply was cut off"));
    }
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
        let cut = r#"{"choices":[{"finish_reason":"length","message":{"content":"Hel"}}]}"#;
        assert!(parse_chat_response(cut).is_err());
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
    fn auto_clean_prompt_reasoning_flags_and_output_guard() -> io::Result<()> {
        let plain = build_auto_clean_instruction(&[]);
        assert!(!plain.contains("Personal vocabulary"));
        let with_vocab = build_auto_clean_instruction(&[
            " Bhuvan ".into(),
            "Bengaluru".into(),
            "bhuvan".into(),
            String::new(),
        ]);
        assert!(with_vocab.contains("Bhuvan, Bengaluru"));

        let gem: serde_json::Value = serde_json::from_str(&build_chat_request_with_options(
            "gemini-flash-lite-latest",
            "clean",
            "hi",
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            Some(0.0),
            true,
        )?)
        .map_err(io::Error::other)?;
        assert_eq!(gem["reasoning_effort"], "none");

        let or_req: serde_json::Value = serde_json::from_str(&build_chat_request_with_options(
            "deepseek/deepseek-v4.1-flash",
            "clean",
            "hi",
            "https://openrouter.ai/api/v1/chat/completions",
            Some(0.0),
            true,
        )?)
        .map_err(io::Error::other)?;
        assert_eq!(or_req["reasoning"]["effort"], "none");

        let ds: serde_json::Value = serde_json::from_str(&build_chat_request_with_options(
            "deepseek-chat",
            "clean",
            "hi",
            "https://api.deepseek.com/v1/chat/completions",
            Some(0.0),
            true,
        )?)
        .map_err(io::Error::other)?;
        assert!(ds.get("reasoning_effort").is_none());
        assert!(ds.get("reasoning").is_none());

        assert_eq!(accept_auto_clean_output("raw", ""), "raw");
        let long = "every word of this matters ".repeat(20);
        assert_eq!(accept_auto_clean_output(&long, "OK."), long);
        assert_eq!(
            accept_auto_clean_output("ls then", "ls\n\u{1b}[A rm"),
            "ls [A rm"
        );
        assert_eq!(accept_auto_clean_output("a\nb", "A.\nB."), "A.\nB.");
        assert_eq!(accept_auto_clean_output("hi", &"a".repeat(200)), "hi");
        assert_eq!(
            accept_auto_clean_output("hi jaminin", "Hi Gemini."),
            "Hi Gemini."
        );
        Ok(())
    }

    #[test]
    fn auto_clean_waits_longer_for_longer_text_but_never_long() {
        assert_eq!(auto_clean_timeout("").as_millis(), 2500);
        assert_eq!(auto_clean_timeout(&"a".repeat(200)).as_millis(), 3500);
        assert_eq!(auto_clean_timeout(&"a".repeat(9000)).as_secs(), 6);
    }

    #[test]
    fn connects_before_the_text_is_known_and_sends_it_once() -> io::Result<()> {
        use std::{
            io::{BufRead, BufReader},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let backend = TransformBackend::OpenAiCompatible {
            base_url: format!("http://{}/v1", listener.local_addr()?),
            model: "m".into(),
            api_key: String::new(),
        };
        let connection = Connection::open(&backend)?;
        // Accepting here, before any text exists, is what is being tested.
        let (mut stream, _) = listener.accept()?;
        let server = thread::spawn(move || -> io::Result<String> {
            let mut lines = BufReader::new(stream.try_clone()?).lines();
            let mut request = String::new();
            // The body comes in chunks; one of length 0 ends it.
            while let Some(line) = lines.next().transpose()? {
                request.push_str(&line);
                request.push('\n');
                if line == "0" {
                    break;
                }
            }
            let reply = r#"{"choices":[{"message":{"content":"Hello."}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )?;
            Ok(request)
        });
        assert_eq!(auto_clean(&backend, "um hello", &[], connection)?, "Hello.");
        let request = server
            .join()
            .map_err(|_| io::Error::other("server panicked"))??;
        assert!(
            request.starts_with("POST /v1/chat/completions"),
            "{request}"
        );
        assert_eq!(request.matches("um hello").count(), 1, "{request}");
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
