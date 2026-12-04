use crate::config::StandupReviewConfig;
use crate::dag::{ReleaseMilestone, TicketDag};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// One feature-by-feature segment authored by `.prism/agents/standup-demo.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoSegment {
    pub ticket_id: String,
    pub title: String,
    pub narration: String,
    #[serde(default)]
    pub playwright_step: Option<String>,
}

/// Agent-generated demo manifest validated programmatically by Rust before execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoManifest {
    pub milestone_id: String,
    pub playwright_script: String,
    #[serde(default)]
    pub title: Option<String>,
    pub segments: Vec<DemoSegment>,
}

/// Synthesized narration audio track metadata written into `review-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrationTrack {
    pub ticket_id: String,
    pub title: String,
    pub narration: String,
    pub audio_path: String,
}

/// Final stand-up review manifest written into `<output_dir>/<milestone_id>/review-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewArtifactManifest {
    pub milestone_id: String,
    pub milestone_version: String,
    pub milestone_label: String,
    pub covered_tickets: Vec<String>,
    pub playwright_script: String,
    pub capture_artifact: String,
    pub review_artifact: String,
    pub tts_engine: String,
    pub tts_voice: String,
    #[serde(default)]
    pub audio_muxed: bool,
    pub narration_tracks: Vec<NarrationTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Result returned by `generate_milestone_review`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewGenerationReport {
    pub milestone_id: String,
    pub covered_tickets: Vec<String>,
    pub review_artifact_path: PathBuf,
    pub review_artifact_rel: String,
    pub manifest_path: PathBuf,
    pub tts_engine: String,
    pub tts_voice: String,
    pub audio_muxed: bool,
    pub narration_tracks: Vec<NarrationTrack>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Error)]
pub enum StandupError {
    #[error("automated stand-up review reels are disabled; enable `[standup_review] enabled = true` in prism.config.toml")]
    Disabled,
    #[error("milestone '{0}' not found in ticket DAG")]
    MilestoneNotFound(String),
    #[error("milestone '{0}' has no required_tickets defined")]
    EmptyMilestoneTickets(String),
    #[error("failed to read demo manifest '{path}': {source}")]
    ManifestIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse demo manifest '{path}': {source}")]
    ManifestParse {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error(
        "demo manifest milestone_id '{actual}' does not match requested milestone '{expected}'"
    )]
    MilestoneIdMismatch { expected: String, actual: String },
    #[error("demo manifest contains a segment with an empty ticket_id or empty narration")]
    InvalidSegment,
    #[error("failed to read Playwright demo script '{path}': {source}")]
    ScriptIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("coverage gate failed for milestone '{milestone_id}': demo manifest is missing required slice(s): {missing_tickets:?}")]
    MissingManifestSlices {
        milestone_id: String,
        missing_tickets: Vec<String>,
    },
    #[error("coverage gate failed for milestone '{milestone_id}': Playwright script '{script_path}' is missing required slice(s): {missing_tickets:?}")]
    MissingScriptSlices {
        milestone_id: String,
        script_path: String,
        missing_tickets: Vec<String>,
    },
    #[error("unknown TTS engine '{0}'; expected 'kokoro' or 'mock'")]
    UnknownTtsEngine(String),
    #[error("Playwright capture failed: {0}")]
    PlaywrightCapture(String),
    #[error("TTS narration synthesis failed ({engine}): {message}")]
    TtsSynthesis { engine: String, message: String },
    #[error("failed to write review artifact '{path}': {source}")]
    ArtifactIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to serialize review manifest: {0}")]
    ManifestSerialize(#[from] serde_json::Error),
}

/// Request passed to a `PlaywrightCaptureAdapter`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaywrightCaptureRequest {
    pub workspace_root: PathBuf,
    pub milestone_id: String,
    pub script_path: PathBuf,
    pub output_dir: PathBuf,
}

/// Pluggable adapter for executing the Playwright demo walkthrough and capturing video.
pub trait PlaywrightCaptureAdapter {
    fn capture(&self, req: &PlaywrightCaptureRequest) -> Result<PathBuf, StandupError>;
}

/// Real CLI adapter that runs `npx playwright test <script>`.
#[derive(Debug, Clone)]
pub struct CliPlaywrightAdapter {
    pub program: PathBuf,
}

impl Default for CliPlaywrightAdapter {
    fn default() -> Self {
        Self {
            program: PathBuf::from("npx"),
        }
    }
}

impl CliPlaywrightAdapter {
    fn playwright_output_dir(req: &PlaywrightCaptureRequest) -> PathBuf {
        req.output_dir.join("playwright-output")
    }

    pub fn command_args(&self, req: &PlaywrightCaptureRequest) -> Vec<String> {
        let script_arg = req
            .script_path
            .strip_prefix(&req.workspace_root)
            .unwrap_or(&req.script_path)
            .to_string_lossy()
            .replace('\\', "/");
        vec![
            "playwright".to_string(),
            "test".to_string(),
            script_arg,
            "--output".to_string(),
            Self::playwright_output_dir(req).display().to_string(),
        ]
    }
}

impl PlaywrightCaptureAdapter for CliPlaywrightAdapter {
    fn capture(&self, req: &PlaywrightCaptureRequest) -> Result<PathBuf, StandupError> {
        std::fs::create_dir_all(&req.output_dir).map_err(|source| StandupError::ArtifactIo {
            path: req.output_dir.display().to_string(),
            source,
        })?;

        let pw_output_dir = Self::playwright_output_dir(req);
        if pw_output_dir.exists() {
            std::fs::remove_dir_all(&pw_output_dir).map_err(|source| StandupError::ArtifactIo {
                path: pw_output_dir.display().to_string(),
                source,
            })?;
        }

        let args = self.command_args(req);
        let output = crate::process_util::command(&self.program)
            .args(&args)
            .current_dir(&req.workspace_root)
            .output()
            .map_err(|err| {
                StandupError::PlaywrightCapture(format!(
                    "failed to spawn '{}': {err}",
                    self.program.display()
                ))
            })?;

        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(StandupError::PlaywrightCapture(format!(
                "playwright failed ({}): {} {}",
                crate::runner::exit_text(output.status.code()),
                stderr.trim(),
                stdout.trim()
            )));
        }

        let found = find_first_webm(&pw_output_dir).ok_or_else(|| {
            StandupError::PlaywrightCapture(format!(
                "playwright succeeded but produced no .webm video in '{}' (ensure video recording is enabled in playwright.config.ts)",
                pw_output_dir.display()
            ))
        })?;

        if !is_real_webm_file(&found) {
            return Err(StandupError::PlaywrightCapture(format!(
                "captured file '{}' is not a valid WebM video recording",
                found.display()
            )));
        }

        let capture_path = req.output_dir.join("capture.webm");
        std::fs::copy(&found, &capture_path).map_err(|source| StandupError::ArtifactIo {
            path: capture_path.display().to_string(),
            source,
        })?;

        Ok(capture_path)
    }
}

/// Deterministic mock Playwright capture adapter for unit/integration tests.
#[derive(Debug, Default, Clone)]
pub struct MockPlaywrightAdapter;

impl PlaywrightCaptureAdapter for MockPlaywrightAdapter {
    fn capture(&self, req: &PlaywrightCaptureRequest) -> Result<PathBuf, StandupError> {
        std::fs::create_dir_all(&req.output_dir).map_err(|source| StandupError::ArtifactIo {
            path: req.output_dir.display().to_string(),
            source,
        })?;
        let capture_path = req.output_dir.join("capture.webm");
        let payload = format!(
            "MOCK_PLAYWRIGHT_CAPTURE milestone={} script={}\n",
            req.milestone_id,
            req.script_path.display()
        );
        std::fs::write(&capture_path, payload).map_err(|source| StandupError::ArtifactIo {
            path: capture_path.display().to_string(),
            source,
        })?;
        Ok(capture_path)
    }
}

/// Request passed to a `TtsAdapter`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsSynthesisRequest {
    pub ticket_id: String,
    pub voice: String,
    pub text: String,
    pub output_path: PathBuf,
}

/// Concrete CLI command specification for TTS adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsCommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Pluggable TTS narration adapter trait.
pub trait TtsAdapter {
    fn engine_name(&self) -> &str;
    fn synthesize(&self, req: &TtsSynthesisRequest) -> Result<PathBuf, StandupError>;
}

/// Kokoro local TTS adapter (`kokoro-tts --voice <voice> --text <text> --output <file>`).
#[derive(Debug, Clone)]
pub struct KokoroTtsAdapter {
    pub binary: PathBuf,
}

impl Default for KokoroTtsAdapter {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("kokoro-tts"),
        }
    }
}

impl KokoroTtsAdapter {
    pub fn with_binary(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    pub fn command_spec(&self, req: &TtsSynthesisRequest) -> TtsCommandSpec {
        let output_flag = if self
            .binary
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name == "kokoro")
        {
            "--output-file"
        } else {
            "--output"
        };
        TtsCommandSpec {
            program: self.binary.clone(),
            args: vec![
                "--voice".to_string(),
                req.voice.clone(),
                "--text".to_string(),
                req.text.clone(),
                output_flag.to_string(),
                req.output_path.display().to_string(),
            ],
        }
    }

    /// Resolve a runnable Kokoro CLI on this host:
    /// 1. `PRISM_KOKORO_BIN` env override (when default binary is used)
    /// 2. `self.binary` (direct path or on `$PATH`)
    /// 3. `kokoro` on `$PATH`
    /// 4. Local user venv locations (`~/.venvs/kokoro/bin/kokoro`, `~/.local/share/omp-natural-tts312/bin/kokoro`)
    pub fn resolve_runtime_spec(&self, req: &TtsSynthesisRequest) -> Option<TtsCommandSpec> {
        let is_default_binary = self.binary == Path::new("kokoro-tts");
        let mut candidates: Vec<PathBuf> = Vec::new();

        if is_default_binary {
            if let Ok(env_bin) = std::env::var("PRISM_KOKORO_BIN") {
                let trimmed = env_bin.trim();
                if !trimmed.is_empty() {
                    candidates.push(PathBuf::from(trimmed));
                }
            }
        }

        candidates.push(self.binary.clone());

        if is_default_binary {
            candidates.push(PathBuf::from("kokoro"));
            if let Ok(home) = std::env::var("HOME") {
                let home_path = PathBuf::from(home);
                candidates.push(home_path.join(".venvs/kokoro/bin/kokoro"));
                candidates.push(home_path.join(".local/share/omp-natural-tts312/bin/kokoro"));
            }
        }

        for candidate in candidates {
            if let Some(resolved) = find_executable(&candidate) {
                let adapter = KokoroTtsAdapter::with_binary(resolved);
                return Some(adapter.command_spec(req));
            }
        }

        None
    }
}

impl TtsAdapter for KokoroTtsAdapter {
    fn engine_name(&self) -> &str {
        "kokoro"
    }

    fn synthesize(&self, req: &TtsSynthesisRequest) -> Result<PathBuf, StandupError> {
        if let Some(parent) = req.output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| StandupError::ArtifactIo {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let spec = self
            .resolve_runtime_spec(req)
            .ok_or_else(|| StandupError::TtsSynthesis {
                engine: self.engine_name().to_string(),
                message: format!(
                    "kokoro binary not found (checked '{}', 'kokoro', and local venvs)",
                    self.binary.display()
                ),
            })?;
        let output = crate::process_util::command(&spec.program)
            .args(&spec.args)
            .output()
            .map_err(|err| StandupError::TtsSynthesis {
                engine: self.engine_name().to_string(),
                message: format!("failed to spawn '{}': {err}", spec.program.display()),
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(StandupError::TtsSynthesis {
                engine: self.engine_name().to_string(),
                message: format!(
                    "failed ({}): {}",
                    crate::runner::exit_text(output.status.code()),
                    stderr.trim()
                ),
            });
        }

        if !req.output_path.is_file()
            || std::fs::metadata(&req.output_path)
                .map(|m| m.len() == 0)
                .unwrap_or(true)
        {
            return Err(StandupError::TtsSynthesis {
                engine: self.engine_name().to_string(),
                message: format!(
                    "kokoro exited cleanly but did not produce non-empty audio file '{}'",
                    req.output_path.display()
                ),
            });
        }

        Ok(req.output_path.clone())
    }
}

/// Deterministic mock TTS adapter for tests and dry-run pipelines.
#[derive(Debug, Default, Clone)]
pub struct MockTtsAdapter;

impl TtsAdapter for MockTtsAdapter {
    fn engine_name(&self) -> &str {
        "mock"
    }

    fn synthesize(&self, req: &TtsSynthesisRequest) -> Result<PathBuf, StandupError> {
        if let Some(parent) = req.output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| StandupError::ArtifactIo {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let payload = format!(
            "MOCK_TTS engine=mock voice={} ticket={} text={}\n",
            req.voice, req.ticket_id, req.text
        );
        std::fs::write(&req.output_path, payload).map_err(|source| StandupError::ArtifactIo {
            path: req.output_path.display().to_string(),
            source,
        })?;
        Ok(req.output_path.clone())
    }
}

/// Build the configured TTS adapter from `StandupReviewConfig::tts_engine`.
pub fn build_tts_adapter(engine: &str) -> Result<Box<dyn TtsAdapter>, StandupError> {
    match engine.trim().to_ascii_lowercase().as_str() {
        "kokoro" => Ok(Box::new(KokoroTtsAdapter::default())),
        "mock" => Ok(Box::new(MockTtsAdapter)),
        other => Err(StandupError::UnknownTtsEngine(other.to_string())),
    }
}

/// Default path where an agent writes the milestone demo manifest.
pub fn default_manifest_path(
    workspace_root: &Path,
    config: &StandupReviewConfig,
    milestone_id: &str,
) -> PathBuf {
    workspace_root
        .join(&config.output_dir)
        .join(milestone_id)
        .join("demo-manifest.json")
}

/// Load a `DemoManifest` JSON file from disk.
pub fn load_demo_manifest(path: &Path) -> Result<DemoManifest, StandupError> {
    let display = path.display().to_string();
    let raw = std::fs::read_to_string(path).map_err(|source| StandupError::ManifestIo {
        path: display.clone(),
        source,
    })?;
    serde_json::from_str(&raw).map_err(|source| StandupError::ManifestParse {
        path: display,
        source,
    })
}

/// Programmatic coverage gate: verifies that the demo manifest and Playwright script cover
/// every ticket ID in `milestone.required_tickets` when `require_all_slices` is enabled.
pub fn verify_milestone_coverage(
    milestone: &ReleaseMilestone,
    manifest: &DemoManifest,
    script_source: &str,
    script_path_display: &str,
    require_all_slices: bool,
) -> Result<Vec<String>, StandupError> {
    if milestone.required_tickets.is_empty() {
        return Err(StandupError::EmptyMilestoneTickets(milestone.id.clone()));
    }
    if manifest.milestone_id != milestone.id {
        return Err(StandupError::MilestoneIdMismatch {
            expected: milestone.id.clone(),
            actual: manifest.milestone_id.clone(),
        });
    }
    if manifest.segments.is_empty() {
        return Err(StandupError::MissingManifestSlices {
            milestone_id: milestone.id.clone(),
            missing_tickets: milestone.required_tickets.clone(),
        });
    }

    let mut manifest_ids = HashSet::new();
    for seg in &manifest.segments {
        if seg.ticket_id.trim().is_empty() || seg.narration.trim().is_empty() {
            return Err(StandupError::InvalidSegment);
        }
        manifest_ids.insert(seg.ticket_id.as_str());
    }

    if require_all_slices {
        let missing_manifest: Vec<String> = milestone
            .required_tickets
            .iter()
            .filter(|id| !manifest_ids.contains(id.as_str()))
            .cloned()
            .collect();
        if !missing_manifest.is_empty() {
            return Err(StandupError::MissingManifestSlices {
                milestone_id: milestone.id.clone(),
                missing_tickets: missing_manifest,
            });
        }

        let missing_script: Vec<String> = milestone
            .required_tickets
            .iter()
            .filter(|id| !script_references_ticket(script_source, id))
            .cloned()
            .collect();
        if !missing_script.is_empty() {
            return Err(StandupError::MissingScriptSlices {
                milestone_id: milestone.id.clone(),
                script_path: script_path_display.to_string(),
                missing_tickets: missing_script,
            });
        }
    }

    let covered: Vec<String> = manifest
        .segments
        .iter()
        .map(|s| s.ticket_id.clone())
        .collect();
    Ok(covered)
}

/// Checks whether `script_source` references `ticket_id` as a distinct token (not as a prefix of
/// a longer identifier like `T010` when checking for `T01`).
pub fn script_references_ticket(script_source: &str, ticket_id: &str) -> bool {
    if ticket_id.is_empty() {
        return false;
    }
    let bytes = script_source.as_bytes();
    let needle = ticket_id.as_bytes();
    let mut start = 0;

    while let Some(pos) = script_source[start..].find(ticket_id) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_ident_char(bytes[abs - 1]);
        let after_idx = abs + needle.len();
        let after_ok = after_idx == bytes.len() || !is_ident_char(bytes[after_idx]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }

    false
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Execute the end-to-end stand-up review generation pipeline for a milestone:
/// 1. Check opt-in `config.enabled`
/// 2. Locate milestone in `TicketDag`
/// 3. Load agent-authored `DemoManifest` and Playwright script
/// 4. Enforce strict programmatic coverage gate across all `required_tickets`
/// 5. Run Playwright capture + pluggable TTS narration
/// 6. Write review reel artifact and `review-manifest.json` into `<output_dir>/<milestone_id>/`
pub fn generate_milestone_review(
    workspace_root: &Path,
    config: &StandupReviewConfig,
    dag: &TicketDag,
    milestone_id: &str,
    manifest_path: &Path,
    capture_adapter: &dyn PlaywrightCaptureAdapter,
    tts_adapter: &dyn TtsAdapter,
) -> Result<ReviewGenerationReport, StandupError> {
    if !config.enabled {
        return Err(StandupError::Disabled);
    }

    let milestone = dag
        .milestones
        .iter()
        .find(|m| m.id == milestone_id)
        .ok_or_else(|| StandupError::MilestoneNotFound(milestone_id.to_string()))?;

    let manifest = load_demo_manifest(manifest_path)?;
    let script_path = resolve_workspace_path(workspace_root, &manifest.playwright_script);
    let script_source =
        std::fs::read_to_string(&script_path).map_err(|source| StandupError::ScriptIo {
            path: script_path.display().to_string(),
            source,
        })?;

    let covered_tickets = verify_milestone_coverage(
        milestone,
        &manifest,
        &script_source,
        &manifest.playwright_script,
        config.require_all_milestone_slices,
    )?;

    let review_dir = workspace_root.join(&config.output_dir).join(milestone_id);
    std::fs::create_dir_all(&review_dir).map_err(|source| StandupError::ArtifactIo {
        path: review_dir.display().to_string(),
        source,
    })?;

    let capture_path = capture_adapter.capture(&PlaywrightCaptureRequest {
        workspace_root: workspace_root.to_path_buf(),
        milestone_id: milestone_id.to_string(),
        script_path: script_path.clone(),
        output_dir: review_dir.clone(),
    })?;

    let mut narration_tracks = Vec::with_capacity(manifest.segments.len());
    let mut synthesized_audio_paths: Vec<PathBuf> = Vec::with_capacity(manifest.segments.len());
    let mut warnings: Vec<String> = Vec::new();
    let is_mock_tts = tts_adapter.engine_name().eq_ignore_ascii_case("mock");

    for seg in &manifest.segments {
        let safe_id = sanitize_filename(&seg.ticket_id);
        let audio_file = review_dir.join(format!("narration-{safe_id}.wav"));
        match tts_adapter.synthesize(&TtsSynthesisRequest {
            ticket_id: seg.ticket_id.clone(),
            voice: config.tts_voice.clone(),
            text: seg.narration.clone(),
            output_path: audio_file,
        }) {
            Ok(synthesized) => {
                synthesized_audio_paths.push(synthesized.clone());
                narration_tracks.push(NarrationTrack {
                    ticket_id: seg.ticket_id.clone(),
                    title: seg.title.clone(),
                    narration: seg.narration.clone(),
                    audio_path: to_rel_string(workspace_root, &synthesized),
                });
            }
            Err(StandupError::TtsSynthesis { engine, message }) if !is_mock_tts => {
                let warn = format!(
                    "TTS narration ({engine}) unavailable ({message}); retaining real Playwright video without muxed narration audio"
                );
                eprintln!("warning: {warn}");
                warnings.push(warn);
                narration_tracks.clear();
                synthesized_audio_paths.clear();
                break;
            }
            Err(err) => return Err(err),
        }
    }

    let review_artifact_path = review_dir.join("standup-review.webm");
    let mut audio_muxed = false;

    let can_mux_real_media = !is_mock_tts
        && !synthesized_audio_paths.is_empty()
        && is_real_webm_file(&capture_path)
        && synthesized_audio_paths.iter().all(|p| is_real_wav_file(p));

    if can_mux_real_media {
        match mux_video_and_narration_webm(
            &capture_path,
            &synthesized_audio_paths,
            &review_artifact_path,
        ) {
            Ok(()) => {
                audio_muxed = true;
            }
            Err(err) => {
                let warn = format!(
                    "failed to mux TTS narration audio via ffmpeg ({err}); retaining real Playwright video without audio track"
                );
                eprintln!("warning: {warn}");
                warnings.push(warn);
                std::fs::copy(&capture_path, &review_artifact_path).map_err(|source| {
                    StandupError::ArtifactIo {
                        path: review_artifact_path.display().to_string(),
                        source,
                    }
                })?;
            }
        }
    } else {
        std::fs::copy(&capture_path, &review_artifact_path).map_err(|source| {
            StandupError::ArtifactIo {
                path: review_artifact_path.display().to_string(),
                source,
            }
        })?;
    }

    let review_artifact_rel = to_rel_string(workspace_root, &review_artifact_path);
    let artifact_manifest = ReviewArtifactManifest {
        milestone_id: milestone.id.clone(),
        milestone_version: milestone.version.clone(),
        milestone_label: milestone.label.clone(),
        covered_tickets: covered_tickets.clone(),
        playwright_script: manifest.playwright_script.clone(),
        capture_artifact: to_rel_string(workspace_root, &capture_path),
        review_artifact: review_artifact_rel.clone(),
        tts_engine: tts_adapter.engine_name().to_string(),
        tts_voice: config.tts_voice.clone(),
        audio_muxed,
        narration_tracks: narration_tracks.clone(),
        warnings: warnings.clone(),
    };

    let manifest_out_path = review_dir.join("review-manifest.json");
    let serialized = serde_json::to_string_pretty(&artifact_manifest)?;
    std::fs::write(&manifest_out_path, format!("{serialized}\n")).map_err(|source| {
        StandupError::ArtifactIo {
            path: manifest_out_path.display().to_string(),
            source,
        }
    })?;

    Ok(ReviewGenerationReport {
        milestone_id: milestone.id.clone(),
        covered_tickets,
        review_artifact_path,
        review_artifact_rel,
        manifest_path: manifest_out_path,
        tts_engine: tts_adapter.engine_name().to_string(),
        tts_voice: config.tts_voice.clone(),
        audio_muxed,
        narration_tracks,
        warnings,
    })
}

fn find_executable(candidate: &Path) -> Option<PathBuf> {
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let full = dir.join(candidate);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

fn is_real_webm_file(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    // EBML header magic bytes for Matroska / WebM containers: 0x1A 0x45 0xDF 0xA3
    bytes.len() >= 4 && bytes[0..4] == [0x1A, 0x45, 0xDF, 0xA3]
}

fn is_real_wav_file(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

fn mux_video_and_narration_webm(
    video_path: &Path,
    audio_paths: &[PathBuf],
    output_path: &Path,
) -> Result<(), String> {
    if audio_paths.is_empty() {
        return Err("no narration audio files provided".into());
    }
    let Some(ffmpeg_bin) = find_executable(Path::new("ffmpeg")) else {
        return Err("ffmpeg binary not found on PATH".into());
    };

    let tmp_output = output_path.with_extension("mux.webm");
    let mut cmd = crate::process_util::command(&ffmpeg_bin);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(video_path);

    for audio in audio_paths {
        cmd.arg("-i").arg(audio);
    }

    let filter_complex = if audio_paths.len() == 1 {
        "[1:a]aresample=48000,aformat=channel_layouts=mono,apad[aout]".to_string()
    } else {
        let mut parts: Vec<String> = Vec::new();
        let mut concat_inputs = String::new();
        for idx in 0..audio_paths.len() {
            let input_num = idx + 1;
            parts.push(format!(
                "[{input_num}:a]aresample=48000,aformat=channel_layouts=mono[s{idx}]"
            ));
            concat_inputs.push_str(&format!("[s{idx}]"));
            if idx + 1 < audio_paths.len() {
                parts.push(format!("anullsrc=r=48000:cl=mono:d=0.3[g{idx}]"));
                concat_inputs.push_str(&format!("[g{idx}]"));
            }
        }
        let total_segments = audio_paths.len() * 2 - 1;
        parts.push(format!(
            "{concat_inputs}concat=n={total_segments}:v=0:a=1,apad[aout]"
        ));
        parts.join(";")
    };

    cmd.args([
        "-filter_complex",
        &filter_complex,
        "-map",
        "0:v:0",
        "-map",
        "[aout]",
        "-c:v",
        "copy",
        "-c:a",
        "libopus",
        "-b:a",
        "96k",
        "-shortest",
        "-f",
        "webm",
    ])
    .arg(&tmp_output);

    let output = cmd
        .output()
        .map_err(|err| format!("failed to spawn ffmpeg: {err}"))?;

    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp_output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "ffmpeg failed ({}): {}",
            crate::runner::exit_text(output.status.code()),
            stderr.trim()
        ));
    }

    if !is_real_webm_file(&tmp_output) {
        let _ = std::fs::remove_file(&tmp_output);
        return Err("ffmpeg output is not a valid WebM container".into());
    }

    std::fs::rename(&tmp_output, output_path)
        .map_err(|err| format!("failed to finalize muxed video: {err}"))?;
    Ok(())
}

fn resolve_workspace_path(workspace_root: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        workspace_root.join(p)
    }
}

fn to_rel_string(workspace_root: &Path, path: &Path) -> String {
    path.strip_prefix(workspace_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn sanitize_filename(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn find_first_webm(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("webm") {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_first_webm(&path) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dag::{ModelAssignment, Ticket, TicketStatus};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-standup-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_dag() -> TicketDag {
        let make_ticket = |id: &str| Ticket {
            scope: None,
            flow: None,
            domain: None,
            prompt_flags: Vec::new(),
            id: id.into(),
            title: format!("Slice {id}"),
            description: "Vertical slice".into(),
            status: TicketStatus::Verified,
            depends_on: vec![],
            layers_impacted: vec!["UI".into()],
            implementation_state: "vision_e2e".into(),
            model_assignment: ModelAssignment {
                model: "claude-haiku".into(),
                rationale: "Bounded slice".into(),
                user_override: false,
                context_tokens: 15_000,
            },
            worktree_branch: None,
            milestone_id: Some("m1-core".into()),
            assignee: Default::default(),
            acceptance_criteria: Vec::new(),
            owned_paths: Vec::new(),
            gate_commands: Vec::new(),
            requires: Vec::new(),
            kind: Default::default(),
            integrates: Vec::new(),
        };

        TicketDag {
            project_id: "demo".into(),
            project_name: "Demo".into(),
            project_summary: String::new(),
            domain_profile: Some("ui_ux_app".into()),
            architectural_layers: vec!["UI".into()],
            output_layers: vec!["UI".into()],
            tickets: vec![make_ticket("T01"), make_ticket("T02"), make_ticket("T03")],
            milestones: vec![ReleaseMilestone {
                scope: None,
                id: "m1-core".into(),
                version: "v0.1.0".into(),
                label: "Core Milestone".into(),
                required_tickets: vec!["T01".into(), "T02".into(), "T03".into()],
                vision_e2e_passed: true,
                stable_git_tag: Some("prism-stable-v0.1.0".into()),
                standup_review_artifact: None,
            }],
            conventions: Default::default(),
            prerequisites: Vec::new(),
            ignore_patterns: Vec::new(),
            scaffold: None,
            setup_commands: Vec::new(),
        }
    }

    #[test]
    fn rejects_missing_slice_in_manifest() {
        let dag = sample_dag();
        let milestone = &dag.milestones[0];
        let manifest = DemoManifest {
            milestone_id: "m1-core".into(),
            playwright_script: "e2e/demo.spec.ts".into(),
            title: Some("Demo".into()),
            segments: vec![
                DemoSegment {
                    ticket_id: "T01".into(),
                    title: "Slice T01".into(),
                    narration: "Walkthrough of T01.".into(),
                    playwright_step: Some("demo:T01".into()),
                },
                DemoSegment {
                    ticket_id: "T02".into(),
                    title: "Slice T02".into(),
                    narration: "Walkthrough of T02.".into(),
                    playwright_step: Some("demo:T02".into()),
                },
            ],
        };
        let script = "test('T01 T02 T03', async () => {});";
        let err = verify_milestone_coverage(milestone, &manifest, script, "e2e/demo.spec.ts", true)
            .unwrap_err();
        match err {
            StandupError::MissingManifestSlices {
                milestone_id,
                missing_tickets,
            } => {
                assert_eq!(milestone_id, "m1-core");
                assert_eq!(missing_tickets, vec!["T03".to_string()]);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn rejects_missing_slice_in_playwright_script() {
        let dag = sample_dag();
        let milestone = &dag.milestones[0];
        let manifest = DemoManifest {
            milestone_id: "m1-core".into(),
            playwright_script: "e2e/demo.spec.ts".into(),
            title: None,
            segments: vec![
                DemoSegment {
                    ticket_id: "T01".into(),
                    title: "Slice T01".into(),
                    narration: "Narration 1".into(),
                    playwright_step: None,
                },
                DemoSegment {
                    ticket_id: "T02".into(),
                    title: "Slice T02".into(),
                    narration: "Narration 2".into(),
                    playwright_step: None,
                },
                DemoSegment {
                    ticket_id: "T03".into(),
                    title: "Slice T03".into(),
                    narration: "Narration 3".into(),
                    playwright_step: None,
                },
            ],
        };
        // Note: T030 must NOT satisfy T03
        let script = "test('walkthrough T01 and T02 and T030', async () => {});";
        let err = verify_milestone_coverage(milestone, &manifest, script, "e2e/demo.spec.ts", true)
            .unwrap_err();
        match err {
            StandupError::MissingScriptSlices {
                milestone_id,
                missing_tickets,
                ..
            } => {
                assert_eq!(milestone_id, "m1-core");
                assert_eq!(missing_tickets, vec!["T03".to_string()]);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn kokoro_adapter_builds_expected_command_spec() {
        let adapter = KokoroTtsAdapter::default();
        let spec = adapter.command_spec(&TtsSynthesisRequest {
            ticket_id: "T01".into(),
            voice: "af_heart".into(),
            text: "Hello standup".into(),
            output_path: PathBuf::from("/tmp/out.wav"),
        });
        assert_eq!(spec.program, PathBuf::from("kokoro-tts"));
        assert_eq!(
            spec.args,
            vec![
                "--voice",
                "af_heart",
                "--text",
                "Hello standup",
                "--output",
                "/tmp/out.wav"
            ]
        );
    }

    #[test]
    fn pipeline_executes_mock_playwright_and_mock_tts() {
        let dir = temp_dir("pipeline-ok");
        let dag = sample_dag();
        let config = StandupReviewConfig {
            enabled: true,
            tts_engine: "mock".into(),
            tts_voice: "af_heart".into(),
            output_dir: ".prism/reviews".into(),
            require_all_milestone_slices: true,
        };

        let script_rel = "e2e/standup-m1-core.spec.ts";
        let script_abs = dir.join(script_rel);
        std::fs::create_dir_all(script_abs.parent().unwrap()).unwrap();
        std::fs::write(
            &script_abs,
            "// T01 -> T02 -> T03\ntest('milestone m1-core: T01, T02, T03', async () => {});\n",
        )
        .unwrap();

        let manifest_path = default_manifest_path(&dir, &config, "m1-core");
        std::fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();
        let manifest = DemoManifest {
            milestone_id: "m1-core".into(),
            playwright_script: script_rel.into(),
            title: Some("Core Milestone Review".into()),
            segments: vec![
                DemoSegment {
                    ticket_id: "T01".into(),
                    title: "Slice T01".into(),
                    narration: "Delivered T01 shell.".into(),
                    playwright_step: Some("demo:T01".into()),
                },
                DemoSegment {
                    ticket_id: "T02".into(),
                    title: "Slice T02".into(),
                    narration: "Delivered T02 parser.".into(),
                    playwright_step: Some("demo:T02".into()),
                },
                DemoSegment {
                    ticket_id: "T03".into(),
                    title: "Slice T03".into(),
                    narration: "Delivered T03 renderer.".into(),
                    playwright_step: Some("demo:T03".into()),
                },
            ],
        };
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let report = generate_milestone_review(
            &dir,
            &config,
            &dag,
            "m1-core",
            &manifest_path,
            &MockPlaywrightAdapter,
            &MockTtsAdapter,
        )
        .expect("pipeline should succeed");

        assert_eq!(report.covered_tickets, vec!["T01", "T02", "T03"]);
        assert_eq!(
            report.review_artifact_rel,
            ".prism/reviews/m1-core/standup-review.webm"
        );
        assert!(report.review_artifact_path.is_file());
        assert!(report.manifest_path.is_file());
        assert_eq!(report.narration_tracks.len(), 3);

        let written_manifest: ReviewArtifactManifest =
            serde_json::from_str(&std::fs::read_to_string(&report.manifest_path).unwrap()).unwrap();
        assert_eq!(written_manifest.tts_engine, "mock");
        assert_eq!(written_manifest.covered_tickets, vec!["T01", "T02", "T03"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pipeline_rejects_when_disabled() {
        let dir = temp_dir("disabled");
        let dag = sample_dag();
        let config = StandupReviewConfig::default();
        let manifest_path = default_manifest_path(&dir, &config, "m1-core");

        let err = generate_milestone_review(
            &dir,
            &config,
            &dag,
            "m1-core",
            &manifest_path,
            &MockPlaywrightAdapter,
            &MockTtsAdapter,
        )
        .unwrap_err();
        assert!(matches!(err, StandupError::Disabled));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kokoro_missing_retains_capture_video_with_warning() {
        let dir = temp_dir("kokoro-fallback");
        let dag = sample_dag();
        let config = StandupReviewConfig {
            enabled: true,
            tts_engine: "kokoro".into(),
            tts_voice: "af_heart".into(),
            output_dir: ".prism/reviews".into(),
            require_all_milestone_slices: true,
        };

        let script_rel = "e2e/standup-m1-core.spec.ts";
        let script_abs = dir.join(script_rel);
        std::fs::create_dir_all(script_abs.parent().unwrap()).unwrap();
        std::fs::write(&script_abs, "test('T01 T02 T03', async () => {});\n").unwrap();

        let manifest_path = default_manifest_path(&dir, &config, "m1-core");
        std::fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();
        let manifest = DemoManifest {
            milestone_id: "m1-core".into(),
            playwright_script: script_rel.into(),
            title: Some("Fallback Test".into()),
            segments: vec![
                DemoSegment {
                    ticket_id: "T01".into(),
                    title: "Slice T01".into(),
                    narration: "Delivered T01.".into(),
                    playwright_step: None,
                },
                DemoSegment {
                    ticket_id: "T02".into(),
                    title: "Slice T02".into(),
                    narration: "Delivered T02.".into(),
                    playwright_step: None,
                },
                DemoSegment {
                    ticket_id: "T03".into(),
                    title: "Slice T03".into(),
                    narration: "Delivered T03.".into(),
                    playwright_step: None,
                },
            ],
        };
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let missing_kokoro = KokoroTtsAdapter::with_binary("/nonexistent/kokoro-missing-bin");
        let report = generate_milestone_review(
            &dir,
            &config,
            &dag,
            "m1-core",
            &manifest_path,
            &MockPlaywrightAdapter,
            &missing_kokoro,
        )
        .expect("should gracefully retain video when kokoro is missing");

        assert!(!report.audio_muxed);
        assert!(report.narration_tracks.is_empty());
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("kokoro"));
        assert!(report.review_artifact_path.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
