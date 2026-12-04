//! The design kit: the UI guide that agents follow when they build or review a graphical app.
//!
//! The kit is data. `.prism/design/<system>/` holds a design system (PRISM's own is `prism/`: the
//! guide with rule ids, the tokens, the base stylesheet, the style check and the markdown guide).
//! It is compiled into the binary (see `build.rs`) and written into a workspace when it is opened,
//! the same way prompts and scaffolds are: a missing file is written, an untouched older copy is
//! upgraded and an edited file is never overwritten (see [`crate::factory_files`]).
//!
//! Rust sets three values for the prompt templates and nothing else; every sentence an agent
//! reads is in `.prism/prompts/**` or `.prism/design/**`:
//!
//! - `design_guide`: path of the guide inside the checkout the agent works in; empty means "no UI
//!   guidance" and every UI line of the prompts disappears;
//! - `design_prism`: on when the guide is PRISM's (its rules have ids `UI-nn`);
//! - `design_phone`: on when reviews also include the phone-width pass.
//!
//! [`context`] resolves them from `[design]` in `prism.config.toml`, the plan's
//! `conventions.ui_guide`, the run's domain profile and the checkout.

use crate::config::{DesignConfig, DESIGN_SYSTEM_NONE, DESIGN_SYSTEM_PRISM};
use crate::prompts::Data;
use std::path::Path;

mod factory {
    include!(concat!(env!("OUT_DIR"), "/factory_design.rs"));
}

/// Workspace-relative folder of the design systems.
pub const DESIGN_REL_DIR: &str = ".prism/design";

/// Folder (under [`DESIGN_REL_DIR`]) of PRISM's own design system.
pub const PRISM_SYSTEM_DIR: &str = "prism";

/// The guide inside a design system folder.
pub const GUIDE_FILE: &str = "ui-guide.md";

/// The domain profile whose projects have a graphical UI.
pub const UI_PROFILE: &str = "ui_ux_app";

/// Every compiled kit file: `(path under .prism/design, bytes)`.
pub fn factory_files() -> &'static [(&'static str, &'static [u8])] {
    factory::FACTORY_DESIGN_FILES
}

/// Write every missing kit file into the workspace and upgrade untouched older copies (see
/// [`crate::factory_files`]). An edited file is kept. Returns the workspace-relative files
/// written.
pub fn ensure_files(workspace_root: &Path) -> Vec<String> {
    crate::factory_files::sync_all(
        workspace_root,
        factory::FACTORY_DESIGN_FILES
            .iter()
            .map(|(path, bytes)| (format!("{DESIGN_REL_DIR}/{path}"), *bytes)),
    )
    .0
}

/// A compiled kit file (`rel` inside the system folder), ignoring any workspace copy.
pub fn compiled(system: &str, rel: &str) -> Option<Vec<u8>> {
    let under = format!("{system}/{rel}");
    factory::FACTORY_DESIGN_FILES
        .iter()
        .find(|(path, _)| *path == under)
        .map(|(_, bytes)| bytes.to_vec())
}

/// `[design] system` of the workspace's `prism.config.toml` (`prism` when there is no file, no
/// section, or the configuration does not load; `none` when the section is invalid, as for the
/// prompts).
pub fn configured_system(workspace_root: &Path) -> String {
    /// Only the `[design]` section: the rest of the configuration is not this module's business.
    #[derive(serde::Deserialize, Default)]
    struct OnlyDesign {
        #[serde(default)]
        design: Option<DesignConfig>,
    }
    let parsed = std::fs::read_to_string(workspace_root.join("prism.config.toml"))
        .ok()
        .and_then(|text| toml::from_str::<OnlyDesign>(&text).ok())
        .unwrap_or_default();
    let design = parsed.design.unwrap_or_default();
    if design.problem().is_some() {
        return DESIGN_SYSTEM_NONE.to_string();
    }
    design.system.trim().to_string()
}

/// A kit file of design system `system` (`prism`): the workspace's copy first (the user may have
/// edited it), then the compiled one. `rel` is the path inside the system folder.
pub fn read(workspace_root: &Path, system: &str, rel: &str) -> Option<Vec<u8>> {
    let under = format!("{system}/{rel}");
    if let Ok(bytes) = std::fs::read(workspace_root.join(DESIGN_REL_DIR).join(&under)) {
        if !bytes.iter().all(u8::is_ascii_whitespace) {
            return Some(bytes);
        }
    }
    factory::FACTORY_DESIGN_FILES
        .iter()
        .find(|(path, _)| *path == under)
        .map(|(_, bytes)| bytes.to_vec())
}

/// The three values the prompt templates read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignContext {
    /// Path of the guide, relative to the checkout (absolute only for the workspace copy of
    /// PRISM's guide when the checkout lacks one). Empty: no UI guidance.
    pub guide: String,
    /// The guide is PRISM's, so its rule ids exist.
    pub prism: bool,
    /// Reviews include the phone-width pass (never on without a guide).
    pub phone: bool,
    /// A problem worth one warning (a `[design]` path that names no file).
    pub warning: Option<String>,
}

impl DesignContext {
    /// No UI guidance.
    pub fn none() -> Self {
        Self::default()
    }

    /// Set `design_guide`, `design_prism` and `design_phone`: the only place that names them.
    pub fn apply(&self, data: Data) -> Data {
        data.set("design_guide", self.guide.clone())
            .flag("design_prism", self.prism)
            .flag("design_phone", self.phone)
    }

    /// The same context for a project of `domain_profile`: empty unless it is a graphical app.
    pub fn for_profile(&self, domain_profile: &str) -> Self {
        if domain_profile == UI_PROFILE {
            self.clone()
        } else {
            Self::none()
        }
    }

    /// The same context with the guide the plan's `conventions.ui_guide` names (the scaffold
    /// copies it into the project, so it does not exist in the workspace yet). PRISM's guide only.
    pub fn with_planned_guide(&self, ui_guide: &str) -> Self {
        let mut next = self.clone();
        if self.prism && !ui_guide.trim().is_empty() {
            next.guide = ui_guide.trim().to_string();
        }
        next
    }

    /// [`DesignContext::apply`], and report a warning once per run.
    pub fn apply_reporting(&self, workspace_root: &Path, data: Data) -> Data {
        if let Some(warning) = &self.warning {
            crate::prompts::report_problem(workspace_root, "prism.config.toml", warning);
        }
        self.apply(data)
    }
}

fn exists_in(base: &Path, rel: &str) -> bool {
    !rel.trim().is_empty() && base.join(rel).is_file()
}

/// The workspace-relative path of PRISM's guide.
fn prism_guide_rel() -> String {
    format!("{DESIGN_REL_DIR}/{PRISM_SYSTEM_DIR}/{GUIDE_FILE}")
}

fn resolve(
    config: &DesignConfig,
    conventions_ui_guide: &str,
    checkout: &Path,
    workspace_root: &Path,
) -> DesignContext {
    let system = config.system.trim();
    if system == DESIGN_SYSTEM_NONE || config.problem().is_some() {
        return DesignContext::none();
    }
    if system != DESIGN_SYSTEM_PRISM {
        if exists_in(checkout, system) {
            return DesignContext {
                guide: system.to_string(),
                prism: false,
                phone: config.phone,
                warning: None,
            };
        }
        return DesignContext {
            warning: Some(format!(
                "[design] system names '{system}', which is not a file in the checkout; agents get no UI guide"
            )),
            ..DesignContext::none()
        };
    }
    let guide = if exists_in(checkout, conventions_ui_guide.trim()) {
        conventions_ui_guide.trim().to_string()
    } else if exists_in(checkout, &prism_guide_rel()) {
        prism_guide_rel()
    } else if exists_in(workspace_root, &prism_guide_rel()) {
        // Not committed to the checkout (yet): point at the workspace copy.
        workspace_root
            .join(prism_guide_rel())
            .to_string_lossy()
            .into_owned()
    } else {
        return DesignContext::none();
    };
    DesignContext {
        guide,
        prism: true,
        phone: config.phone,
        warning: None,
    }
}

/// The context for an agent that works in `checkout` (a worktree or the project) on a project of
/// `domain_profile`. `conventions_ui_guide` is the plan's `conventions.ui_guide`.
///
/// 1. A profile other than `ui_ux_app`, or `system = "none"`: empty.
/// 2. `system` is a path: that path when the file exists in the checkout, else empty and a
///    warning.
/// 3. `system = "prism"` (also the default when `[design]` is missing): the plan's
///    `conventions.ui_guide` when that file exists in the checkout, else PRISM's guide in
///    `.prism/design/prism/`, else empty. Rule ids exist.
/// 4. `phone` is `[design].phone` once there is a guide.
pub fn context(
    config: &DesignConfig,
    conventions_ui_guide: &str,
    domain_profile: &str,
    checkout: &Path,
    workspace_root: &Path,
) -> DesignContext {
    if domain_profile != UI_PROFILE {
        return DesignContext::none();
    }
    resolve(config, conventions_ui_guide, checkout, workspace_root)
}

/// The context for the two plan prompts, which run before any checkout exists: the same
/// resolution against the workspace, without the profile test (the planner is choosing the
/// profile in that very reply).
pub fn context_for_planning(config: &DesignConfig, workspace_root: &Path) -> DesignContext {
    resolve(config, "", workspace_root, workspace_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = crate::test_tmp::registered(format!(
            "prism-design-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(base: &Path, rel: &str) {
        let p = base.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "# guide\n").unwrap();
    }

    fn cfg(system: &str, phone: bool) -> DesignConfig {
        DesignConfig {
            system: system.into(),
            phone,
        }
    }

    #[test]
    fn a_profile_that_is_not_a_graphical_app_gets_nothing() {
        let d = dir("profile");
        touch(&d, ".prism/design/prism/ui-guide.md");
        let c = context(&DesignConfig::default(), "", "cli_script", &d, &d);
        assert_eq!(c, DesignContext::none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn none_switches_everything_off() {
        let d = dir("none");
        touch(&d, ".prism/design/prism/ui-guide.md");
        let c = context(&cfg("none", true), "", UI_PROFILE, &d, &d);
        assert_eq!(c, DesignContext::none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_path_is_used_when_the_file_exists_and_warns_when_it_does_not() {
        let d = dir("path");
        let missing = context(&cfg("docs/ds.md", true), "", UI_PROFILE, &d, &d);
        assert!(missing.guide.is_empty() && !missing.prism && !missing.phone);
        assert!(missing.warning.is_some());
        touch(&d, "docs/ds.md");
        let c = context(
            &cfg("docs/ds.md", true),
            "docs/ui-guide.md",
            UI_PROFILE,
            &d,
            &d,
        );
        assert_eq!(c.guide, "docs/ds.md");
        assert!(!c.prism && c.phone && c.warning.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn prism_prefers_the_plans_guide_then_the_kit_copy_then_nothing() {
        let d = dir("prism");
        assert_eq!(
            context(&DesignConfig::default(), "", UI_PROFILE, &d, &d),
            DesignContext::none()
        );
        touch(&d, ".prism/design/prism/ui-guide.md");
        let kit = context(
            &DesignConfig::default(),
            "docs/ui-guide.md",
            UI_PROFILE,
            &d,
            &d,
        );
        assert_eq!(kit.guide, ".prism/design/prism/ui-guide.md");
        assert!(kit.prism && kit.phone);
        touch(&d, "docs/ui-guide.md");
        let plan = context(
            &DesignConfig::default(),
            "docs/ui-guide.md",
            UI_PROFILE,
            &d,
            &d,
        );
        assert_eq!(plan.guide, "docs/ui-guide.md");
        let no_phone = context(&cfg("prism", false), "", UI_PROFILE, &d, &d);
        assert!(no_phone.prism && !no_phone.phone);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_checkout_without_the_guide_points_at_the_workspace_copy() {
        let ws = dir("ws");
        let wt = dir("wt");
        touch(&ws, ".prism/design/prism/ui-guide.md");
        let c = context(&DesignConfig::default(), "", UI_PROFILE, &wt, &ws);
        assert!(Path::new(&c.guide).is_absolute() && c.guide.ends_with("ui-guide.md"));
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&wt);
    }

    #[test]
    fn planning_ignores_the_profile() {
        let d = dir("planning");
        touch(&d, ".prism/design/prism/ui-guide.md");
        let c = context_for_planning(&DesignConfig::default(), &d);
        assert!(c.prism && !c.guide.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_compiled_kit_is_the_fallback_for_read() {
        let d = dir("read");
        let bytes = read(&d, "prism", "tokens.css").expect("compiled");
        assert!(!bytes.is_empty());
        std::fs::create_dir_all(d.join(".prism/design/prism")).unwrap();
        std::fs::write(d.join(".prism/design/prism/tokens.css"), "mine").unwrap();
        assert_eq!(read(&d, "prism", "tokens.css").unwrap(), b"mine");
        assert!(read(&d, "prism", "nope.css").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
