//! Domain-aware planning: which domain and flow a ticket belongs to, and what a pack adds to the
//! planner's and the interview's prompts.
//!
//! **Assignment.** A rule is a file glob with a domain (the pack id) and optionally a flow. The
//! rules come from the `globs` of the flows each used pack declares in `describe`, and from the
//! project's `[domains."<glob>"]` table, which wins over every pack rule. For one path the most
//! specific matching glob wins (more literal characters beats fewer). A ticket's owned paths
//! must all land in one domain; a ticket that spans two is rejected. Paths no rule matches do
//! not count (a README is not a domain). A matching rule's flow replaces whatever flow the
//! planner wrote, so the globs, not a model's guess, decide.
//!
//! **Prompts.** A pack's planner fragment and layer vocabulary are appended to the planner's
//! guidance; its interview fragment goes to the discovery chat. Both are markdown files inside the
//! pack, read at every dispatch.

use crate::config::PrismConfig;
use crate::dag::TicketDag;
use crate::packs;
use prism_pack_sdk::Describe;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    glob: String,
    domain: String,
    flow: Option<String>,
    from_config: bool,
}

/// The result of looking at a ticket's owned paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classified {
    /// No path matches a rule: the ticket is ordinary work.
    None,
    One {
        domain: String,
        flow: Option<String>,
    },
    /// The paths belong to these domains (two or more).
    Spans(Vec<String>),
}

/// The domain rules of a project and the flows it has.
#[derive(Debug, Clone, Default)]
pub struct DomainMap {
    rules: Vec<Rule>,
    flows: BTreeSet<String>,
}

/// How specific a glob is: its literal characters.
pub fn specificity(glob: &str) -> usize {
    glob.chars()
        .filter(|c| !matches!(c, '*' | '?' | '/'))
        .count()
}

fn path_matches(glob: &str, path: &str) -> bool {
    let path = path.trim().trim_start_matches("./");
    crate::real_app::glob_matches(glob, path)
        || crate::real_app::glob_matches(glob, &format!("{}/x", path.trim_end_matches('/')))
}

impl DomainMap {
    /// The rules of `config` and of the packs it uses (each described when approved).
    pub fn build(workspace_root: &Path, config: &PrismConfig) -> Self {
        let described: Vec<Describe> = crate::pack_run::used_packs(config)
            .iter()
            .filter_map(|id| crate::pack_run::describe_for(workspace_root, id))
            .collect();
        Self::from_parts(config, &described)
    }

    /// [`DomainMap::build`] with the pack descriptions given.
    pub fn from_parts(config: &PrismConfig, described: &[Describe]) -> Self {
        let mut rules = Vec::new();
        for (glob, rule) in &config.domains {
            rules.push(Rule {
                glob: glob.clone(),
                domain: rule.domain.clone(),
                flow: rule.flow.clone().filter(|f| !f.trim().is_empty()),
                from_config: true,
            });
        }
        for d in described {
            // `[domains]` of the manifest: `owned_paths` maps a flow to its globs (`<block>` is any
            // one folder name); `globs` are files of the domain whatever the flow, which run the
            // pack's default flow.
            if let Some(decl) = &d.domains {
                let anon = |glob: &str| {
                    let mut out = String::new();
                    let mut skipping = false;
                    for c in glob.chars() {
                        match c {
                            '<' => {
                                skipping = true;
                                out.push('*');
                            }
                            '>' => skipping = false,
                            _ if skipping => {}
                            c => out.push(c),
                        }
                    }
                    out
                };
                let default_flow = d.flows.iter().find(|f| f.default).map(|f| f.id.clone());
                for glob in &decl.globs {
                    rules.push(Rule {
                        glob: anon(glob),
                        domain: d.id.clone(),
                        flow: default_flow.clone(),
                        from_config: false,
                    });
                }
                for (flow, globs) in &decl.owned_paths {
                    for glob in globs {
                        rules.push(Rule {
                            glob: anon(glob),
                            domain: d.id.clone(),
                            flow: Some(flow.clone()),
                            from_config: false,
                        });
                    }
                }
            }
            for flow in &d.flows {
                let domain = if flow.domain.trim().is_empty() {
                    d.id.clone()
                } else {
                    flow.domain.clone()
                };
                for glob in &flow.globs {
                    rules.push(Rule {
                        glob: glob.clone(),
                        domain: domain.clone(),
                        flow: Some(flow.id.clone()),
                        from_config: false,
                    });
                }
            }
        }
        Self {
            rules,
            flows: config.state_machines.flows.keys().cloned().collect(),
        }
    }

    /// The rule of the most specific glob that matches `path`; a `[domains]` rule beats a pack's.
    fn resolve(&self, path: &str) -> Option<&Rule> {
        self.rules
            .iter()
            .filter(|r| path_matches(&r.glob, path))
            .max_by_key(|r| (r.from_config, specificity(&r.glob)))
    }

    pub fn classify(&self, paths: &[String]) -> Classified {
        let mut found: Vec<(&str, Option<&str>)> = Vec::new();
        for path in paths {
            if let Some(rule) = self.resolve(path) {
                let entry = (rule.domain.as_str(), rule.flow.as_deref());
                if !found.contains(&entry) {
                    found.push(entry);
                }
            }
        }
        let mut domains: Vec<&str> = found.iter().map(|(d, _)| *d).collect();
        domains.dedup();
        let distinct: BTreeSet<&str> = domains.iter().copied().collect();
        match (distinct.len(), found.first()) {
            (0, _) => Classified::None,
            (1, Some((domain, _))) => {
                // Several flows of one domain: the first path's rule decides.
                Classified::One {
                    domain: (*domain).to_string(),
                    flow: found.first().and_then(|(_, f)| f.map(str::to_string)),
                }
            }
            _ => Classified::Spans(distinct.into_iter().map(str::to_string).collect()),
        }
    }

    /// Whether `flow` is a configured flow.
    pub fn knows_flow(&self, flow: &str) -> bool {
        self.flows.contains(flow)
    }

    /// Set `domain` and `flow` on every ticket from its owned paths, and check every flow named.
    /// `Err` holds one plain sentence per ticket that cannot be planned.
    pub fn assign(&self, dag: &mut TicketDag) -> Result<(), Vec<String>> {
        let mut problems = Vec::new();
        for ticket in &mut dag.tickets {
            match self.classify(&ticket.owned_paths) {
                Classified::None => {}
                Classified::One { domain, flow } => {
                    ticket.domain = Some(domain);
                    if flow.is_some() {
                        ticket.flow = flow;
                    }
                }
                Classified::Spans(domains) => problems.push(format!(
                    "ticket {} spans the domains {} (its owned paths belong to more than one); split it so each ticket stays in one domain",
                    ticket.id,
                    domains.join(" and ")
                )),
            }
            if let Some(flow) = ticket
                .flow
                .as_deref()
                .map(str::trim)
                .filter(|f| !f.is_empty())
            {
                if !self.knows_flow(flow) {
                    problems.push(format!(
                        "ticket {} names the flow `{flow}`, which is not configured",
                        ticket.id
                    ));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }
}

/// A markdown file named by a pack, read from inside its folder; empty when absent or unsafe.
fn fragment(pack_dir: &Path, rel: &str) -> String {
    if rel.trim().is_empty() || !packs::is_inside_pack(rel) {
        return String::new();
    }
    std::fs::read_to_string(pack_dir.join(rel.replace('\\', "/")))
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

fn pack_dir(workspace_root: &Path, id: &str) -> Option<std::path::PathBuf> {
    packs::discover_standard(Some(workspace_root))
        .get(id)
        .map(|p| p.dir.clone())
}

/// What the used packs add to the planner's guidance: each planner fragment, then one line with
/// the layer vocabulary. Empty with no pack in use.
pub fn planner_extra(workspace_root: &Path, config: &PrismConfig) -> String {
    let mut parts = Vec::new();
    for id in crate::pack_run::used_packs(config) {
        let Some(d) = crate::pack_run::describe_for(workspace_root, &id) else {
            continue;
        };
        if let Some(dir) = pack_dir(workspace_root, &id) {
            for rel in d.planner_fragments() {
                let text = fragment(&dir, &rel);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
        }
        let names = d.layer_names();
        let layers: Vec<&str> = names
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        if !layers.is_empty() {
            parts.push(format!(
                "Layers of the {id} domain (use them in `layers_impacted` for its slices): {}.",
                layers.join(", ")
            ));
        }
    }
    parts.join("\n\n")
}

/// What the used packs add to the discovery interview. Empty with no pack in use.
pub fn interview_extra(workspace_root: &Path, config: &PrismConfig) -> String {
    let mut parts = Vec::new();
    for id in crate::pack_run::used_packs(config) {
        let Some(d) = crate::pack_run::describe_for(workspace_root, &id) else {
            continue;
        };
        if let Some(dir) = pack_dir(workspace_root, &id) {
            for rel in d.interview_fragments() {
                let text = fragment(&dir, &rel);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
        }
    }
    parts.join("\n\n")
}
