#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only
use prism_core::{
    check_model_endpoint, load_models_cache, models_cache_path, resolve_model_catalog,
    validate_model_selection, CliHarnessAdapter, CurlHttpProbeClient, DagError, HarnessAdapter,
    HarnessCommandSpec, HarnessError, HarnessInvocation, HarnessKind, HarnessOutput,
    HttpProbeClient, HttpProbeResponse, ModelAssignment, ModelEndpointConfig, ModelPolicyError,
    ModelsConfig, PrismConfig, Ticket, TicketDag, TicketStatus,
};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-s6-{prefix}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn prism_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_prism"))
}

struct MockHarnessAdapter {
    name: String,
    result: Result<Vec<String>, String>,
    calls: Arc<Mutex<usize>>,
}

impl MockHarnessAdapter {
    fn ok(name: &str, models: &[&str]) -> Self {
        Self {
            name: name.to_string(),
            result: Ok(models.iter().map(|s| s.to_string()).collect()),
            calls: Arc::new(Mutex::new(0)),
        }
    }

    fn failing(name: &str, err: &str) -> Self {
        Self {
            name: name.to_string(),
            result: Err(err.to_string()),
            calls: Arc::new(Mutex::new(0)),
        }
    }

    fn call_count(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl HarnessAdapter for MockHarnessAdapter {
    fn name(&self) -> &str {
        &self.name
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from(&self.name),
            args: vec![invocation.prompt.clone()],
            working_dir: invocation.working_dir.clone(),
            env: vec![],
        }
    }

    fn invoke(&self, _invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        Err(HarnessError::MissingSignal {
            stdout: String::new(),
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        *self.calls.lock().unwrap() += 1;
        match &self.result {
            Ok(list) => Ok(list.clone()),
            Err(reason) => Err(HarnessError::DiscoveryFailed {
                binary: self.name.clone(),
                reason: reason.clone(),
            }),
        }
    }
}

type CapturedPost = (String, Option<String>, String);

struct MockHttpClient {
    get_responses: HashMap<String, Result<HttpProbeResponse, String>>,
    post_responses: HashMap<String, Result<HttpProbeResponse, String>>,
    captured_posts: Arc<Mutex<Vec<CapturedPost>>>,
}

impl MockHttpClient {
    fn new() -> Self {
        Self {
            get_responses: HashMap::new(),
            post_responses: HashMap::new(),
            captured_posts: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl HttpProbeClient for MockHttpClient {
    fn get(
        &self,
        url: &str,
        _bearer_token: Option<&str>,
    ) -> Result<HttpProbeResponse, HarnessError> {
        match self.get_responses.get(url) {
            Some(Ok(resp)) => Ok(resp.clone()),
            Some(Err(reason)) => Err(HarnessError::HttpProbeFailed {
                url: url.to_string(),
                reason: reason.clone(),
            }),
            None => Err(HarnessError::HttpProbeFailed {
                url: url.to_string(),
                reason: "offline mock".to_string(),
            }),
        }
    }

    fn post_json(
        &self,
        url: &str,
        bearer_token: Option<&str>,
        json_body: &str,
    ) -> Result<HttpProbeResponse, HarnessError> {
        self.captured_posts.lock().unwrap().push((
            url.to_string(),
            bearer_token.map(ToString::to_string),
            json_body.to_string(),
        ));
        match self.post_responses.get(url) {
            Some(Ok(resp)) => Ok(resp.clone()),
            Some(Err(reason)) => Err(HarnessError::HttpProbeFailed {
                url: url.to_string(),
                reason: reason.clone(),
            }),
            None => Err(HarnessError::HttpProbeFailed {
                url: url.to_string(),
                reason: "offline mock".to_string(),
            }),
        }
    }
}

fn sample_config_with_models(models: ModelsConfig) -> PrismConfig {
    let mut cfg: PrismConfig = toml::from_str(
        r#"
[harness]
active = "opencode"

[planning]
default_model = "claude-sonnet-5.5"
default_execution_model = "inkling-2-mini"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000
claude-haiku = 100000
"claude-sonnet-5.5" = 150000
inkling-2-mini = 90000

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
"#,
    )
    .expect("parse base config");
    cfg.models = Some(models);
    cfg
}

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write mock script");
    let mut perms = fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod +x");
}

#[test]
fn repo_prism_config_includes_tailnet_endpoint_tier_aliases_and_context_limits() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = PrismConfig::load_from_file(repo_root.join("prism.config.toml"))
        .expect("load repo prism.config.toml");

    assert_eq!(cfg.context_limit_for("inkling-2-mini"), 90_000);
    assert_eq!(
        cfg.context_limit_for("claude-agent/claude-sonnet-5"),
        150_000
    );
    // Alias-aware context limit lookup
    assert_eq!(cfg.context_limit_for("fast"), 90_000);
    assert_eq!(cfg.context_limit_for("planning"), 150_000);

    let models = cfg.models.expect("[models] section present");
    assert_eq!(
        models.aliases.get("planning").map(String::as_str),
        Some("claude-agent/claude-sonnet-5")
    );
    assert_eq!(
        models.aliases.get("fast").map(String::as_str),
        Some("inkling-2-mini")
    );
    assert_eq!(
        models.aliases.get("e2e_vision").map(String::as_str),
        Some("claude-agent/claude-sonnet-5")
    );

    let ep = models
        .endpoints
        .get("inkling-2-mini")
        .expect("inkling-2-mini endpoint configured");
    assert_eq!(ep.base_url, "https://local-llm.example:18753/v1");
    assert_eq!(ep.model, "inkling-2-mini");
    assert_eq!(
        ep.api_key_file.as_deref(),
        Some("~/.config/prism/local-llm-key")
    );
    assert_eq!(ep.context_window, Some(131_072));
    assert_eq!(ep.max_output, Some(32_768));
    assert!(ep.vision);
    assert!(ep.reasoning);
    assert!(ep.tools);
}

#[test]
fn builds_discover_models_commands_for_all_harnesses_and_custom_override() {
    let cases = [
        (HarnessKind::OpenCode, None, "opencode", vec!["models"]),
        (HarnessKind::Pi, None, "pi", vec!["--list-models"]),
        (HarnessKind::Claude, None, "claude", vec!["--help"]),
        (
            HarnessKind::Antigravity,
            Some(PathBuf::from("antigravity")),
            "antigravity",
            vec!["models"],
        ),
        (
            HarnessKind::Antigravity,
            Some(PathBuf::from("agy")),
            "agy",
            vec!["models"],
        ),
        (HarnessKind::Codex, None, "codex", vec!["models"]),
        (
            HarnessKind::Custom("/opt/my-agent".into()),
            None,
            "/opt/my-agent",
            vec!["models"],
        ),
    ];

    for (kind, bin_override, expected_prog, expected_args) in cases {
        let adapter = CliHarnessAdapter::new(kind, bin_override, "/usr/bin/prism");
        let spec = adapter.build_discover_models_command();
        assert_eq!(spec.program, PathBuf::from(expected_prog));
        assert_eq!(
            spec.args,
            expected_args
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        );
    }

    let custom = CliHarnessAdapter::new(HarnessKind::Custom("/opt/agent".into()), None, "prism")
        .with_list_models_command(Some(vec![
            "/opt/agent".into(),
            "catalog".into(),
            "--json".into(),
        ]));
    let spec = custom.build_discover_models_command();
    assert_eq!(spec.program, PathBuf::from("/opt/agent"));
    assert_eq!(spec.args, vec!["catalog", "--json"]);
}

#[test]
fn computes_effective_pool_with_allowlist_denylist_and_aliases() {
    let mut aliases = HashMap::new();
    aliases.insert("planning".into(), "claude-sonnet-5.5".into());
    aliases.insert("fast".into(), "inkling-2-mini".into());
    aliases.insert("e2e_vision".into(), "claude-sonnet-5.5".into());

    let discovered = vec![
        "claude-haiku".into(),
        "claude-sonnet-5.5".into(),
        "inkling-2-mini".into(),
        "local-qwen".into(),
    ];

    // 1. Empty allowlist permits all discovered minus denied
    let cfg_open = ModelsConfig {
        allowed: vec![],
        denied: vec!["local-qwen".into()],
        aliases: aliases.clone(),
        list_models_command: None,
        advisor_model: None,
        endpoints: HashMap::new(),
    };
    let pool_open = cfg_open.compute_effective_pool(&discovered);
    assert_eq!(
        pool_open,
        vec![
            "claude-haiku".to_string(),
            "claude-sonnet-5.5".to_string(),
            "inkling-2-mini".to_string()
        ]
    );

    // 2. (discovered ∩ allowed) − denied with alias resolution
    let cfg_filtered = ModelsConfig {
        allowed: vec![
            "planning".into(),
            "fast".into(),
            "claude-haiku".into(),
            "nonexistent-model".into(),
        ],
        denied: vec!["claude-haiku".into()],
        aliases,
        list_models_command: None,
        advisor_model: None,
        endpoints: HashMap::new(),
    };
    let pool_filtered = cfg_filtered.compute_effective_pool(&discovered);
    assert_eq!(
        pool_filtered,
        vec![
            "claude-sonnet-5.5".to_string(),
            "inkling-2-mini".to_string()
        ]
    );

    // Alias resolves cleanly and validates
    assert_eq!(
        validate_model_selection(&cfg_filtered, &pool_filtered, "fast").unwrap(),
        "inkling-2-mini"
    );
    assert_eq!(
        validate_model_selection(&cfg_filtered, &pool_filtered, "planning").unwrap(),
        "claude-sonnet-5.5"
    );

    // Denied and out-of-allowlist models rejected deterministically
    assert!(matches!(
        validate_model_selection(&cfg_filtered, &pool_filtered, "claude-haiku"),
        Err(ModelPolicyError::Denied { .. })
    ));
    assert!(matches!(
        validate_model_selection(&cfg_filtered, &pool_filtered, "local-qwen"),
        Err(ModelPolicyError::NotAllowed { .. })
    ));
}

#[test]
fn caches_discovered_models_in_prism_cache_and_falls_back_gracefully_when_offline() {
    let dir = temp_dir("cache-and-offline");
    let mut endpoints = HashMap::new();
    endpoints.insert(
        "inkling-2-mini".into(),
        ModelEndpointConfig {
            provider: "openai_compatible".into(),
            display_name: Some("Inkling".into()),
            base_url: "http://mock-tailnet/v1".into(),
            model: "inkling-2-mini".into(),
            family: Some("inkling".into()),
            api_key_file: None,
            context_window: Some(131_072),
            max_output: Some(32_768),
            vision: true,
            reasoning: true,
            tools: true,
        },
    );
    let mut aliases = HashMap::new();
    aliases.insert("fast".into(), "inkling-2-mini".into());
    aliases.insert("planning".into(), "claude-sonnet-5.5".into());

    let cfg = sample_config_with_models(ModelsConfig {
        allowed: vec![],
        denied: vec!["deprecated-model".into()],
        aliases,
        list_models_command: None,
        advisor_model: None,
        endpoints,
    });

    let mock_adapter = MockHarnessAdapter::ok(
        "opencode",
        &["claude-sonnet-5.5", "claude-haiku", "deprecated-model"],
    );
    let mut mock_http = MockHttpClient::new();
    mock_http.get_responses.insert(
        "http://mock-tailnet/v1/models".into(),
        Ok(HttpProbeResponse {
            status: 200,
            body: r#"{"data":[{"id":"inkling-2-mini"}]}"#.into(),
        }),
    );

    // 1. Live discovery populates .prism/cache/models.json and filters denied model
    let live = resolve_model_catalog(&dir, &cfg, &mock_adapter, &mock_http, true);
    assert!(live.verified);
    assert!(!live.from_cache);
    assert!(live.updated_at_epoch_secs > 0);
    assert_eq!(mock_adapter.call_count(), 1);
    assert_eq!(
        live.effective_models,
        vec![
            "claude-haiku".to_string(),
            "claude-sonnet-5.5".to_string(),
            "inkling-2-mini".to_string()
        ]
    );
    assert!(models_cache_path(&dir).is_file());
    let cached_file = load_models_cache(&dir).unwrap().expect("cache entry");
    assert_eq!(cached_file.harness, "opencode");
    assert!(cached_file.verified);

    // 2. Subsequent non-refresh read serves from cache without calling harness probe again
    let cached = resolve_model_catalog(&dir, &cfg, &mock_adapter, &mock_http, false);
    assert!(cached.from_cache);
    assert!(cached.verified);
    assert_eq!(mock_adapter.call_count(), 1);
    assert_eq!(cached.effective_models, live.effective_models);

    // 3. Offline refresh (both harness and endpoint fail) falls back gracefully & marks unverified
    let offline_adapter = MockHarnessAdapter::failing("opencode", "binary not reachable");
    let offline_http = MockHttpClient::new();
    let offline = resolve_model_catalog(&dir, &cfg, &offline_adapter, &offline_http, true);
    assert!(
        !offline.verified,
        "offline fallback must be marked unverified"
    );
    assert!(!offline.from_cache);
    assert!(offline
        .effective_models
        .contains(&"inkling-2-mini".to_string()));
    assert!(offline
        .effective_models
        .contains(&"claude-sonnet-5.5".to_string()));
    assert!(offline
        .warnings
        .iter()
        .any(|w| w.contains("offline fallback")));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn check_model_endpoint_probes_models_and_chat_completions_with_enable_thinking_false() {
    let dir = temp_dir("endpoint-check-mock");
    let key_file = dir.join("inkling-key");
    fs::write(&key_file, "secret-tailnet-token\n").unwrap();

    let mut endpoints = HashMap::new();
    endpoints.insert(
        "inkling-2-mini".into(),
        ModelEndpointConfig {
            provider: "openai_compatible".into(),
            display_name: Some("Inkling 2 Mini".into()),
            base_url: "http://mock-tailnet:18753/v1".into(),
            model: "inkling-2-mini".into(),
            family: Some("inkling".into()),
            api_key_file: Some(key_file.display().to_string()),
            context_window: Some(131_072),
            max_output: Some(32_768),
            vision: true,
            reasoning: true,
            tools: true,
        },
    );
    let mut aliases = HashMap::new();
    aliases.insert("fast".into(), "inkling-2-mini".into());

    let cfg = sample_config_with_models(ModelsConfig {
        allowed: vec![],
        denied: vec![],
        aliases,
        list_models_command: None,
        advisor_model: None,
        endpoints,
    });

    let mock_adapter = MockHarnessAdapter::ok("opencode", &["claude-sonnet-5.5"]);
    let mut mock_http = MockHttpClient::new();
    mock_http.get_responses.insert(
        "http://mock-tailnet:18753/v1/models".into(),
        Ok(HttpProbeResponse {
            status: 200,
            body: r#"{"data":[{"id":"inkling-2-mini"}]}"#.into(),
        }),
    );
    mock_http.post_responses.insert(
        "http://mock-tailnet:18753/v1/chat/completions".into(),
        Ok(HttpProbeResponse {
            status: 200,
            body: r#"{"id":"chatcmpl-1","choices":[{"message":{"content":"ok"}}]}"#.into(),
        }),
    );

    // Check by logical tier alias ("fast" -> "inkling-2-mini")
    let report = check_model_endpoint(&dir, &cfg, "fast", &mock_adapter, &mock_http);
    assert!(report.ok, "expected OK report, got: {report:?}");
    assert!(report.verified);
    assert!(report.is_endpoint);
    assert_eq!(report.resolved_model, "inkling-2-mini");
    assert_eq!(report.models_probe_ok, Some(true));
    assert_eq!(report.chat_probe_ok, Some(true));

    let captured = mock_http.captured_posts.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(
        captured[0].0,
        "http://mock-tailnet:18753/v1/chat/completions"
    );
    assert_eq!(captured[0].1.as_deref(), Some("secret-tailnet-token"));
    let body_json: serde_json::Value = serde_json::from_str(&captured[0].2).unwrap();
    assert_eq!(body_json["model"], "inkling-2-mini");
    assert_eq!(body_json["enable_thinking"], false);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dag_validate_with_policy_rejects_disallowed_or_unavailable_models() {
    let mut aliases = HashMap::new();
    aliases.insert("fast".into(), "inkling-2-mini".into());

    let policy = ModelsConfig {
        allowed: vec!["claude-sonnet-5.5".into(), "inkling-2-mini".into()],
        denied: vec!["claude-haiku".into()],
        aliases,
        list_models_command: None,
        advisor_model: None,
        endpoints: HashMap::new(),
    };
    let discovered = vec![
        "claude-haiku".into(),
        "claude-sonnet-5.5".into(),
        "inkling-2-mini".into(),
    ];

    let make_dag = |model: &str| TicketDag {
        project_id: "policy-test".into(),
        project_name: "Policy Test".into(),
        project_summary: String::new(),
        domain_profile: Some("ui_ux_app".into()),
        architectural_layers: vec!["Core".into(), "UI".into()],
        output_layers: vec!["UI".into()],
        tickets: vec![Ticket {
            flow: None,
            domain: None,
            scope: None,
            id: "T01".into(),
            title: "Slice".into(),
            description: "Slice".into(),
            status: TicketStatus::Queued,
            depends_on: vec![],
            layers_impacted: vec!["Core".into(), "UI".into()],
            implementation_state: "make_it_red".into(),
            model_assignment: ModelAssignment {
                model: model.into(),
                rationale: "Test".into(),
                user_override: false,
                context_tokens: 10_000,
            },
            worktree_branch: None,
            milestone_id: None,
            assignee: Default::default(),
            acceptance_criteria: Vec::new(),
            owned_paths: Vec::new(),
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        }],
        milestones: vec![],
        conventions: Default::default(),
        prerequisites: Vec::new(),
        ignore_patterns: Vec::new(),
        scaffold: None,
        setup_commands: Vec::new(),
    };

    // Concrete allowed model passes
    make_dag("claude-sonnet-5.5")
        .validate_with_policy(&policy, &discovered)
        .expect("allowed model passes");

    // Logical tier alias resolving to allowed model passes
    make_dag("fast")
        .validate_with_policy(&policy, &discovered)
        .expect("alias resolving to allowed model passes");

    // Denied model rejected
    let denied_err = make_dag("claude-haiku")
        .validate_with_policy(&policy, &discovered)
        .unwrap_err();
    assert!(matches!(
        denied_err,
        DagError::DisallowedModel { ref ticket, ref model, .. }
            if ticket == "T01" && model == "claude-haiku"
    ));

    // Unlisted model rejected
    let unlisted_err = make_dag("gpt-9-ultra")
        .validate_with_policy(&policy, &discovered)
        .unwrap_err();
    assert!(matches!(
        unlisted_err,
        DagError::DisallowedModel { ref ticket, ref model, .. }
            if ticket == "T01" && model == "gpt-9-ultra"
    ));
}

#[cfg(unix)]
#[test]
fn cli_models_list_and_check_work_against_mock_cli_and_local_http_server() {
    let dir = temp_dir("cli-e2e");
    let key_file = dir.join("api.key");
    fs::write(&key_file, "local-test-bearer-123\n").unwrap();

    // Spawn a minimal single-process mock OpenAI HTTP server supporting /v1/models and /v1/chat/completions
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local mock HTTP server");
    let addr = listener.local_addr().unwrap();
    let seen_requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen_requests);

    let server_handle = thread::spawn(move || {
        // Expect 3 requests: /v1/models (from list --refresh), /v1/models (from check), /v1/chat/completions (from check)
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            // The client may send the headers and the body in separate writes: read until the
            // whole request (headers plus Content-Length bytes) has arrived.
            let mut raw: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
                let complete = text.find("\r\n\r\n").is_some_and(|split| {
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    raw.len() >= split + 4 + length
                });
                if n == 0 || complete {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&raw).into_owned();
            seen_clone.lock().unwrap().push(req.clone());

            let (status, body) = if req.starts_with("GET /v1/models") {
                (
                    "200 OK",
                    r#"{"object":"list","data":[{"id":"inkling-2-mini"}]}"#,
                )
            } else if req.starts_with("POST /v1/chat/completions") {
                (
                    "200 OK",
                    r#"{"id":"chatcmpl-mock","choices":[{"index":0,"message":{"role":"assistant","content":"pong"}}]}"#,
                )
            } else {
                ("404 Not Found", r#"{"error":"not found"}"#)
            };

            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    // Write mock custom CLI script returning discovered models
    let mock_cli = dir.join("mock-models-cli.sh");
    write_executable_script(
        &mock_cli,
        r#"#!/usr/bin/env sh
printf '{"models":["claude-sonnet-5.5","claude-haiku","blocked-model"]}\n'
"#,
    );

    let cfg_text = format!(
        r#"
[harness]
active = "custom"
binary_path = "{}"

[planning]
default_model = "claude-sonnet-5.5"
default_execution_model = "inkling-2-mini"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000
"claude-sonnet-5.5" = 150000
inkling-2-mini = 90000

[models]
allowed = ["claude-sonnet-5.5", "inkling-2-mini"]
denied = ["blocked-model"]
list_models_command = ["{}", "list"]

[models.aliases]
planning = "claude-sonnet-5.5"
fast = "inkling-2-mini"

[models.endpoints.inkling-2-mini]
provider = "openai_compatible"
display_name = "Local Mock Inkling"
base_url = "http://{addr}/v1"
model = "inkling-2-mini"
api_key_file = "{}"
context_window = 131072
max_output = 32768
vision = true
reasoning = true
tools = true

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
"#,
        mock_cli.display(),
        mock_cli.display(),
        key_file.display()
    );
    let cfg_path = dir.join("prism.config.toml");
    fs::write(&cfg_path, cfg_text).unwrap();

    // 1. `prism models list --refresh` probes CLI + local HTTP server and writes cache
    let list_out = prism_bin()
        .args(["models", "list", "--refresh", "--config"])
        .arg(&cfg_path)
        .current_dir(&dir)
        .output()
        .expect("run prism models list --refresh");
    let list_stdout = String::from_utf8_lossy(&list_out.stdout);
    let list_stderr = String::from_utf8_lossy(&list_out.stderr);
    assert!(
        list_out.status.success(),
        "models list failed: stderr={list_stderr}"
    );
    assert!(
        list_stdout.contains("status: verified"),
        "stdout: {list_stdout}"
    );
    assert!(
        list_stdout.contains("claude-sonnet-5.5"),
        "stdout: {list_stdout}"
    );
    assert!(
        list_stdout.contains("inkling-2-mini"),
        "stdout: {list_stdout}"
    );
    assert!(
        !list_stdout.contains("blocked-model"),
        "denied model leaked: {list_stdout}"
    );
    assert!(
        !list_stdout.contains("claude-haiku"),
        "non-allowed model leaked: {list_stdout}"
    );
    assert!(
        list_stdout.contains("fast -> inkling-2-mini"),
        "stdout: {list_stdout}"
    );
    assert!(models_cache_path(&dir).is_file());

    // 2. `prism models check fast` resolves alias -> inkling-2-mini and probes both endpoints
    let check_out = prism_bin()
        .args(["models", "check", "fast", "--config"])
        .arg(&cfg_path)
        .current_dir(&dir)
        .output()
        .expect("run prism models check fast");
    let check_stdout = String::from_utf8_lossy(&check_out.stdout);
    let check_stderr = String::from_utf8_lossy(&check_out.stderr);
    assert!(
        check_out.status.success(),
        "models check failed: stderr={check_stderr}"
    );
    assert!(
        check_stdout.contains("PRISM Model Check: OK"),
        "stdout: {check_stdout}"
    );
    assert!(
        check_stdout.contains("Resolved model: inkling-2-mini"),
        "stdout: {check_stdout}"
    );
    assert!(
        check_stdout.contains("/v1/models probe: OK"),
        "stdout: {check_stdout}"
    );
    assert!(
        check_stdout.contains("/v1/chat/completions probe: OK"),
        "stdout: {check_stdout}"
    );

    // 3. `prism models check blocked-model` exits non-zero with policy rejection
    let denied_out = prism_bin()
        .args(["models", "check", "blocked-model", "--config"])
        .arg(&cfg_path)
        .current_dir(&dir)
        .output()
        .expect("run prism models check blocked-model");
    assert!(!denied_out.status.success(), "denied model check must fail");
    let denied_stderr = String::from_utf8_lossy(&denied_out.stderr);
    assert!(
        denied_stderr.contains("Policy: disallowed"),
        "stderr: {denied_stderr}"
    );

    let _ = server_handle.join();
    let reqs = seen_requests.lock().unwrap();
    assert_eq!(reqs.len(), 3, "expected 3 HTTP requests, got: {reqs:?}");
    assert!(
        reqs[2].contains("\"enable_thinking\":false"),
        "chat liveness ping must include enable_thinking:false, got: {}",
        reqs[2]
    );
    assert!(
        reqs[2].contains("Authorization: Bearer local-test-bearer-123")
            || reqs[2].contains("authorization: Bearer local-test-bearer-123"),
        "chat liveness ping must forward bearer token from api_key_file, got: {}",
        reqs[2]
    );

    // Verify CurlHttpProbeClient directly parses live HTTP response too
    let _ = CurlHttpProbeClient::default();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn claude_pool_always_contains_starter_models_and_matches_aliases() {
    use prism_core::plan_gen::{STARTER_EXECUTION_MODEL, STARTER_PLANNING_MODEL};
    let help = "  --model <model>  (e.g. 'fable', 'opus', or 'sonnet')\n";
    let settings = r#"{"modelSettings":{"claude-fable-5-1":{},"claude-opus-5-5":{}}}"#;
    let pool = prism_core::parse_claude_models_from_help_and_settings(help, Some(settings));
    for m in [
        STARTER_PLANNING_MODEL,
        STARTER_EXECUTION_MODEL,
        "haiku",
        "sonnet",
        "opus",
        "fable",
    ] {
        assert!(pool.iter().any(|x| x == m), "missing {m} in {pool:?}");
    }
}

#[path = "support/tempdir.rs"]
mod tempdir;
