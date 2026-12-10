//! What the user wants monitored. Anything outside the scope is dropped before it is stored:
//! agents switched off, subagents switched off, excluded projects (folders), excluded models
//! and muted sessions. Already-recorded data is kept until the user removes it explicitly.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// Agent ids (`claude-code`, `codex`, …) not monitored at all.
    #[serde(default)]
    pub agents_off: BTreeSet<String>,
    /// `<agent>/<subagent>` pairs, e.g. `claude-code/Explore`.
    #[serde(default)]
    pub subagents_off: BTreeSet<String>,
    /// Folders: sessions whose working directory is this folder or inside it are not monitored.
    #[serde(default)]
    pub projects_off: BTreeSet<String>,
    /// Exact model ids, e.g. `claude-haiku-5-5`.
    #[serde(default)]
    pub models_off: BTreeSet<String>,
    /// Sessions the user muted: nothing new is recorded for them.
    #[serde(default)]
    pub sessions_muted: BTreeSet<String>,
    /// Per-project rules, keyed by folder: agents and subagents switched off only inside that
    /// folder (and everything below it). They add to the global rules above.
    #[serde(default)]
    pub project_rules: BTreeMap<String, ProjectRules>,
}

/// What is switched off inside one project folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRules {
    /// Agent ids.
    #[serde(default)]
    pub agents_off: BTreeSet<String>,
    /// `<agent>/<subagent>` pairs.
    #[serde(default)]
    pub subagents_off: BTreeSet<String>,
}

impl ProjectRules {
    pub fn is_empty(&self) -> bool {
        self.agents_off.is_empty() && self.subagents_off.is_empty()
    }
}

/// One kind of scope entry, as used by the settings API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Agent,
    Subagent,
    Project,
    Model,
    Session,
}

impl Scope {
    pub fn subagent_key(agent: &str, name: &str) -> String {
        format!("{agent}/{name}")
    }

    fn set_mut(&mut self, kind: ScopeKind) -> &mut BTreeSet<String> {
        match kind {
            ScopeKind::Agent => &mut self.agents_off,
            ScopeKind::Subagent => &mut self.subagents_off,
            ScopeKind::Project => &mut self.projects_off,
            ScopeKind::Model => &mut self.models_off,
            ScopeKind::Session => &mut self.sessions_muted,
        }
    }

    /// Include (`monitored = true`) or exclude a value. Projects are normalized (no trailing slash).
    pub fn set(&mut self, kind: ScopeKind, value: &str, monitored: bool) {
        let v = if kind == ScopeKind::Project {
            normalize_dir(value)
        } else {
            value.to_owned()
        };
        if v.is_empty() {
            return;
        }
        let set = self.set_mut(kind);
        if monitored {
            set.remove(&v);
        } else {
            set.insert(v);
        }
    }

    /// Switch an agent or subagent off (or back on) inside one project folder only.
    /// Other kinds have no per-project form and are ignored.
    pub fn set_in_project(&mut self, project: &str, kind: ScopeKind, value: &str, monitored: bool) {
        let project = normalize_dir(project);
        if project.is_empty() || value.is_empty() {
            return;
        }
        let rules = self.project_rules.entry(project.clone()).or_default();
        let set = match kind {
            ScopeKind::Agent => &mut rules.agents_off,
            ScopeKind::Subagent => &mut rules.subagents_off,
            _ => return,
        };
        if monitored {
            set.remove(value);
        } else {
            set.insert(value.to_owned());
        }
        if rules.is_empty() {
            self.project_rules.remove(&project);
        }
    }

    /// Rules of every project folder that contains `cwd` (a folder and its parents can both
    /// have rules; all of them apply).
    pub fn rules_for<'a>(&'a self, cwd: &str) -> impl Iterator<Item = &'a ProjectRules> + 'a {
        let cwd = normalize_dir(cwd);
        self.project_rules
            .iter()
            .filter(move |(p, _)| in_folder(&cwd, p))
            .map(|(_, r)| r)
    }

    /// Whether `agent` is monitored in the folder `cwd` (globally on and not off there).
    pub fn agent_on_in(&self, agent: &str, cwd: Option<&str>) -> bool {
        self.agent_on(agent)
            && !cwd.is_some_and(|c| self.rules_for(c).any(|r| r.agents_off.contains(agent)))
    }

    /// Whether a subagent is monitored in the folder `cwd`.
    pub fn subagent_on_in(&self, agent: &str, name: &str, cwd: Option<&str>) -> bool {
        let key = Self::subagent_key(agent, name);
        !self.subagents_off.contains(&key)
            && !cwd.is_some_and(|c| self.rules_for(c).any(|r| r.subagents_off.contains(&key)))
    }

    pub fn agent_on(&self, agent: &str) -> bool {
        !self.agents_off.contains(agent)
    }

    pub fn project_excluded(&self, cwd: &str) -> bool {
        let cwd = normalize_dir(cwd);
        self.projects_off.iter().any(|p| in_folder(&cwd, p))
    }

    /// Whether a session should be recorded, given what is known about it so far.
    pub fn session_on(
        &self,
        id: &str,
        agent: &str,
        cwd: Option<&str>,
        model: Option<&str>,
    ) -> bool {
        self.agent_on_in(agent, cwd)
            && !self.sessions_muted.contains(id)
            && !cwd.is_some_and(|c| self.project_excluded(c))
            && !model.is_some_and(|m| self.models_off.contains(m))
    }

    pub fn subagent_on(&self, agent: &str, name: &str) -> bool {
        !self
            .subagents_off
            .contains(&Self::subagent_key(agent, name))
    }
}

/// `cwd` is the folder `dir` or inside it (both normalized).
fn in_folder(cwd: &str, dir: &str) -> bool {
    cwd == dir
        || cwd
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

pub fn normalize_dir(p: &str) -> String {
    let t = p.trim();
    let t = t.trim_end_matches(['/', '\\']);
    if t.is_empty() && p.trim().starts_with('/') {
        "/".to_owned()
    } else {
        t.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_match_folder_and_children_only() {
        let mut s = Scope::default();
        s.set(ScopeKind::Project, "/work/client/", false);
        assert!(s.project_excluded("/work/client"));
        assert!(s.project_excluded("/work/client/app"));
        assert!(!s.project_excluded("/work/client-other"));
        assert!(!s.project_excluded("/work"));
        s.set(ScopeKind::Project, "/work/client", true);
        assert!(!s.project_excluded("/work/client/app"));
    }

    #[test]
    fn project_rules_apply_inside_the_folder_only() {
        let mut s = Scope::default();
        s.set_in_project(
            "/work/shop/",
            ScopeKind::Subagent,
            "claude-code/Explore",
            false,
        );
        s.set_in_project("/work/shop", ScopeKind::Agent, "codex", false);
        assert!(!s.subagent_on_in("claude-code", "Explore", Some("/work/shop/web")));
        assert!(s.subagent_on_in("claude-code", "Explore", Some("/work/blog")));
        assert!(s.subagent_on_in("claude-code", "Explore", None));
        assert!(!s.session_on("s1", "codex", Some("/work/shop"), None));
        assert!(s.session_on("s1", "codex", Some("/work/shopping"), None));
        assert!(s.session_on("s1", "claude-code", Some("/work/shop"), None));
        // Switching both back on drops the empty project entry.
        s.set_in_project(
            "/work/shop",
            ScopeKind::Subagent,
            "claude-code/Explore",
            true,
        );
        s.set_in_project("/work/shop", ScopeKind::Agent, "codex", true);
        assert!(s.project_rules.is_empty());
        // Global off still wins.
        s.set(ScopeKind::Subagent, "claude-code/Plan", false);
        assert!(!s.subagent_on_in("claude-code", "Plan", Some("/work/shop")));
    }

    #[test]
    fn session_rules() {
        let mut s = Scope::default();
        s.set(ScopeKind::Model, "haiku", false);
        s.set(ScopeKind::Session, "s9", false);
        s.set(ScopeKind::Agent, "codex", false);
        s.set(ScopeKind::Subagent, "claude-code/Explore", false);
        assert!(s.session_on("s1", "claude-code", Some("/p"), Some("opus")));
        assert!(!s.session_on("s1", "claude-code", None, Some("haiku")));
        assert!(!s.session_on("s9", "claude-code", None, None));
        assert!(!s.session_on("s1", "codex", None, None));
        assert!(!s.subagent_on("claude-code", "Explore"));
        assert!(s.subagent_on("claude-code", "Plan"));
        assert!(s.subagent_on("codex", "Explore"));
    }
}
