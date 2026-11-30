use crate::config::ModelEndpointConfig;
use crate::harness::{
    normalize_openai_endpoint_url, read_api_key_file, CurlHttpProbeClient, HarnessError,
    HttpProbeClient,
};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Ephemeral local OpenAI-compatible HTTP bridge used when a CLI harness (such as OpenCode)
/// invokes a `[models.endpoints.*]` model (e.g., `inkling-2-mini` on Tailnet HTTPS).
///
/// Responsibilities:
/// 1. Exposes a local `http://127.0.0.1:<port>/v1` server for OpenCode's `openai-compatible` provider.
/// 2. Forwards requests over HTTPS (including Tailnet CA) using `CurlHttpProbeClient`.
/// 3. Automatically translates OpenAI `tools` + `tool_calls` <-> prompt-based `<tool_call>` blocks
///    when the upstream vLLM/OpenAI server does not have `--enable-auto-tool-choice` enabled.
/// 4. Cleans up the listener thread and temporary XDG config directory on `Drop`.
pub struct OpenCodeEndpointSession {
    pub local_base_url: String,
    pub xdg_config_home: PathBuf,
    pub model_ref: String,
    shutdown: Arc<AtomicBool>,
    addr: SocketAddr,
    worker: Option<JoinHandle<()>>,
}

/// The texts the bridge itself sends to a model that has no native tool calling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeTexts {
    /// `bridge/tool-protocol.md`: how to call tools in plain text.
    pub tool_protocol: String,
    /// `bridge/tool-call-repair.md`: sent when a tool call had no arguments.
    pub tool_call_repair: String,
    /// `bridge/markers.md` (`key: text` lines): the tool listing line, the tool result label
    /// and the markers left where old output was shortened.
    pub markers: String,
}

impl BridgeTexts {
    /// The factory defaults, for callers without a workspace (tests). A dispatch reads the
    /// workspace's files: see [`BridgeTexts::load`].
    pub fn factory() -> Self {
        let default = |path: &str| {
            crate::prompts::template_def(path)
                .map(|d| d.default.to_string())
                .unwrap_or_default()
        };
        Self {
            tool_protocol: default(".prism/prompts/bridge/tool-protocol.md"),
            tool_call_repair: default(".prism/prompts/bridge/tool-call-repair.md"),
            markers: default(".prism/prompts/bridge/markers.md"),
        }
    }

    /// Read both texts from the workspace's files (populating a missing one from its default).
    pub fn load(workspace_root: &std::path::Path) -> Self {
        let data = crate::prompts::Data::new();
        Self {
            tool_protocol: crate::prompts::render(workspace_root, "bridge/tool-protocol", &data),
            tool_call_repair: crate::prompts::render(
                workspace_root,
                "bridge/tool-call-repair",
                &data,
            ),
            markers: crate::prompts::read_file(workspace_root, ".prism/prompts/bridge/markers.md")
                .unwrap_or_default(),
        }
    }

    /// One marker, worded by the workspace's `bridge/markers.md`.
    fn marker(&self, key: &str, pairs: &[(&str, String)]) -> String {
        crate::prompts::phrase_in(&self.markers, key, pairs)
    }
}

impl OpenCodeEndpointSession {
    pub fn start(endpoint_key: &str, endpoint: &ModelEndpointConfig) -> Result<Self, HarnessError> {
        Self::start_with_texts(endpoint_key, endpoint, BridgeTexts::factory())
    }

    /// Start the bridge with the texts it sends to the model (the tool protocol and the
    /// tool-call repair message), as rendered from the workspace's `bridge/` templates.
    pub fn start_with_texts(
        endpoint_key: &str,
        endpoint: &ModelEndpointConfig,
        texts: BridgeTexts,
    ) -> Result<Self, HarnessError> {
        let texts = Arc::new(texts);
        let bearer_token = match endpoint.api_key_file.as_deref() {
            Some(path) if !path.trim().is_empty() => {
                let token = read_api_key_file(path)?;
                if token.is_empty() {
                    None
                } else {
                    Some(token)
                }
            }
            _ => None,
        };

        let listener =
            TcpListener::bind("127.0.0.1:0").map_err(|e| HarnessError::HttpProbeFailed {
                url: "http://127.0.0.1:0".into(),
                reason: format!("failed to bind local endpoint bridge: {e}"),
            })?;
        listener
            .set_nonblocking(true)
            .map_err(|e| HarnessError::HttpProbeFailed {
                url: "http://127.0.0.1:0".into(),
                reason: format!("failed to configure bridge listener: {e}"),
            })?;
        let addr = listener
            .local_addr()
            .map_err(|e| HarnessError::HttpProbeFailed {
                url: "http://127.0.0.1:0".into(),
                reason: format!("failed to read bridge address: {e}"),
            })?;

        let local_base_url = format!("http://{addr}/v1");
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_worker = Arc::clone(&shutdown);
        let ep_clone = endpoint.clone();
        let prompt_tools_mode = Arc::new(AtomicBool::new(false));
        let call_counter = Arc::new(AtomicU64::new(1));

        let worker = thread::spawn(move || {
            let client = CurlHttpProbeClient {
                connect_timeout_secs: 15,
                max_time_secs: 300,
            };
            while !shutdown_worker.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let ep = ep_clone.clone();
                        let tok = bearer_token.clone();
                        let ptm = Arc::clone(&prompt_tools_mode);
                        let ctr = Arc::clone(&call_counter);
                        let cli = client.clone();
                        let txt = Arc::clone(&texts);
                        thread::spawn(move || {
                            let _ = handle_connection(
                                stream,
                                &ep,
                                tok.as_deref(),
                                &cli,
                                &ptm,
                                &ctr,
                                &txt,
                            );
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        });

        // Write an isolated XDG_CONFIG_HOME/opencode/opencode.json pointing at our local bridge
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let xdg_root =
            std::env::temp_dir().join(format!("prism-oc-bridge-{}-{nanos}", std::process::id()));
        let oc_dir = xdg_root.join("opencode");
        std::fs::create_dir_all(&oc_dir).map_err(|source| HarnessError::SkillGenerationIo {
            path: oc_dir.display().to_string(),
            source,
        })?;

        let provider_id = "prism-endpoint";
        let model_id = endpoint.model.trim();
        let model_alias = if endpoint_key.trim().is_empty() {
            model_id
        } else {
            endpoint_key.trim()
        };
        let inputs = if endpoint.vision {
            json!(["text", "image"])
        } else {
            json!(["text"])
        };
        let context_limit = endpoint.context_window.unwrap_or(131_072);
        let output_limit = endpoint.max_output.unwrap_or(16_384);

        let oc_config = json!({
            "$schema": "https://opencode.ai/config.json",
            "autoupdate": false,
            "model": format!("{provider_id}/{model_alias}"),
            "providers": {
                provider_id: {
                    "name": endpoint.display_name.clone().unwrap_or_else(|| format!("PRISM · {model_alias}")),
                    "package": "@opencode/ai/providers/openai-compatible",
                    "settings": {
                        "baseURL": local_base_url,
                        "apiKey": "prism-local-bridge"
                    },
                    "models": {
                        model_alias: {
                            "name": endpoint.display_name.clone().unwrap_or_else(|| model_alias.to_string()),
                            "modelID": model_id,
                            "capabilities": {
                                "tools": true,
                                "input": inputs,
                                "output": ["text"],
                                "reasoning": { "supported": endpoint.reasoning }
                            },
                            "limit": {
                                "context": context_limit,
                                "input": context_limit,
                                "output": output_limit
                            }
                        }
                    }
                }
            },
            "permissions": [
                { "action": "*", "resource": "*", "effect": "allow" }
            ]
        });

        let oc_config_path = oc_dir.join("opencode.json");
        std::fs::write(
            &oc_config_path,
            serde_json::to_string_pretty(&oc_config).unwrap_or_default(),
        )
        .map_err(|source| HarnessError::SkillGenerationIo {
            path: oc_config_path.display().to_string(),
            source,
        })?;

        Ok(Self {
            local_base_url,
            xdg_config_home: xdg_root,
            model_ref: format!("{provider_id}/{model_alias}"),
            shutdown,
            addr,
            worker: Some(worker),
        })
    }
}

impl Drop for OpenCodeEndpointSession {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_dir_all(&self.xdg_config_home);
    }
}

fn handle_connection(
    mut stream: TcpStream,
    endpoint: &ModelEndpointConfig,
    bearer_token: Option<&str>,
    client: &CurlHttpProbeClient,
    prompt_tools_mode: &AtomicBool,
    call_counter: &AtomicU64,
    texts: &BridgeTexts,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return write_http_response(
            &mut stream,
            400,
            "application/json",
            r#"{"error":{"message":"malformed HTTP request"}}"#,
        );
    }
    let method = parts[0];
    let path = parts[1];

    let mut content_length: usize = 0;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }

    let body_bytes = if chunked {
        read_chunked_body(&mut reader)?
    } else if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        reader.read_exact(&mut buf)?;
        buf
    } else {
        Vec::new()
    };

    if method == "GET" && path.ends_with("/models") {
        let url = normalize_openai_endpoint_url(&endpoint.base_url, "models");
        match client.get(&url, bearer_token) {
            Ok(resp) => {
                write_http_response(&mut stream, resp.status, "application/json", &resp.body)
            }
            Err(err) => write_http_response(
                &mut stream,
                502,
                "application/json",
                &json!({"error":{"message": err.to_string()}}).to_string(),
            ),
        }
    } else if method == "POST" && path.ends_with("/chat/completions") {
        let body_str = String::from_utf8_lossy(&body_bytes);
        handle_chat_completions(
            &mut stream,
            &body_str,
            endpoint,
            bearer_token,
            client,
            prompt_tools_mode,
            call_counter,
            texts,
        )
    } else {
        write_http_response(
            &mut stream,
            404,
            "application/json",
            r#"{"error":{"message":"unsupported bridge route"}}"#,
        )
    }
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line)? == 0 {
            break;
        }
        let hex = size_line.trim().split(';').next().unwrap_or("0");
        let size = usize::from_str_radix(hex, 16).unwrap_or(0);
        if size == 0 {
            let mut trailer = String::new();
            let _ = reader.read_line(&mut trailer);
            break;
        }
        let mut chunk = vec![0u8; size];
        reader.read_exact(&mut chunk)?;
        out.extend_from_slice(&chunk);
        let mut crlf = [0u8; 2];
        let _ = reader.read_exact(&mut crlf);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn handle_chat_completions(
    stream: &mut TcpStream,
    raw_body: &str,
    endpoint: &ModelEndpointConfig,
    bearer_token: Option<&str>,
    client: &CurlHttpProbeClient,
    prompt_tools_mode: &AtomicBool,
    call_counter: &AtomicU64,
    texts: &BridgeTexts,
) -> std::io::Result<()> {
    let Ok(req_json) = serde_json::from_str::<Value>(raw_body) else {
        return write_http_response(
            stream,
            400,
            "application/json",
            r#"{"error":{"message":"invalid JSON request body"}}"#,
        );
    };

    let wants_stream = req_json
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let has_tools = req_json
        .get("tools")
        .and_then(Value::as_array)
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let chat_url = normalize_openai_endpoint_url(&endpoint.base_url, "chat/completions");

    let mut use_prompt_tools = has_tools && prompt_tools_mode.load(Ordering::SeqCst);

    // If not yet in prompt_tools_mode, try upstream directly (non-streaming so we can inspect 400 cleanly)
    if !use_prompt_tools {
        let mut direct_req = req_json.clone();
        if let Some(obj) = direct_req.as_object_mut() {
            obj.insert("model".into(), Value::String(endpoint.model.clone()));
            obj.insert("stream".into(), Value::Bool(false));
            obj.remove("stream_options");
        }
        let direct_body = direct_req.to_string();
        match client.post_json(&chat_url, bearer_token, &direct_body) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                if wants_stream {
                    return write_sse_from_completion_json(stream, &resp.body);
                }
                return write_http_response(stream, resp.status, "application/json", &resp.body);
            }
            Ok(resp)
                if has_tools
                    && resp.status == 400
                    && (resp.body.contains("enable-auto-tool-choice")
                        || resp.body.contains("tool-call-parser")
                        || resp.body.contains("tool_choice")) =>
            {
                prompt_tools_mode.store(true, Ordering::SeqCst);
                use_prompt_tools = true;
            }
            Ok(resp) => {
                return write_http_response(stream, resp.status, "application/json", &resp.body);
            }
            Err(err) => {
                return write_http_response(
                    stream,
                    502,
                    "application/json",
                    &json!({"error":{"message": err.to_string()}}).to_string(),
                );
            }
        }
    }

    if use_prompt_tools {
        let (mut translated_req, allowed_tools) =
            translate_request_to_prompt_tools_with(&req_json, &endpoint.model, texts);

        for attempt in 0..3 {
            let upstream_body = translated_req.to_string();
            match client.post_json(&chat_url, bearer_token, &upstream_body) {
                Ok(resp) if (200..300).contains(&resp.status) => {
                    let (rewritten, had_malformed_tool_tag) =
                        rewrite_response_with_parsed_tool_calls(
                            &resp.body,
                            &allowed_tools,
                            call_counter,
                        );
                    if had_malformed_tool_tag && attempt < 2 {
                        // Self-correct malformed/empty tool calls inside the bridge so OpenCode
                        // never terminates prematurely on a broken tool tag.
                        let bad_content = serde_json::from_str::<Value>(&resp.body)
                            .ok()
                            .and_then(|v| {
                                v.get("choices")?
                                    .as_array()?
                                    .first()?
                                    .get("message")?
                                    .get("content")?
                                    .as_str()
                                    .map(ToString::to_string)
                            })
                            .unwrap_or_default();
                        if let Some(msgs) = translated_req
                            .get_mut("messages")
                            .and_then(Value::as_array_mut)
                        {
                            msgs.push(json!({"role": "assistant", "content": bad_content}));
                            msgs.push(json!({
                                "role": "user",
                                "content": texts.tool_call_repair.trim_end()
                            }));
                        }
                        continue;
                    }
                    if wants_stream {
                        return write_sse_from_completion_json(stream, &rewritten);
                    }
                    return write_http_response(stream, 200, "application/json", &rewritten);
                }
                Ok(resp) => {
                    return write_http_response(
                        stream,
                        resp.status,
                        "application/json",
                        &resp.body,
                    );
                }
                Err(err) => {
                    return write_http_response(
                        stream,
                        502,
                        "application/json",
                        &json!({"error":{"message": err.to_string()}}).to_string(),
                    );
                }
            }
        }
        write_http_response(
            stream,
            502,
            "application/json",
            r#"{"error":{"message":"exhausted tool-call retries"}}"#,
        )
    } else {
        write_http_response(
            stream,
            500,
            "application/json",
            r#"{"error":{"message":"unexpected bridge state"}}"#,
        )
    }
}

/// Convert an OpenAI Chat Completions request containing `tools` and tool-call history
/// into a plain-text Chat Completions request with `<tool_call>` instructions.
pub fn translate_request_to_prompt_tools(
    req_json: &Value,
    upstream_model: &str,
) -> (Value, HashSet<String>) {
    translate_request_to_prompt_tools_with(req_json, upstream_model, &BridgeTexts::factory())
}

/// [`translate_request_to_prompt_tools`] with the workspace's own bridge texts.
pub fn translate_request_to_prompt_tools_with(
    req_json: &Value,
    upstream_model: &str,
    texts: &BridgeTexts,
) -> (Value, HashSet<String>) {
    let mut allowed_tools = HashSet::new();
    let mut tool_docs = String::new();
    tool_docs.push_str("\n\n");
    tool_docs.push_str(texts.tool_protocol.trim_start_matches('\n'));

    const SKIP_NON_CODING_TOOLS: &[&str] = &[
        "experimental_image_generate",
        "question",
        "subagent",
        "webfetch",
        "websearch",
    ];
    if let Some(tools) = req_json.get("tools").and_then(Value::as_array) {
        for tool in tools {
            let func = tool.get("function").unwrap_or(tool);
            let Some(name) = func.get("name").and_then(Value::as_str) else {
                continue;
            };
            allowed_tools.insert(name.to_string());
            if SKIP_NON_CODING_TOOLS.contains(&name) {
                continue;
            }
            let desc = func
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let short_desc: String = desc.chars().take(180).collect();
            let params = func
                .get("parameters")
                .map(|p| serde_json::to_string(p).unwrap_or_else(|_| "{}".into()))
                .unwrap_or_else(|| "{}".into());
            tool_docs.push_str(&texts.marker(
                "tool_line",
                &[
                    ("name", name.to_string()),
                    ("description", short_desc),
                    ("parameters", params),
                ],
            ));
            tool_docs.push('\n');
        }
    }

    let mut out_messages: Vec<Value> = Vec::new();
    let mut injected_system = false;

    if let Some(messages) = req_json.get("messages").and_then(Value::as_array) {
        for msg in messages {
            let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
            match role {
                "system" | "developer" => {
                    let mut text = extract_text_content(msg.get("content"));
                    if !injected_system {
                        text.push_str(&tool_docs);
                        injected_system = true;
                    }
                    out_messages.push(json!({"role": "system", "content": text}));
                }
                "assistant" => {
                    let mut text = extract_text_content(msg.get("content"));
                    if let Some(tcs) = msg.get("tool_calls").and_then(Value::as_array) {
                        for tc in tcs {
                            let func = tc.get("function").unwrap_or(tc);
                            let name = func.get("name").and_then(Value::as_str).unwrap_or("tool");
                            let args_raw = func
                                .get("arguments")
                                .and_then(Value::as_str)
                                .unwrap_or("{}");
                            let args_val: Value =
                                serde_json::from_str(args_raw).unwrap_or_else(|_| json!({}));
                            if !text.is_empty() && !text.ends_with('\n') {
                                text.push('\n');
                            }
                            let call_json =
                                json!({"name": name, "arguments": args_val}).to_string();
                            text.push_str(&format!(
                                "<|content_invoke_tool_json|>{call_json}<|end_message|>\n"
                            ));
                        }
                    }
                    out_messages.push(json!({"role": "assistant", "content": text}));
                }
                "tool" => {
                    let call_id = msg
                        .get("tool_call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let name = msg.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let content = extract_text_content(msg.get("content"));
                    let formatted = texts.marker(
                        "tool_result",
                        &[
                            ("name", name.to_string()),
                            ("id", call_id.to_string()),
                            ("content", content.to_string()),
                        ],
                    );
                    // Merge adjacent tool results into one user message so user/assistant turns stay clean
                    if let Some(last) = out_messages.last_mut() {
                        if last.get("role").and_then(Value::as_str) == Some("user") {
                            if let Some(prev) = last.get("content").and_then(Value::as_str) {
                                let merged = format!("{prev}\n\n{formatted}");
                                last["content"] = Value::String(merged);
                                continue;
                            }
                        }
                    }
                    out_messages.push(json!({"role": "user", "content": formatted}));
                }
                _ => {
                    // Preserve user multimodal content if array contains image_url; else string
                    if let Some(arr) = msg.get("content").and_then(Value::as_array) {
                        let has_image = arr.iter().any(|item| {
                            item.get("type").and_then(Value::as_str) == Some("image_url")
                        });
                        if has_image {
                            out_messages.push(json!({"role": role, "content": arr}));
                        } else {
                            out_messages.push(json!({
                                "role": role,
                                "content": extract_text_content(msg.get("content"))
                            }));
                        }
                    } else {
                        out_messages.push(json!({
                            "role": role,
                            "content": extract_text_content(msg.get("content"))
                        }));
                    }
                }
            }
        }
    }

    if !injected_system {
        out_messages.insert(0, json!({"role": "system", "content": tool_docs.trim()}));
    }

    compact_stale_history_messages(&mut out_messages, texts);

    let mut out = Map::new();
    out.insert("model".into(), Value::String(upstream_model.to_string()));
    out.insert("messages".into(), Value::Array(out_messages));
    out.insert("stream".into(), Value::Bool(false));
    if let Some(temp) = req_json.get("temperature") {
        out.insert("temperature".into(), temp.clone());
    }
    // Keep local reasoning endpoints fast and bounded under HTTP timeouts
    if let Some(effort) = req_json.get("reasoning_effort") {
        out.insert("reasoning_effort".into(), effort.clone());
    } else {
        out.insert("reasoning_effort".into(), Value::String("low".into()));
    }
    if let Some(max_tok) = req_json
        .get("max_tokens")
        .or_else(|| req_json.get("max_completion_tokens"))
        .and_then(Value::as_u64)
    {
        out.insert(
            "max_tokens".into(),
            Value::Number(max_tok.min(6_144).into()),
        );
    } else {
        out.insert("max_tokens".into(), Value::Number(6_144u64.into()));
    }

    (Value::Object(out), allowed_tools)
}

/// Keep local-endpoint context bounded across long multi-turn coding sessions.
/// Always preserves system messages, the initial user task message, and the most recent
/// `RECENT_KEEP` messages verbatim (with only a high single-message safety cap), while
/// compacting older bloated tool outputs and assistant file-write payloads.
fn compact_stale_history_messages(messages: &mut [Value], texts: &BridgeTexts) {
    const RECENT_KEEP: usize = 20;
    const SINGLE_RECENT_TOOL_MAX_CHARS: usize = 16_000;
    const OLD_USER_MAX_CHARS: usize = 600;
    const OLD_ASSISTANT_MAX_CHARS: usize = 700;

    let total = messages.len();
    let first_user_idx = messages
        .iter()
        .position(|m| m.get("role").and_then(Value::as_str) == Some("user"));
    let recent_start = total.saturating_sub(RECENT_KEEP);

    for (idx, msg) in messages.iter_mut().enumerate() {
        let role = msg
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if role == "system" || Some(idx) == first_user_idx {
            continue;
        }
        let Some(text) = msg.get("content").and_then(Value::as_str) else {
            continue;
        };
        let char_count = text.chars().count();

        if idx >= recent_start {
            // Even in recent messages, cap accidental massive file/log dumps (e.g. node_modules)
            if role == "user" && char_count > SINGLE_RECENT_TOOL_MAX_CHARS {
                let head: String = text.chars().take(10_000).collect();
                let tail: String = text
                    .chars()
                    .skip(char_count.saturating_sub(4_000))
                    .collect();
                msg["content"] = Value::String(texts.marker(
                    "truncated",
                    &[
                        ("head", head),
                        ("chars", char_count.to_string()),
                        ("tail", tail),
                    ],
                ));
            }
            continue;
        }

        if role == "user" && char_count > OLD_USER_MAX_CHARS {
            let head: String = text.chars().take(240).collect();
            let tail: String = text.chars().skip(char_count.saturating_sub(180)).collect();
            msg["content"] = Value::String(texts.marker(
                "compacted_tool",
                &[
                    ("head", head),
                    ("chars", char_count.to_string()),
                    ("tail", tail),
                ],
            ));
        } else if role == "assistant" && char_count > OLD_ASSISTANT_MAX_CHARS {
            let head: String = text.chars().take(360).collect();
            msg["content"] = Value::String(texts.marker(
                "compacted_assistant",
                &[("head", head), ("chars", char_count.to_string())],
            ));
        }
    }
}

fn extract_text_content(content: Option<&Value>) -> String {
    match content {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => {
            let mut parts = Vec::new();
            for item in items {
                if let Some(s) = item.as_str() {
                    parts.push(s.to_string());
                } else if let Some(t) = item.get("text").and_then(Value::as_str) {
                    parts.push(t.to_string());
                }
            }
            parts.join("\n")
        }
        Some(other) => other.to_string(),
    }
}

/// Extract `<tool_call>...</tool_call>` or `<|content_invoke_tool_json|>...<|end_message|>`
/// blocks from model text and return `(remaining_text, tool_calls)`.
pub fn parse_prompt_tool_calls(
    text: &str,
    allowed_tools: &HashSet<String>,
) -> (String, Vec<(String, String)>) {
    let mut calls: Vec<(String, String)> = Vec::new();
    let mut remaining = String::new();
    let mut rest = text;

    let open_tags = ["<tool_call>", "<|content_invoke_tool_json|>"];
    let close_tags = ["</tool_call>", "<|end_message|>", "<|end_invoke_tool|>"];

    while let Some((start_idx, open_tag)) = open_tags
        .iter()
        .filter_map(|tag| rest.find(tag).map(|idx| (idx, *tag)))
        .min_by_key(|(idx, _)| *idx)
    {
        remaining.push_str(&rest[..start_idx]);
        let after_open = &rest[start_idx + open_tag.len()..];
        let next_close = close_tags
            .iter()
            .filter_map(|tag| after_open.find(tag).map(|idx| (idx, *tag)))
            .min_by_key(|(idx, _)| *idx);
        let next_open = open_tags
            .iter()
            .filter_map(|tag| after_open.find(tag))
            .min();

        let (inner, advance_len) = match (next_close, next_open) {
            (Some((c_idx, c_tag)), Some(o_idx)) if c_idx < o_idx => {
                (&after_open[..c_idx], c_idx + c_tag.len())
            }
            (Some((c_idx, c_tag)), None) => (&after_open[..c_idx], c_idx + c_tag.len()),
            (_, Some(o_idx)) => (&after_open[..o_idx], o_idx),
            (None, None) => (after_open, after_open.len()),
        };

        if let Some(parsed) = parse_single_tool_call_json(inner, allowed_tools) {
            calls.push(parsed);
        } else {
            remaining.push_str(&rest[start_idx..start_idx + open_tag.len() + advance_len]);
        }
        rest = &after_open[advance_len..];
    }
    remaining.push_str(rest);

    // Strip any stray special sentinel tokens left in remaining text
    let cleaned = remaining
        .replace("<|end_message|>", "")
        .replace("<|end_invoke_tool|>", "")
        .trim()
        .to_string();

    // Fallback: if no tagged tool calls found, check if the whole trimmed output is a single tool JSON object
    if calls.is_empty() {
        if let Some(parsed) = parse_single_tool_call_json(cleaned.trim(), allowed_tools) {
            calls.push(parsed);
            return (String::new(), calls);
        }
    }

    (cleaned, calls)
}

fn parse_single_tool_call_json(
    raw: &str,
    allowed_tools: &HashSet<String>,
) -> Option<(String, String)> {
    let mut candidate = raw.trim();
    if candidate.starts_with("```") {
        if let Some(first_nl) = candidate.find('\n') {
            candidate = &candidate[first_nl + 1..];
        }
        if let Some(stripped) = candidate.strip_suffix("```") {
            candidate = stripped.trim();
        }
    }
    // Trim any trailing sentinel or stray text after the final closing brace
    if let (Some(first_brace), Some(last_brace)) = (candidate.find('{'), candidate.rfind('}')) {
        if first_brace <= last_brace {
            candidate = &candidate[first_brace..=last_brace];
        }
    }
    let normalized = candidate
        .replace("\":\"args\":", "\",\"args\":")
        .replace("\":\"arguments\":", "\",\"arguments\":")
        .replace("\":\"parameters\":", "\",\"parameters\":");
    let val: Value = serde_json::from_str(&normalized).ok()?;
    let obj = val.as_object()?;
    let name = obj.get("name").and_then(Value::as_str)?.trim();
    if name.is_empty() || (!allowed_tools.is_empty() && !allowed_tools.contains(name)) {
        return None;
    }
    let args_val = obj
        .get("arguments")
        .or_else(|| obj.get("args"))
        .or_else(|| obj.get("parameters"))
        .or_else(|| obj.get("params"))
        .or_else(|| obj.get("input"))
        .cloned()
        .unwrap_or_else(|| {
            let mut flat = Map::new();
            for (k, v) in obj {
                if !matches!(k.as_str(), "name" | "type" | "id") {
                    flat.insert(k.clone(), v.clone());
                }
            }
            Value::Object(flat)
        });
    // Reject empty `{}` payloads for core coding tools that strictly require arguments
    if matches!(
        name,
        "shell" | "write" | "read" | "edit" | "grep" | "glob" | "execute"
    ) && args_val.as_object().map(|m| m.is_empty()).unwrap_or(false)
    {
        return None;
    }
    let args_str = match args_val {
        Value::String(s) => {
            if serde_json::from_str::<Value>(&s).is_ok() {
                s
            } else {
                json!({"raw": s}).to_string()
            }
        }
        other => other.to_string(),
    };
    Some((name.to_string(), args_str))
}

fn rewrite_response_with_parsed_tool_calls(
    raw_resp: &str,
    allowed_tools: &HashSet<String>,
    call_counter: &AtomicU64,
) -> (String, bool) {
    let Ok(mut resp) = serde_json::from_str::<Value>(raw_resp) else {
        return (raw_resp.to_string(), false);
    };

    let content_text = resp
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let (remaining, parsed_calls) = parse_prompt_tool_calls(&content_text, allowed_tools);
    if parsed_calls.is_empty() {
        let had_tag = content_text.contains("<|content_invoke_tool_json|>")
            || content_text.contains("<tool_call>");
        return (resp.to_string(), had_tag);
    }

    let tool_calls_json: Vec<Value> = parsed_calls
        .into_iter()
        .map(|(name, args)| {
            let id_num = call_counter.fetch_add(1, Ordering::SeqCst);
            json!({
                "id": format!("call_prism_{id_num}"),
                "type": "function",
                "function": {
                    "name": name,
                    "arguments": args
                }
            })
        })
        .collect();

    if let Some(choice) = resp
        .get_mut("choices")
        .and_then(Value::as_array_mut)
        .and_then(|c| c.first_mut())
    {
        if let Some(msg) = choice.get_mut("message").and_then(Value::as_object_mut) {
            if remaining.is_empty() {
                msg.insert("content".into(), Value::Null);
            } else {
                msg.insert("content".into(), Value::String(remaining));
            }
            msg.insert("tool_calls".into(), Value::Array(tool_calls_json));
        }
        if let Some(choice_obj) = choice.as_object_mut() {
            choice_obj.insert("finish_reason".into(), Value::String("tool_calls".into()));
        }
    }

    (resp.to_string(), false)
}

fn write_sse_from_completion_json(stream: &mut TcpStream, body: &str) -> std::io::Result<()> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return write_http_response(stream, 200, "application/json", body);
    };

    let id = val
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("chatcmpl-prism");
    let created = val.get("created").and_then(Value::as_u64).unwrap_or(0);
    let model = val
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("inkling-2-mini");
    let choice = val
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first());
    let msg = choice.and_then(|c| c.get("message"));
    let content = msg
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let tool_calls = msg
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array);
    let finish_reason = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .unwrap_or(if tool_calls.is_some() {
            "tool_calls"
        } else {
            "stop"
        });
    let usage = val.get("usage").cloned();

    let mut sse = String::new();
    let mut role_sent = false;

    if !content.is_empty() {
        let chunk = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{
                "index": 0,
                "delta": { "role": "assistant", "content": content },
                "finish_reason": Value::Null
            }]
        });
        sse.push_str(&format!("data: {chunk}\n\n"));
        role_sent = true;
    }

    if let Some(tcs) = tool_calls {
        for (idx, tc) in tcs.iter().enumerate() {
            let tc_id = tc.get("id").and_then(Value::as_str).unwrap_or("call_prism");
            let name = tc
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("tool");
            let args = tc
                .get("function")
                .and_then(|f| f.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or("{}");

            let mut delta_start = Map::new();
            if !role_sent {
                delta_start.insert("role".into(), Value::String("assistant".into()));
                role_sent = true;
            }
            delta_start.insert(
                "tool_calls".into(),
                json!([{
                    "index": idx,
                    "id": tc_id,
                    "type": "function",
                    "function": { "name": name, "arguments": "" }
                }]),
            );
            let chunk1 = json!({
                "id": id,
                "object": "chat.completion.chunk",
                "created": created,
                "model": model,
                "choices": [{
                    "index": 0,
                    "delta": Value::Object(delta_start),
                    "finish_reason": Value::Null
                }]
            });
            sse.push_str(&format!("data: {chunk1}\n\n"));

            let chunk2 = json!({
                "id": id,
                "object": "chat.completion.chunk",
                "created": created,
                "model": model,
                "choices": [{
                    "index": 0,
                    "delta": {
                        "tool_calls": [{
                            "index": idx,
                            "function": { "arguments": args }
                        }]
                    },
                    "finish_reason": Value::Null
                }]
            });
            sse.push_str(&format!("data: {chunk2}\n\n"));
        }
    }

    let mut final_chunk = json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": finish_reason
        }]
    });
    if let Some(u) = usage {
        final_chunk["usage"] = u;
    }
    sse.push_str(&format!("data: {final_chunk}\n\n"));
    sse.push_str("data: [DONE]\n\n");

    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        sse.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(sse.as_bytes())?;
    stream.flush()
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        502 => "Bad Gateway",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_openai_tools_and_parses_tool_call_blocks() {
        let req = json!({
            "model": "inkling-2-mini",
            "stream": true,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "read",
                    "description": "Read a file",
                    "parameters": {
                        "type": "object",
                        "properties": { "filePath": { "type": "string" } },
                        "required": ["filePath"]
                    }
                }
            }],
            "messages": [
                {"role": "system", "content": "You are a coder."},
                {"role": "user", "content": "Read package.json"},
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "read", "arguments": "{\"filePath\":\"package.json\"}"}
                    }]
                },
                {"role": "tool", "tool_call_id": "call_1", "name": "read", "content": "{\"name\":\"demo\"}"}
            ]
        });

        let (translated, allowed) = translate_request_to_prompt_tools(&req, "inkling-2-mini");
        assert!(allowed.contains("read"));
        assert!(translated.get("tools").is_none());
        assert_eq!(translated["stream"], json!(false));
        let msgs = translated["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert!(msgs[0]["content"]
            .as_str()
            .unwrap()
            .contains("<|content_invoke_tool_json|>"));
        assert_eq!(msgs[2]["role"], "assistant");
        assert!(msgs[2]["content"]
            .as_str()
            .unwrap()
            .contains("package.json"));
        assert_eq!(msgs[3]["role"], "user");
        assert!(msgs[3]["content"]
            .as_str()
            .unwrap()
            .contains("[Tool Result"));

        let (rem, calls) = parse_prompt_tool_calls(
            "Let me read that.\n<tool_call>\n{\"name\":\"read\",\"arguments\":{\"filePath\":\"src/main.rs\"}}\n</tool_call>",
            &allowed,
        );
        assert_eq!(rem, "Let me read that.");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "read");
        assert!(calls[0].1.contains("src/main.rs"));

        // Native Inkling Halo-Agent format (including malformed colon separator)
        let mut allowed2 = HashSet::new();
        allowed2.insert("shell".to_string());
        let (rem2, calls2) = parse_prompt_tool_calls(
            "<|content_invoke_tool_json|>{\"name\":\"shell\":\"args\":{\"command\":\"ls -la\"}}<|end_message|>",
            &allowed2,
        );
        assert!(rem2.is_empty());
        assert_eq!(calls2.len(), 1);
        assert_eq!(calls2[0].0, "shell");
        assert!(calls2[0].1.contains("ls -la"));
    }

    #[test]
    fn compacts_stale_tool_outputs_while_preserving_system_task_and_recent_window() {
        let mut msgs = vec![
            json!({"role": "system", "content": "x".repeat(2000)}),
            json!({"role": "user", "content": "Initial task prompt ".repeat(100)}),
        ];
        // Push 15 older assistant+user pairs (30 messages)
        for i in 0..15 {
            msgs.push(
                json!({"role": "assistant", "content": format!("write-{i}-{}", "a".repeat(2000))}),
            );
            msgs.push(json!({"role": "user", "content": format!("[Tool Result {i}]: {}", "b".repeat(5000))}));
        }
        // Push 5 recent pairs (10 messages)
        for i in 15..20 {
            msgs.push(json!({"role": "assistant", "content": format!("recent-a-{i}-{}", "c".repeat(1200))}));
            msgs.push(
                json!({"role": "user", "content": format!("recent-u-{i}-{}", "d".repeat(1200))}),
            );
        }

        compact_stale_history_messages(&mut msgs, &BridgeTexts::factory());

        // System & initial task prompt untouched
        assert_eq!(msgs[0]["content"].as_str().unwrap().len(), 2000);
        assert_eq!(msgs[1]["content"].as_str().unwrap().len(), 2000);
        // Oldest assistant & tool output compacted
        assert!(msgs[2]["content"]
            .as_str()
            .unwrap()
            .contains("earlier assistant payload compacted"));
        assert!(msgs[3]["content"]
            .as_str()
            .unwrap()
            .contains("earlier tool output compacted"));
        // Recent messages preserved verbatim
        let last_idx = msgs.len() - 1;
        assert!(!msgs[last_idx]["content"]
            .as_str()
            .unwrap()
            .contains("compacted"));
        assert!(!msgs[last_idx - 1]["content"]
            .as_str()
            .unwrap()
            .contains("compacted"));
    }
}
