//! `spelaionssh check`: a team folder validated as the repository's CI and a pre-commit hook
//! see it (ADR-014, TEAM-9). It reads the repository and nothing else: not the personal folder,
//! not a secret, not the keychain, and it needs no trust. So it runs anywhere, and it cannot
//! leak what it never reads.
//!
//! Errors: a file that does not load (an unknown field among them, so a server that tries to
//! turn agent access on fails here), a server whose network profile is missing or cannot be
//! used, a malformed variable, an invalid secret reference, a password written in a file or
//! inside a `cmd:`, a private key anywhere in the folder or named inside the repository, and an
//! `agents.toml` or a `tools.toml` in it (a server that tries to name a program fails as an
//! unknown field), and a snippet that does not load (ADR-031: an unknown field, keys or a
//! button among them, an unknown `${…}`, or a control character, a tab included, in its
//! line). Warnings, which `--strict` makes errors: a broken `known_hosts` line, a
//! guarded server with agent forwarding, and `legacy_algorithms` turned on.
//!
//! No message repeats a value that may be a secret: a password written by mistake is named,
//! never shown.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::clusters::{self, CLUSTERS_DIR, ClusterFile, ClusterState, check_cluster};
use crate::config::{RouteOutcome, check_server, texts_mut};
use crate::folder::{self, SERVERS_DIR, TEAM_DIR};
use crate::inherit::{Field, InheritedServer, inherit};
use crate::invalid::{ServerProblem, TunnelProblem};
use crate::model::{ServerFile, parse_folder, parse_server};
use crate::problem::FileProblem;
use crate::profiles::{self, ProfileFile, TUNNELS_DIR, find_profiles, route_of};
use crate::team_snippets::TEAM_SNIPPETS_DIR;
use crate::types::{TypesLayer, load_types, resolve_type};
use crate::vars::{self, Piece};
use crate::{ConnectionId, ConnectionKey, FolderRoot, NetworkOptions};

/// How much a finding weighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The folder must not be merged as it is.
    Error,
    /// Worth a look; an error with `--strict`.
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        })
    }
}

/// One thing `check` found, at a file and, when it is known, a line and column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub file: PathBuf,
    /// 1-based.
    pub line: Option<usize>,
    /// 1-based, in characters.
    pub column: Option<usize>,
    pub message: String,
}

impl Finding {
    fn from_problem(severity: Severity, problem: &FileProblem) -> Self {
        Finding {
            severity,
            file: problem.file.clone(),
            line: problem.line,
            column: problem.column,
            message: problem.message.clone(),
        }
    }

    /// A finding at `span` of `text` (the file's), or at the file alone without one.
    fn at(
        severity: Severity,
        file: &Path,
        text: Option<&str>,
        span: Option<Range<usize>>,
        message: impl Into<String>,
    ) -> Self {
        let mut finding = Finding {
            severity,
            file: file.to_path_buf(),
            line: None,
            column: None,
            message: message.into(),
        };
        if let (Some(text), Some(span)) = (text, span) {
            let before = text.get(..span.start.min(text.len())).unwrap_or(text);
            finding.line = Some(before.matches('\n').count() + 1);
            finding.column = Some(before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1);
        }
        finding
    }
}

impl fmt::Display for Finding {
    /// `<file>:<line>:<column>: <severity>: <message>`, as compilers write it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        write!(f, ": {}: {}", self.severity, self.message)
    }
}

/// What `check` found in one team folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// The `.spelaion/` directory checked.
    pub folder: PathBuf,
    /// Server files found, loaded or not.
    pub servers: usize,
    /// Network profiles found, loaded or not.
    pub profiles: usize,
    /// Cluster files found, loaded or not.
    pub clusters: usize,
    /// Snippet files found, loaded or not (ADR-031).
    pub snippets: usize,
    /// Sorted by file, line and column.
    pub findings: Vec<Finding>,
}

impl CheckReport {
    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }

    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }

    fn count(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == severity)
            .count()
    }

    /// Whether the check fails: on an error, and with `strict` on a warning too.
    pub fn fails(&self, strict: bool) -> bool {
        self.errors() > 0 || (strict && self.warnings() > 0)
    }
}

/// Why nothing was checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("{} has no team folder: there is no `.spelaion` directory in it", root.display())]
    NoTeamFolder { root: PathBuf },
}

/// The largest file read while looking for private keys: a key is a few kilobytes.
const LARGEST_FILE: u64 = 1024 * 1024;

/// Checks the team folder of the repository `root` (the directory that holds `.spelaion/`;
/// `.spelaion/` itself is taken too). Reads only files under `root`.
pub fn check_team_folder(root: &Path) -> Result<CheckReport, CheckError> {
    let (repository, team) = if root.join(TEAM_DIR).is_dir() {
        (root.to_path_buf(), root.join(TEAM_DIR))
    } else if root.file_name().is_some_and(|name| name == TEAM_DIR) && root.is_dir() {
        let parent = root
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        (parent, root.to_path_buf())
    } else {
        return Err(CheckError::NoTeamFolder {
            root: root.to_path_buf(),
        });
    };
    let mut check = Check {
        repository: repository.clone(),
        layer: FolderRoot::new(fs::canonicalize(&repository).unwrap_or(repository)),
        team: team.clone(),
        texts: BTreeMap::new(),
        findings: Vec::new(),
    };

    let found = folder::find_servers(&team.join(SERVERS_DIR));
    check.problems(Severity::Error, &found.problems);

    let mut folders = BTreeMap::new();
    for found_folder in found.folders {
        let loaded = found_folder.text.and_then(|text| {
            let parsed = parse_folder(&found_folder.file, &text);
            check.texts.insert(found_folder.file.clone(), text);
            parsed
        });
        match loaded {
            Ok(file) => {
                folders.insert(found_folder.path, (found_folder.file, Some(file)));
            }
            Err(problem) => {
                check.problems(Severity::Error, &[problem]);
                folders.insert(found_folder.path, (found_folder.file, None));
            }
        }
    }

    let (found_profiles, problems) = find_profiles(&team.join(TUNNELS_DIR));
    check.problems(Severity::Error, &problems);
    let profile_count = found_profiles.len();
    let mut profiles = BTreeMap::new();
    for profile in found_profiles {
        match profile.state {
            Ok(file) => {
                profiles.insert(profile.name, (profile.file, Some(file)));
            }
            Err(problem) => {
                check.problems(Severity::Error, &[problem]);
                profiles.insert(profile.name, (profile.file, None));
            }
        }
    }

    let types = load_types(&team, true);
    if let TypesLayer::Broken(problem) = &types {
        check.problems(Severity::Error, std::slice::from_ref(problem));
    }

    let server_count = found.servers.len();
    let server_ids: Vec<String> = found.servers.iter().map(|s| s.id.to_string()).collect();
    for server in found.servers {
        let loaded = server.text.and_then(|text| {
            let parsed = parse_server(&server.file, &text);
            check.texts.insert(server.file.clone(), text);
            parsed
        });
        let own = match loaded {
            Ok(own) => own,
            Err(problem) => {
                check.problems(Severity::Error, &[problem]);
                continue;
            }
        };
        // A folder file above that does not load is already an error; the server is checked
        // once it loads, since its defaults are unknown until then.
        let mut above = Vec::new();
        let mut complete = true;
        for path in folders_above(&server.id) {
            match folders.get(&path) {
                Some((file, Some(folder))) => above.push((file.as_path(), folder)),
                Some((_, None)) => complete = false,
                None => {}
            }
        }
        if !complete {
            continue;
        }
        let inherited = inherit(&server.file, &own, &above);
        let key = ConnectionKey::in_folder(check.layer.clone(), server.id);
        check.server(&key, &inherited, &profiles, &types);
    }

    let (found_clusters, problems) =
        clusters::find_clusters(Some(&check.layer), &team.join(CLUSTERS_DIR));
    check.problems(Severity::Error, &problems);
    let cluster_count = found_clusters.len();
    for entry in found_clusters {
        match entry.state {
            ClusterState::Loaded(cluster) => {
                check.cluster(&entry.key, &entry.file, &cluster, &types, &server_ids);
            }
            ClusterState::Broken(problem) => check.problems(Severity::Error, &[problem]),
            ClusterState::Unreachable => {}
        }
    }

    // A team snippet is checked whole when it is read: its fields, its line and its variables.
    // A server's values are checked against ADR-031's set when a line is sent, not here.
    let (found_snippets, problems) =
        crate::team_snippets::find_team_snippets(&check.layer, &team.join(TEAM_SNIPPETS_DIR));
    check.problems(Severity::Error, &problems);
    let snippet_count = found_snippets.len();
    for entry in found_snippets {
        if let Err(problem) = entry.state {
            check.problems(Severity::Error, &[problem]);
        }
    }

    check.known_hosts();
    check.walk_folder();

    let mut findings = check.findings;
    findings.sort_by(|a, b| {
        (&a.file, a.line, a.column, a.severity, &a.message)
            .cmp(&(&b.file, b.line, b.column, b.severity, &b.message))
    });
    findings.dedup();
    Ok(CheckReport {
        folder: team,
        servers: server_count,
        profiles: profile_count,
        clusters: cluster_count,
        snippets: snippet_count,
        findings,
    })
}

type Profiles = BTreeMap<String, (PathBuf, Option<ProfileFile>)>;

struct Check {
    /// The repository's root, as given.
    repository: PathBuf,
    /// Its canonical path, which names its keychain entries.
    layer: FolderRoot,
    /// Its `.spelaion/`.
    team: PathBuf,
    /// The text of each file read, to point at a line.
    texts: BTreeMap<PathBuf, String>,
    findings: Vec<Finding>,
}

impl Check {
    fn problems(&mut self, severity: Severity, problems: &[FileProblem]) {
        self.findings.extend(
            problems
                .iter()
                .map(|problem| Finding::from_problem(severity, problem)),
        );
    }

    /// A finding about `field`, at the line of the file its value came from.
    fn about(
        &mut self,
        severity: Severity,
        inherited: &InheritedServer,
        field: Option<&Field>,
        message: impl Into<String>,
    ) {
        let file = field
            .and_then(|field| inherited.origin(field))
            .unwrap_or_else(|| inherited.file())
            .to_path_buf();
        let text = self.texts.get(&file).map(String::as_str);
        let span = field.and_then(|field| text.and_then(|text| field_span(text, field)));
        self.findings
            .push(Finding::at(severity, &file, text, span, message));
    }

    fn server(
        &mut self,
        key: &ConnectionKey,
        inherited: &InheritedServer,
        profiles: &Profiles,
        types: &TypesLayer,
    ) {
        // Variables: each text must be well formed. The check then goes on with a stand-in
        // for each, since their values are each person's; a type or a profile named by one is
        // not known here.
        let mut stand_in = inherited.server().clone();
        let mut unknown = Vec::new();
        let mut malformed = Vec::new();
        for (field, text) in texts_mut(&mut stand_in) {
            match vars::parse(text) {
                Ok(pieces) => {
                    let has_variables = pieces
                        .iter()
                        .any(|piece| matches!(piece, Piece::User(_) | Piece::Env(_)));
                    if has_variables {
                        unknown.push(field.clone());
                        *text = with_stand_ins(&pieces);
                    }
                }
                Err(error) => malformed.push((field.clone(), error)),
            }
        }
        for (field, error) in &malformed {
            self.about(
                Severity::Error,
                inherited,
                Some(field),
                format!("`{field}`: {error}"),
            );
        }
        let malformed: Vec<Field> = malformed.into_iter().map(|(field, _)| field).collect();
        let not_known = |field: &Field| unknown.contains(field) || malformed.contains(field);
        if not_known(&Field::Env) {
            stand_in.env = None;
        }
        if not_known(&Field::Tunnel) {
            stand_in.tunnel = None;
        }

        let route = match stand_in.tunnel.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => self.route(name, profiles),
            Some(_) | None => None,
        };

        if let Err(problems) = check_server(
            key,
            &inherited.with_server(stand_in.clone()),
            &[types],
            &TypesLayer::Absent,
            route,
            NetworkOptions::default(),
        ) {
            for problem in problems {
                self.about(
                    Severity::Error,
                    inherited,
                    problem.field.as_ref(),
                    problem.to_string(),
                );
            }
        }

        self.guarded_forwarding(inherited, &stand_in, types);
        self.weakened(inherited, &stand_in);
        self.identity_in_repository(inherited, &stand_in);
    }

    /// A cluster entry (SSH-102): its variables well formed, then, with a stand-in for each,
    /// every name it gives `kubectl`, its type and the server it names in this folder.
    fn cluster(
        &mut self,
        key: &crate::ClusterKey,
        file: &Path,
        cluster: &ClusterFile,
        types: &TypesLayer,
        servers: &[String],
    ) {
        let text = fs::read_to_string(file).ok();
        let mut found = Vec::new();
        let mut stand_in = cluster.clone();
        let mut malformed = false;
        for (field, value) in clusters::texts_mut(&mut stand_in) {
            match vars::parse(value) {
                Ok(pieces) => *value = with_stand_ins(&pieces),
                Err(error) => {
                    malformed = true;
                    found.push((Some(field.clone()), format!("`{field}`: {error}")));
                }
            }
        }
        if !malformed {
            let has_server = |id: &str| servers.iter().any(|server| server == id);
            if let Err(problems) =
                check_cluster(key, &stand_in, &[types], &TypesLayer::Absent, &has_server)
            {
                found.extend(
                    problems
                        .into_iter()
                        .map(|problem| (Some(problem.field()), problem.to_string())),
                );
            }
        }
        for (field, message) in found {
            let span = field
                .as_deref()
                .and_then(|field| text.as_deref().and_then(|text| cluster_span(text, field)));
            self.findings.push(Finding::at(
                Severity::Error,
                file,
                text.as_deref(),
                span,
                message,
            ));
        }
    }

    /// A warning for each field turned on that weakens the connection
    /// ([`Field::weakens_connection`], ADR-019), at the line of the file that turns it on.
    /// `legacy_algorithms` is the only one; a Telnet server's is already an error.
    fn weakened(&mut self, inherited: &InheritedServer, server: &ServerFile) {
        let field = Field::LegacyAlgorithms;
        let on = server.protocol.unwrap_or_default() == crate::Protocol::Ssh
            && server.legacy_algorithms == Some(true);
        if on && field.weakens_connection() {
            self.about(
                Severity::Warning,
                inherited,
                Some(&field),
                "`legacy_algorithms = true` weakens the connection: the server is also offered \
                 the legacy key exchanges and ciphers (ADR-019). Keep it for a device that \
                 offers nothing else",
            );
        }
    }

    /// The route of the profile `name`, as `check_server` takes it: `None` when it is not
    /// known here (a broken profile is already an error).
    fn route(&mut self, name: &str, profiles: &Profiles) -> Option<RouteOutcome> {
        let Some((file, profile)) = profiles.get(name) else {
            return Some(Err(vec![ServerProblem::Tunnel(
                TunnelProblem::NotInRepository {
                    name: name.to_owned(),
                    folder: self.team.join(TUNNELS_DIR),
                },
            )]));
        };
        let profile = profile.as_ref()?;
        let mut stand_in = profile.clone();
        let text = fs::read_to_string(file).ok();
        for (label, value) in profiles::texts_mut(&mut stand_in) {
            match vars::parse(value) {
                Ok(pieces) => *value = with_stand_ins(&pieces),
                Err(error) => {
                    let span = text.as_deref().and_then(|text| {
                        text.find(value.as_str())
                            .map(|start| start..start + value.len())
                    });
                    self.findings.push(Finding::at(
                        Severity::Error,
                        file,
                        text.as_deref(),
                        span,
                        format!("`{label}`: {error}"),
                    ));
                }
            }
        }
        for (number, hop) in profile.hops.iter().enumerate() {
            if let Some(path) = &hop.identity_file {
                let span = text.as_deref().and_then(|text| {
                    text.find(path.as_str())
                        .map(|start| start..start + path.len())
                });
                self.key_in_repository(
                    path,
                    file,
                    text.as_deref(),
                    span,
                    &format!("hop {}'s `identity_file`", number + 1),
                );
            }
        }
        Some(
            route_of(&stand_in, &self.repository, Some(&self.layer), name).map_err(|problems| {
                problems
                    .into_iter()
                    .map(|problem| ServerProblem::Route {
                        file: file.clone(),
                        problem,
                    })
                    .collect()
            }),
        )
    }

    /// A warning when a guarded server forwards the person's agent: whoever controls it can use
    /// their keys while the session lasts.
    fn guarded_forwarding(
        &mut self,
        inherited: &InheritedServer,
        server: &ServerFile,
        types: &TypesLayer,
    ) {
        let forwarding = server
            .session
            .as_ref()
            .and_then(|session| session.agent_forwarding)
            .unwrap_or(false);
        let Some(label) = server.env.as_deref() else {
            return;
        };
        if !forwarding {
            return;
        }
        if let Ok(Some(environment)) = resolve_type(label, &[types], &TypesLayer::Absent)
            && environment.guarded
        {
            self.about(
                Severity::Warning,
                inherited,
                Some(&Field::SessionAgentForwarding),
                format!(
                    "`session.agent_forwarding = true` on a server of the guarded type `{}`: \
                     whoever controls that server can use each person's keys while the session \
                     lasts",
                    environment.id
                ),
            );
        }
    }

    /// An error when a server's `identity_file` names a private key inside the repository.
    fn identity_in_repository(&mut self, inherited: &InheritedServer, server: &ServerFile) {
        let Some(path) = server.identity_file.as_deref() else {
            return;
        };
        let file = inherited
            .origin(&Field::IdentityFile)
            .unwrap_or_else(|| inherited.file())
            .to_path_buf();
        let text = self.texts.get(&file).cloned();
        let span = text
            .as_deref()
            .and_then(|text| field_span(text, &Field::IdentityFile));
        self.key_in_repository(path, &file, text.as_deref(), span, "`identity_file`");
    }

    /// An error when `path` (relative to the repository, as a team folder's paths are) is a
    /// private key inside the repository but outside `.spelaion/`, whose keys the walk finds.
    fn key_in_repository(
        &mut self,
        path: &str,
        file: &Path,
        text: Option<&str>,
        span: Option<Range<usize>>,
        label: &str,
    ) {
        if path.starts_with('~') || path.contains('$') {
            return;
        }
        let candidate = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            self.repository.join(path)
        };
        let (Ok(candidate), Ok(repository), Ok(team)) = (
            fs::canonicalize(&candidate),
            fs::canonicalize(&self.repository),
            fs::canonicalize(&self.team),
        ) else {
            return;
        };
        if !candidate.starts_with(&repository) || candidate.starts_with(&team) {
            return;
        }
        if private_key_line(&candidate).is_some() {
            self.findings.push(Finding::at(
                Severity::Error,
                file,
                text,
                span,
                format!(
                    "{label} names a private key inside the repository: a key is never kept in \
                     a repository; each person keeps theirs in their own `~/.ssh` or an agent"
                ),
            ));
        }
    }

    /// Warnings for each `known_hosts` line SSH would not read.
    fn known_hosts(&mut self) {
        let file = self.team.join("known_hosts");
        let Ok(text) = fs::read_to_string(&file) else {
            return;
        };
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            if let Some(problem) = known_hosts_problem(line) {
                let indent = line.len() - line.trim_start().len();
                self.findings.push(Finding::at(
                    Severity::Warning,
                    &file,
                    Some(&text),
                    Some(offset + indent..offset + line.len()),
                    format!("this line is not read: {problem}"),
                ));
            }
            offset += line.len();
        }
    }

    /// Every file of `.spelaion/`: a private key, or an `agents.toml`, is an error.
    fn walk_folder(&mut self) {
        let mut pending = vec![self.team.clone()];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !file_type.is_file() {
                    continue;
                }
                if entry.file_name() == "agents.toml" {
                    self.findings.push(Finding::at(
                        Severity::Error,
                        &path,
                        None,
                        None,
                        "agent access is written only in each person's own `ssh/agents.toml`: a \
                         team folder cannot turn it on",
                    ));
                    if let Some((text, line)) = proposing_line(&path) {
                        self.findings.push(Finding::at(
                            Severity::Error,
                            &path,
                            Some(&text),
                            Some(line),
                            "agents proposing connections is turned on only in each person's \
                             own `ssh/agents.toml` (ADR-035): a team folder cannot turn it on",
                        ));
                    }
                }
                if entry.file_name() == "tools.toml" {
                    self.findings.push(Finding::at(
                        Severity::Error,
                        &path,
                        None,
                        None,
                        "a tool, and the program it starts, is written only in each person's own \
                         `ssh/tools.toml` (ADR-018): a team folder names tools, never programs",
                    ));
                }
                if let Some((text, line)) = private_key_line(&path) {
                    self.findings.push(Finding::at(
                        Severity::Error,
                        &path,
                        Some(&text),
                        Some(line),
                        "a private key: it is never kept in a team folder; each person keeps \
                         theirs in their own `~/.ssh` or an agent. Remove it from the \
                         repository's history too, and replace the key",
                    ));
                }
            }
        }
    }
}

/// `pieces` with each variable replaced by a stand-in that every field accepts.
fn with_stand_ins(pieces: &[Piece<'_>]) -> String {
    pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => *text,
            Piece::User(_) | Piece::Env(_) => "value",
        })
        .collect()
}

/// The directories of `servers/` whose `_folder.toml` applies to server `id`, from `servers/`
/// itself (`""`) down.
fn folders_above(id: &ConnectionId) -> Vec<String> {
    let mut paths = vec![String::new()];
    let parts: Vec<&str> = id.as_str().split('/').collect();
    for depth in 1..parts.len() {
        paths.push(parts[..depth].join("/"));
    }
    paths
}

/// Where `field`'s key is in `text`, a server's or folder file's.
fn field_span(text: &str, field: &Field) -> Option<Range<usize>> {
    let document = toml_edit::Document::parse(text).ok()?;
    let path: Vec<String> = match field {
        Field::SessionEnv(name) => vec!["session".into(), "env".into(), name.clone()],
        other => other.to_string().split('.').map(str::to_owned).collect(),
    };
    let mut table = document.as_table() as &dyn toml_edit::TableLike;
    let (last, parents) = path.split_last()?;
    for name in parents {
        table = table.get(name)?.as_table_like()?;
    }
    let (key, _) = table.get_key_value(last)?;
    key.span()
}

/// Where a cluster file says `field` (`context`, `workload.name`, `selector.<label>`, whose
/// label may hold dots).
fn cluster_span(text: &str, field: &str) -> Option<Range<usize>> {
    let document = toml_edit::Document::parse(text).ok()?;
    let path: Vec<&str> = match field.split_once('.') {
        Some(("selector", label)) => vec!["selector", label],
        Some((table, name)) => vec![table, name],
        None => vec![field],
    };
    let mut table = document.as_table() as &dyn toml_edit::TableLike;
    let (last, parents) = path.split_last()?;
    for name in parents {
        table = table.get(name)?.as_table_like()?;
    }
    let (key, _) = table.get_key_value(last)?;
    key.span()
}

/// The first line of the file at `path` that starts a private key, with the file's text.
fn private_key_line(path: &Path) -> Option<(String, Range<usize>)> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(LARGEST_FILE).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        let pem = trimmed.starts_with("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----");
        if pem || trimmed.starts_with("PuTTY-User-Key-File-") {
            let indent = line.len() - line.trim_start().len();
            let span = offset + indent..offset + line.len();
            return Some((text, span));
        }
        offset += line.len();
    }
    None
}

/// The key types a `known_hosts` line may hold.
const KEY_TYPES: [&str; 8] = [
    "ssh-ed25519",
    "ssh-rsa",
    "ssh-dss",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// Why OpenSSH would not read this `known_hosts` line; `None` for a good one, a comment or a
/// blank line.
fn known_hosts_problem(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut fields = line.split_whitespace().peekable();
    if let Some(marker) = fields.peek().filter(|field| field.starts_with('@')) {
        if *marker != "@cert-authority" && *marker != "@revoked" {
            return Some(format!(
                "`{marker}` is not a marker: write `@cert-authority` or `@revoked`"
            ));
        }
        fields.next();
    }
    let Some(hosts) = fields.next() else {
        return Some("it has no host names".into());
    };
    if let Some(hashed) = hosts.strip_prefix("|1|") {
        let valid = hashed.split_once('|').is_some_and(|(salt, hash)| {
            STANDARD.decode(salt).is_ok_and(|salt| salt.len() == 20)
                && STANDARD.decode(hash).is_ok_and(|hash| hash.len() == 20)
        });
        if !valid {
            return Some("its hashed host name is not `|1|<salt>|<hash>` in base64".into());
        }
    } else if hosts
        .split(',')
        .any(|host| host.trim_start_matches('!').is_empty())
    {
        return Some("its list of host names has an empty one".into());
    }
    let Some(key_type) = fields.next() else {
        return Some("it has no key type".into());
    };
    if !KEY_TYPES.contains(&key_type) {
        return Some(format!("`{key_type}` is not a type of host key"));
    }
    let Some(key) = fields.next() else {
        return Some("it has no key".into());
    };
    let Ok(blob) = STANDARD.decode(key) else {
        return Some("its key is not valid base64".into());
    };
    let named = blob
        .get(..4)
        .map(|length| u32::from_be_bytes([length[0], length[1], length[2], length[3]]) as usize)
        .and_then(|length| blob.get(4..4 + length))
        .and_then(|name| std::str::from_utf8(name).ok());
    match named {
        Some(named) if named == key_type => None,
        Some(named) => Some(format!(
            "its key is a `{named}` key, and the line says `{key_type}`"
        )),
        None => Some("its key is not an SSH public key".into()),
    }
}

/// The line of an `agents.toml` that turns on agents proposing connections (ADR-035), and the
/// file's text: `propose_connections` written at its top, whatever its value.
fn proposing_line(path: &Path) -> Option<(String, Range<usize>)> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(LARGEST_FILE).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let key = line.trim_start();
        if key
            .strip_prefix("propose_connections")
            .is_some_and(|rest| rest.trim_start().starts_with('='))
        {
            let indent = line.len() - key.len();
            let span = offset + indent..offset + line.trim_end().len();
            return Some((text, span));
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_hosts_line_is_read_as_openssh_reads_it() {
        // `ssh-ed25519` and 32 bytes of key.
        let mut blob = vec![0, 0, 0, 11];
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&[0, 0, 0, 32]);
        blob.extend_from_slice(&[7; 32]);
        let key = STANDARD.encode(&blob);
        let salt = STANDARD.encode([1; 20]);
        for good in [
            format!("bastion.internal ssh-ed25519 {key}"),
            format!("[bastion]:2222,10.0.0.1 ssh-ed25519 {key} team"),
            format!("@cert-authority *.internal ssh-ed25519 {key}"),
            format!("|1|{salt}|{salt} ssh-ed25519 {key}"),
            "# a comment".into(),
            "   ".into(),
        ] {
            assert_eq!(known_hosts_problem(&good), None, "{good}");
        }
        for (bad, expected) in [
            (format!("@trusted host ssh-ed25519 {key}"), "not a marker"),
            ("host".to_owned(), "no key type"),
            (format!("host ssh-ed448 {key}"), "not a type of host key"),
            ("host ssh-ed25519".to_owned(), "no key"),
            ("host ssh-ed25519 !!!".to_owned(), "not valid base64"),
            (format!("host ssh-rsa {key}"), "is a `ssh-ed25519` key"),
            (format!("|1|x|y ssh-ed25519 {key}"), "hashed host name"),
            (format!("a,,b ssh-ed25519 {key}"), "empty one"),
        ] {
            let problem = known_hosts_problem(&bad).unwrap_or_default();
            assert!(problem.contains(expected), "{bad}: {problem}");
        }
    }

    #[test]
    fn a_field_is_found_where_the_file_says_it() {
        let text =
            "host = \"h\"\n\n[session]\nagent_forwarding = true\n\n[session.env]\nLANG = \"C\"\n";
        let line = |field: &Field| {
            let span = field_span(text, field).unwrap();
            text[..span.start].matches('\n').count() + 1
        };
        assert_eq!(line(&Field::Host), 1);
        assert_eq!(line(&Field::SessionAgentForwarding), 4);
        assert_eq!(line(&Field::SessionEnv("LANG".into())), 7);
        assert_eq!(field_span(text, &Field::User), None);
        let inline = "password = { secret = \"x\" }\nsession = { x11 = true }\n";
        assert!(field_span(inline, &Field::Password).is_some());
        assert!(field_span(inline, &Field::SessionX11).is_some());
    }
}
