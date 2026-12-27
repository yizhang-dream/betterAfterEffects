//! Agent identity and permission levels.

use std::fmt;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use bae_model::{AuthorId, SublayerId};
use parking_lot::Mutex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What an agent may write (ARCHITECTURE §10: three levels).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    /// Queries and renders only; every command is refused.
    ReadOnly,
    /// Commands may only write the agent's own sublayers (`agent/<name>` and below).
    #[default]
    OwnLayer,
    /// Commands may write any sublayer. Edits still default to the proposal layer.
    AnyLayer,
}

impl Permission {
    pub const ALL: [Permission; 3] = [
        Permission::ReadOnly,
        Permission::OwnLayer,
        Permission::AnyLayer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Permission::ReadOnly => "read-only",
            Permission::OwnLayer => "own-layer",
            Permission::AnyLayer => "any-layer",
        }
    }

    /// Whether commands may run at all.
    pub fn can_write(self) -> bool {
        self != Permission::ReadOnly
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Permission {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "read-only" | "readonly" | "ro" => Ok(Permission::ReadOnly),
            "own-layer" | "own" => Ok(Permission::OwnLayer),
            "any-layer" | "any" => Ok(Permission::AnyLayer),
            _ => Err(format!(
                "unknown permission {s:?} (expected read-only, own-layer or any-layer)"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "invalid agent name {0:?}: use 1-64 ASCII letters, digits, '_' or '-', not starting with '-'"
)]
pub struct InvalidAgentName(pub String);

/// An agent collaborator: its name, author ID (`agent:<name>`, used for undo and
/// history) and proposal sublayer (`agent/<name>` in lower case: `Claude` and
/// `claude` would be one folder on macOS and Windows anyway, so two machines
/// naming their agent either way share one proposal layer instead of making
/// two whose files clash; `docs/spec/sync.md` 4.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentIdentity {
    name: String,
    author: AuthorId,
    proposal_layer: SublayerId,
}

const MAX_NAME: usize = 64;

impl AgentIdentity {
    pub fn new(name: &str) -> Result<Self, InvalidAgentName> {
        let valid = !name.is_empty()
            && name.len() <= MAX_NAME
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid {
            return Err(InvalidAgentName(name.to_owned()));
        }
        let bad = || InvalidAgentName(name.to_owned());
        Ok(AgentIdentity {
            name: name.to_owned(),
            author: AuthorId::new(&format!("agent:{name}")).map_err(|_| bad())?,
            proposal_layer: SublayerId::new(&format!("agent/{}", name.to_ascii_lowercase()))
                .map_err(|_| bad())?,
        })
    }

    /// Derive an identity from a free-form client name (e.g. MCP `clientInfo.name`
    /// "Claude Code" → `claude-code`). Falls back to `agent`.
    pub fn from_client_name(raw: &str) -> Self {
        let mut name = String::new();
        for c in raw.trim().chars() {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_alphanumeric() || c == '_' {
                name.push(c);
            } else if !name.is_empty() && !name.ends_with('-') {
                name.push('-');
            }
            if name.len() >= MAX_NAME {
                break;
            }
        }
        let name = name.trim_matches('-');
        AgentIdentity::new(name).unwrap_or_else(|_| AgentIdentity::new("agent").expect("valid"))
    }

    /// The `n`th of this name: `claude-code-2`.
    fn numbered(&self, n: usize) -> Self {
        let end = format!("-{n}");
        let name = &self.name[..self.name.len().min(MAX_NAME - end.len())];
        AgentIdentity::new(&format!("{name}{end}")).expect("valid as before")
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn author(&self) -> &AuthorId {
        &self.author
    }

    /// The sublayer this agent writes to by default.
    pub fn proposal_layer(&self) -> &SublayerId {
        &self.proposal_layer
    }

    /// Whether `id` is one of this agent's own sublayers (`agent/<name>` or
    /// below), whatever the case of the name: an earlier version made
    /// `agent/Claude` for an agent named `Claude`.
    pub fn owns(&self, id: &SublayerId) -> bool {
        let own = self.proposal_layer.as_str();
        let id = id.as_str();
        id.get(..own.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(own))
            && (id.len() == own.len() || id.as_bytes()[own.len()] == b'/')
    }
}

/// The names agents have at the moment. Two of one name would be one author with
/// one undo stack, writing one sublayer: the second gets a number.
#[derive(Clone, Debug, Default)]
pub struct AgentNames {
    /// The proposal sublayer of each in this program.
    taken: Arc<Mutex<Vec<SublayerId>>>,
    /// Where the programs on this computer that have the same project open mark
    /// theirs.
    folder: Option<PathBuf>,
}

/// A name in use, free again when this is dropped.
#[derive(Debug)]
pub struct NameInUse {
    names: AgentNames,
    of: SublayerId,
    /// Locked as long as the program runs, however it ends.
    _marked: Option<File>,
}

impl AgentNames {
    /// Names that are apart from those of other programs, too, by files in `folder`.
    pub fn in_folder(folder: PathBuf) -> Self {
        AgentNames {
            taken: Arc::default(),
            folder: Some(folder),
        }
    }

    /// `want`, or with a number the first of its name that nobody has here or, for
    /// `project`, in another program, and that `free` says yes to.
    pub fn take(
        &self,
        want: &AgentIdentity,
        project: Option<&Path>,
        free: impl Fn(&AgentIdentity) -> bool,
    ) -> (AgentIdentity, NameInUse) {
        let mut n = 1;
        loop {
            let agent = match n {
                1 => want.clone(),
                n => want.numbered(n),
            };
            // (Whatever the reason, a hundred agents of one name are not told apart.)
            if (n > 100 || free(&agent))
                && let Some(name) = self.mark(&agent, project, n > 100)
            {
                return (agent, name);
            }
            n += 1;
        }
    }

    fn mark(
        &self,
        agent: &AgentIdentity,
        project: Option<&Path>,
        anyway: bool,
    ) -> Option<NameInUse> {
        let of = agent.proposal_layer().clone();
        let mut taken = self.taken.lock();
        if !anyway && taken.contains(&of) {
            return None;
        }
        let marked = match self.folder.as_deref().zip(project).filter(|_| !anyway) {
            Some((folder, project)) => match lock_file(folder, project, agent) {
                Ok(file) => Some(file),
                Err(TryLockError::WouldBlock) => return None,
                // (Without a place for it, only the agents of this program are told apart.)
                Err(TryLockError::Error(_)) => None,
            },
            None => None,
        };
        taken.push(of.clone());
        let names = self.clone();
        Some(NameInUse {
            names,
            of,
            _marked: marked,
        })
    }
}

/// The file that is locked while an agent of this name works on `project`.
fn lock_file(folder: &Path, project: &Path, agent: &AgentIdentity) -> Result<File, TryLockError> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    project
        .canonicalize()
        .unwrap_or_else(|_| project.to_owned())
        .hash(&mut hash);
    let name = agent.name().to_ascii_lowercase();
    let file = folder.join(format!("{:016x}-{name}.lock", hash.finish()));
    let opened = std::fs::create_dir_all(folder).and_then(|()| File::create(file));
    let file = opened.map_err(TryLockError::Error)?;
    file.try_lock()?;
    Ok(file)
}

impl Drop for NameInUse {
    fn drop(&mut self) {
        let mut taken = self.names.taken.lock();
        if let Some(at) = taken.iter().position(|of| *of == self.of) {
            taken.swap_remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_of_a_name_gets_a_number() {
        let names = AgentNames::default();
        let claude = AgentIdentity::new("claude-code").unwrap();
        let any = |_: &AgentIdentity| true;
        let (a, first) = names.take(&claude, None, any);
        let (b, _second) = names.take(&claude, None, any);
        let (c, _third) = names.take(&claude, None, any);
        assert_eq!(
            [a.name(), b.name(), c.name()],
            ["claude-code", "claude-code-2", "claude-code-3"]
        );
        assert_eq!(b.author().as_str(), "agent:claude-code-2");
        assert_eq!(b.proposal_layer().as_str(), "agent/claude-code-2");
        // Of the same layer: `Claude-Code` would write `agent/claude-code`, too.
        let same = AgentIdentity::new("Claude-Code").unwrap();
        let (same, _name) = names.take(&same, None, any);
        assert_eq!(same.name(), "Claude-Code-4");
        // One that has gone leaves its name.
        drop(first);
        let (again, _name) = names.take(&claude, None, any);
        assert_eq!(again.name(), "claude-code");
        // Somebody elsewhere has one of them.
        let elsewhere = |a: &AgentIdentity| a.name() != "codex";
        let codex = AgentIdentity::new("codex").unwrap();
        assert_eq!(names.take(&codex, None, elsewhere).0.name(), "codex-2");
        // A long one is cut for the number.
        let long = AgentIdentity::new(&"x".repeat(64)).unwrap();
        let (_, _name) = names.take(&long, None, any);
        let (second, _name) = names.take(&long, None, any);
        assert_eq!(second.name(), format!("{}-2", "x".repeat(62)));
    }

    /// Two programs that have one project open: `bae mcp` twice.
    #[test]
    fn programs_tell_their_agents_apart() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = [0, 1].map(|_| AgentNames::in_folder(dir.path().join("agents")));
        let claude = AgentIdentity::new("claude-code").unwrap();
        let film = dir.path().join("film.bae");
        let any = |_: &AgentIdentity| true;
        let (a, first) = one.take(&claude, Some(&film), any);
        let (b, _second) = two.take(&claude, Some(&film), any);
        assert_eq!([a.name(), b.name()], ["claude-code", "claude-code-2"]);
        drop(first);
        let (c, _third) = two.take(&claude, Some(&film), any);
        assert_eq!(c.name(), "claude-code");
        // In another project it is the first.
        let other = dir.path().join("other.bae");
        assert_eq!(one.take(&claude, Some(&other), any).0.name(), "claude-code");
    }

    #[test]
    fn names() {
        let a = AgentIdentity::new("claude-01").unwrap();
        assert_eq!(a.author().as_str(), "agent:claude-01");
        assert_eq!(a.proposal_layer().as_str(), "agent/claude-01");
        for bad in ["", "-x", "a b", "a/b", "a.b", &"x".repeat(65)] {
            assert!(AgentIdentity::new(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            AgentIdentity::from_client_name("Claude Code").name(),
            "claude-code"
        );
        assert_eq!(
            AgentIdentity::from_client_name("  codex-mcp-client ").name(),
            "codex-mcp-client"
        );
        assert_eq!(AgentIdentity::from_client_name("你好").name(), "agent");
    }

    #[test]
    fn a_name_with_capitals_keeps_them_but_its_proposal_layer_is_lower_case() {
        let a = AgentIdentity::new("Claude").unwrap();
        assert_eq!(a.name(), "Claude");
        assert_eq!(a.author().as_str(), "agent:Claude");
        assert_eq!(a.proposal_layer().as_str(), "agent/claude");
        let id = |s: &str| SublayerId::new(s).unwrap();
        // Its layer from an earlier version, and the one of an agent named
        // `claude`: one folder on macOS and Windows, so one layer for both.
        for own in ["agent/Claude", "agent/claude", "agent/CLAUDE/shot010"] {
            assert!(a.owns(&id(own)), "{own}");
            assert!(
                AgentIdentity::new("claude").unwrap().owns(&id(own)),
                "{own}"
            );
        }
        assert!(!a.owns(&id("agent/claude2")));
        assert!(!a.owns(&id("agent/clau")));
    }

    #[test]
    fn ownership() {
        let a = AgentIdentity::new("claude").unwrap();
        let id = |s: &str| SublayerId::new(s).unwrap();
        assert!(a.owns(&id("agent/claude")));
        assert!(a.owns(&id("agent/claude/shot010")));
        assert!(!a.owns(&id("agent/claude2")));
        assert!(!a.owns(&id("agent/codex")));
        assert!(!a.owns(&id("root")));
    }

    #[test]
    fn permission_parse() {
        for p in Permission::ALL {
            assert_eq!(p.as_str().parse::<Permission>().unwrap(), p);
        }
        assert_eq!("read_only".parse::<Permission>(), Ok(Permission::ReadOnly));
        assert!("admin".parse::<Permission>().is_err());
    }
}
