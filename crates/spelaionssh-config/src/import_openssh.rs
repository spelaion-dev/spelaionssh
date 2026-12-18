//! Import from OpenSSH's `config` (CONN-7, SSH-69): each host it names becomes a personal
//! server, each `ProxyJump` a network profile, and everything else is said in a report, line by
//! line: nothing is dropped silently.
//!
//! The file is read as `ssh` reads it: keywords in any case, `keyword value` or
//! `keyword=value`, quoted words, and for each host the first value of each keyword among the
//! `Host` blocks that match it, in order (a `Host *` at the end gives defaults). A block of
//! patterns is not a server of its own: what it says goes into the hosts it matches.
//!
//! What is never imported, and why the report says so:
//! - `Match` blocks and `Include`: their conditions and files are `ssh`'s to evaluate when it
//!   connects;
//! - `ProxyCommand`, `LocalCommand` and every keyword that runs a program: an imported file
//!   never chooses a program to run. A host reached through a `ProxyCommand`, or through a
//!   `ProxyJump` that cannot be imported, is not imported at all: reaching it directly would go
//!   around the way its file says to reach it;
//! - anything else the app has no field for, named with its line.

use std::collections::{BTreeMap, HashSet};

use crate::folder::invalid_id;
use crate::import::{
    ConnectionImport, DEFAULT_USER, ImportNote, ImportedProfile, ImportedServer, JumpProblem,
    NoteReason, OpensshBlock, PathProblem, file_name, note, profile_name,
};
use crate::model::{SCHEMA_VERSION, ServerFile, SessionSection};
use crate::profiles::{ProfileFile, ProfileHop};
use crate::{AuthMethod, ConnectionId};

/// The keywords imported. Every other one is reported.
const IMPORTED: [&str; 12] = [
    "hostname",
    "user",
    "port",
    "identityfile",
    "identityagent",
    "proxyjump",
    "certificatefile",
    "serveraliveinterval",
    "serveralivecountmax",
    "connecttimeout",
    "forwardagent",
    "forwardx11",
];

/// Keywords whose value is a program to run: reported as such.
const RUNS_A_PROGRAM: [&str; 5] = [
    "proxycommand",
    "localcommand",
    "permitlocalcommand",
    "knownhostscommand",
    "remotecommand",
];

/// Keywords that may appear more than once, every value kept.
const REPEATED: [&str; 2] = ["identityfile", "certificatefile"];

/// How deep `ProxyJump` chains may go through each other.
const MAX_JUMPS: usize = 16;

#[derive(Debug, Clone)]
struct Directive {
    line: usize,
    /// In lower case.
    keyword: String,
    /// As written, for the report.
    written: String,
    args: Vec<String>,
}

#[derive(Debug, Clone)]
enum Kind {
    /// Before the first `Host` or `Match`: for every host.
    Global,
    /// `Host` patterns; `true` for a negated one (`!pattern`).
    Host(Vec<(String, bool)>),
    Match,
}

#[derive(Debug, Clone)]
struct Block {
    line: usize,
    kind: Kind,
    directives: Vec<Directive>,
}

impl Block {
    fn applies_to(&self, name: &str) -> bool {
        match &self.kind {
            Kind::Global => true,
            Kind::Match => false,
            Kind::Host(patterns) => {
                let name = name.to_ascii_lowercase();
                let positive = patterns
                    .iter()
                    .any(|(pattern, negated)| !negated && matches(pattern, &name));
                let negative = patterns
                    .iter()
                    .any(|(pattern, negated)| *negated && matches(pattern, &name));
                positive && !negative
            }
        }
    }
}

/// A `Host` line's patterns as written: `!` before a negated one, spaces between them.
fn patterns_written(patterns: &[(String, bool)]) -> String {
    patterns
        .iter()
        .map(|(pattern, negated)| {
            if *negated {
                format!("!{pattern}")
            } else {
                pattern.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `*` and `?` as `ssh` reads them in a host pattern, without case.
fn matches(pattern: &str, name: &str) -> bool {
    fn go(pattern: &[char], name: &[char]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some(('*', rest)) => (0..=name.len()).any(|skip| go(rest, &name[skip..])),
            Some(('?', rest)) => !name.is_empty() && go(rest, &name[1..]),
            Some((c, rest)) => name.first() == Some(c) && go(rest, &name[1..]),
        }
    }
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let name: Vec<char> = name.chars().collect();
    go(&pattern, &name)
}

fn has_wildcard(pattern: &str) -> bool {
    pattern.contains(['*', '?'])
}

/// A line's words, as `ssh` splits them: spaces, or `=` after the keyword; `"…"` and `'…'`
/// keep spaces; a backslash keeps the next character. `None` for an unclosed quote.
fn words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
                in_word = true;
            }
            // `keyword=value`: the first `=` ends the keyword.
            (None, '=') if words.is_empty() && in_word => {
                words.push(std::mem::take(&mut current));
                in_word = false;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            (None, c) => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if in_word {
        words.push(current);
    }
    // `keyword = value`: the lone `=` is not a word.
    if words.get(1).map(String::as_str) == Some("=") {
        words.remove(1);
    }
    Some(words)
}

fn parse(text: &str, notes: &mut Vec<ImportNote>) -> Vec<Block> {
    let mut blocks = vec![Block {
        line: 0,
        kind: Kind::Global,
        directives: Vec::new(),
    }];
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(mut words) = words(trimmed) else {
            notes.push(note(Some(line), None, NoteReason::QuoteNotClosed));
            continue;
        };
        if words.is_empty() {
            continue;
        }
        let written = words.remove(0);
        let keyword = written.to_ascii_lowercase();
        match keyword.as_str() {
            "host" => {
                let patterns = words
                    .into_iter()
                    .map(|word| match word.strip_prefix('!') {
                        Some(pattern) => (pattern.to_owned(), true),
                        None => (word, false),
                    })
                    .collect();
                blocks.push(Block {
                    line,
                    kind: Kind::Host(patterns),
                    directives: Vec::new(),
                });
            }
            "match" => {
                notes.push(note(Some(line), None, NoteReason::MatchBlock));
                blocks.push(Block {
                    line,
                    kind: Kind::Match,
                    directives: Vec::new(),
                });
            }
            "include" => notes.push(note(
                Some(line),
                None,
                NoteReason::Include {
                    files: words.join(" "),
                },
            )),
            _ => {
                let block = blocks.last_mut().expect("the first block is always there");
                block.directives.push(Directive {
                    line,
                    keyword,
                    written,
                    args: words,
                });
            }
        }
    }
    blocks
}

/// What the file says for one host name: per keyword, the directives that count (the first
/// one; every one for a repeated keyword), in the file's order.
fn effective<'a>(blocks: &'a [Block], name: &str) -> BTreeMap<&'a str, Vec<&'a Directive>> {
    let mut found: BTreeMap<&str, Vec<&Directive>> = BTreeMap::new();
    for block in blocks.iter().filter(|block| block.applies_to(name)) {
        for directive in &block.directives {
            let list = found.entry(directive.keyword.as_str()).or_default();
            if list.is_empty() || REPEATED.contains(&directive.keyword.as_str()) {
                list.push(directive);
            }
        }
    }
    found
}

/// The first argument of the directive that counts for `keyword`.
fn first<'a>(
    options: &BTreeMap<&str, Vec<&'a Directive>>,
    keyword: &str,
) -> Option<(&'a Directive, &'a str)> {
    let directive = *options.get(keyword)?.first()?;
    Some((directive, directive.args.first().map(String::as_str)?))
}

/// A value that may hold `ssh`'s `%` tokens, with `%h` (the host name), `%d` at the start (the
/// home folder) and `%%` replaced; `None` with any other token.
fn tokens(value: &str, host: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = value.chars().enumerate().peekable();
    while let Some((index, c)) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some((_, '%')) => out.push('%'),
            Some((_, 'h')) => out.push_str(host),
            Some((_, 'd')) if index == 0 => out.push('~'),
            _ => return None,
        }
    }
    Some(out)
}

/// A text for a field where the app replaces variables: a `$` of the file stays a `$`.
fn literal(text: &str) -> String {
    text.replace('$', "$$")
}

/// A path of the file (`IdentityFile`, `CertificateFile`): `~` and `%d` become `~/…`; an
/// environment variable or another token is refused with why.
fn path_of(value: &str, host: &str) -> Result<String, PathProblem> {
    if value.contains("${") {
        return Err(PathProblem::EnvironmentVariable);
    }
    tokens(value, host).ok_or(PathProblem::Token)
}

/// The ways an imported server or hop tries, as `ssh` does by default: the agent, its key,
/// then the questions the server asks.
fn auth_for(has_key: bool, agent: bool) -> Vec<AuthMethod> {
    let mut methods = Vec::new();
    if agent {
        methods.push(AuthMethod::Agent);
    }
    if has_key {
        methods.push(AuthMethod::Key);
    }
    methods.push(AuthMethod::KeyboardInteractive);
    methods.push(AuthMethod::Password);
    methods
}

/// What a host name gives as a login: its address, port, user, key and whether to use the
/// agent, with notes for what of it is not imported.
struct Login {
    host: String,
    port: Option<u16>,
    user: Option<String>,
    identity_file: Option<String>,
    agent: bool,
}

fn login(
    options: &BTreeMap<&str, Vec<&Directive>>,
    name: &str,
    notes: &mut Vec<ImportNote>,
) -> Login {
    let host = match first(options, "hostname") {
        Some((directive, value)) => match tokens(value, name) {
            Some(host) => host,
            None => {
                notes.push(note(
                    Some(directive.line),
                    Some(name),
                    NoteReason::HostNameToken {
                        value: value.to_owned(),
                    },
                ));
                name.to_owned()
            }
        },
        None => name.to_owned(),
    };
    let port = first(options, "port").and_then(|(directive, value)| match value.parse::<u16>() {
        Ok(port) if port > 0 => Some(port),
        _ => {
            notes.push(note(
                Some(directive.line),
                Some(name),
                NoteReason::NotAPort {
                    value: value.to_owned(),
                },
            ));
            None
        }
    });
    let user = first(options, "user").and_then(|(directive, value)| {
        if value.contains('%') {
            notes.push(note(
                Some(directive.line),
                Some(name),
                NoteReason::UserToken {
                    value: value.to_owned(),
                },
            ));
            None
        } else {
            Some(value.to_owned())
        }
    });
    let mut identity_file = None;
    for (index, directive) in options
        .get("identityfile")
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(value) = directive.args.first() else {
            continue;
        };
        if index > 0 {
            notes.push(note(
                Some(directive.line),
                Some(name),
                NoteReason::OnlyFirst {
                    keyword: "IdentityFile".to_owned(),
                    value: value.clone(),
                },
            ));
            continue;
        }
        if value.eq_ignore_ascii_case("none") {
            continue;
        }
        match path_of(value, name) {
            Ok(path) => identity_file = Some(path),
            Err(problem) => notes.push(note(
                Some(directive.line),
                Some(name),
                NoteReason::Path {
                    keyword: "IdentityFile".to_owned(),
                    value: value.clone(),
                    problem,
                },
            )),
        }
    }
    let agent = match first(options, "identityagent") {
        None => true,
        Some((_, value)) if value.eq_ignore_ascii_case("none") => false,
        Some((_, "SSH_AUTH_SOCK" | "$SSH_AUTH_SOCK")) => true,
        Some((directive, value)) => {
            notes.push(note(
                Some(directive.line),
                Some(name),
                NoteReason::IdentityAgent {
                    value: value.to_owned(),
                },
            ));
            true
        }
    };
    Login {
        host,
        port,
        user,
        identity_file,
        agent,
    }
}

/// One jump of a `ProxyJump` list: `[user@]host[:port]`, `ssh://[user@]host[:port]`, or an
/// IPv6 address in brackets.
fn jump_of(spec: &str) -> Option<(Option<String>, String, Option<u16>)> {
    let spec = spec.strip_prefix("ssh://").unwrap_or(spec);
    let (user, rest) = match spec.rsplit_once('@') {
        Some((user, rest)) if !user.is_empty() => (Some(user.to_owned()), rest),
        Some(_) => return None,
        None => (None, spec),
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        match after.strip_prefix(':') {
            Some(port) => (host.to_owned(), Some(port.parse().ok()?)),
            None if after.is_empty() => (host.to_owned(), None),
            None => return None,
        }
    } else {
        match rest.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), Some(port.parse().ok()?)),
            None => (rest.to_owned(), None),
        }
    };
    if host.is_empty() || port == Some(0) {
        return None;
    }
    Some((user, host, port))
}

/// The hops a `ProxyJump` value gives, each jump through the file's own options for it, its own
/// `ProxyJump` first. `Err` with why when it cannot be imported.
fn hops_of(
    blocks: &[Block],
    value: &str,
    seen: &mut Vec<String>,
    notes: &mut Vec<ImportNote>,
) -> Result<Vec<ProfileHop>, JumpProblem> {
    let mut hops = Vec::new();
    for spec in value.split(',') {
        let spec = spec.trim();
        let (user, name, port) = jump_of(spec).ok_or_else(|| JumpProblem::NotAJump {
            spec: spec.to_owned(),
        })?;
        let key = name.to_ascii_lowercase();
        if seen.contains(&key) || seen.len() >= MAX_JUMPS {
            return Err(JumpProblem::Circle { name });
        }
        let options = effective(blocks, &name);
        if let Some((_, inner)) = first(&options, "proxyjump")
            && !inner.eq_ignore_ascii_case("none")
        {
            seen.push(key.clone());
            hops.extend(hops_of(blocks, inner, seen, notes)?);
            seen.pop();
        }
        if first(&options, "proxycommand").is_some() {
            return Err(JumpProblem::ProxyCommand { name });
        }
        let login = login(&options, &name, notes);
        hops.push(ProfileHop {
            host: literal(&login.host),
            port: port.or(login.port),
            user: user
                .or(login.user)
                .map(|user| literal(&user))
                .unwrap_or_else(|| DEFAULT_USER.to_owned()),
            auth: auth_for(login.identity_file.is_some(), login.agent),
            identity_file: login.identity_file.as_deref().map(literal),
            password: None,
            command: None,
        });
    }
    Ok(hops)
}

/// Reads an OpenSSH `config` and says what it gives: a server under `folder` (an id folder of
/// `servers/`, such as `openssh`) for each host it names, a network profile under `folder` of
/// `tunnels/` for each different `ProxyJump`, and the report. Nothing is written.
pub fn import_openssh(text: &str, folder: &str) -> ConnectionImport {
    let mut notes = Vec::new();
    let blocks = parse(text, &mut notes);

    // The hosts: every pattern of a Host line with no wildcard and no `!`, once, in order.
    let mut aliases: Vec<(String, usize)> = Vec::new();
    let mut known: HashSet<String> = HashSet::new();
    for block in &blocks {
        if let Kind::Host(patterns) = &block.kind {
            for (pattern, negated) in patterns {
                if !negated && !has_wildcard(pattern) && known.insert(pattern.to_ascii_lowercase())
                {
                    aliases.push((pattern.clone(), block.line));
                }
            }
        }
    }

    // What each block is, and what of it is not imported, once per line.
    for block in &blocks {
        let served: Vec<&str> = aliases
            .iter()
            .filter(|(alias, _)| block.applies_to(alias))
            .map(|(alias, _)| alias.as_str())
            .collect();
        let place = match &block.kind {
            Kind::Match => continue,
            Kind::Host(patterns) => {
                let pattern_block = patterns
                    .iter()
                    .any(|(pattern, negated)| *negated || has_wildcard(pattern));
                if pattern_block && served.is_empty() {
                    notes.push(note(
                        Some(block.line),
                        None,
                        NoteReason::NoHostMatched {
                            patterns: patterns_written(patterns),
                        },
                    ));
                    continue;
                }
                OpensshBlock::Host {
                    patterns: patterns_written(patterns),
                }
            }
            Kind::Global => {
                if served.is_empty() {
                    continue;
                }
                OpensshBlock::Global
            }
        };
        for directive in &block.directives {
            let keyword = directive.keyword.as_str();
            // A host reached through a ProxyCommand is not imported at all: said per host.
            if IMPORTED.contains(&keyword) || keyword == "proxycommand" {
                continue;
            }
            let written = format!("{} {}", directive.written, directive.args.join(" "))
                .trim()
                .to_owned();
            let block = place.clone();
            let reason = if RUNS_A_PROGRAM.contains(&keyword) {
                NoteReason::RunsAProgram { written, block }
            } else {
                NoteReason::NoField { written, block }
            };
            notes.push(note(Some(directive.line), None, reason));
        }
    }

    let mut servers: Vec<ImportedServer> = Vec::new();
    let mut profiles: Vec<ImportedProfile> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    for (alias, line) in &aliases {
        let options = effective(&blocks, alias);
        let id_name = file_name(alias);
        let id = format!("{folder}/{id_name}");
        if let Some(problem) = invalid_id(&id) {
            notes.push(note(
                Some(*line),
                Some(alias),
                NoteReason::InvalidId { id, problem },
            ));
            continue;
        }
        if !ids.insert(id.to_ascii_lowercase()) {
            notes.push(note(
                Some(*line),
                Some(alias),
                NoteReason::HostIdTaken { id },
            ));
            continue;
        }
        if id_name != *alias {
            notes.push(note(
                Some(*line),
                Some(alias),
                NoteReason::Renamed { id: id.clone() },
            ));
        }
        // Reaching it directly would go around the way its file says to reach it.
        if let Some((directive, value)) = first(&options, "proxycommand")
            && !value.eq_ignore_ascii_case("none")
        {
            notes.push(note(
                Some(directive.line),
                Some(alias),
                NoteReason::ProxyCommand {
                    command: directive.args.join(" "),
                },
            ));
            continue;
        }
        let login = login(&options, alias, &mut notes);
        let mut server = ServerFile::new(literal(&login.host));
        server.name = Some(alias.clone());
        server.port = login.port;
        server.user = Some(
            login
                .user
                .as_deref()
                .map(literal)
                .unwrap_or_else(|| DEFAULT_USER.to_owned()),
        );
        server.auth = Some(auth_for(login.identity_file.is_some(), login.agent));
        server.identity_file = login.identity_file.as_deref().map(literal);

        for (index, directive) in options
            .get("certificatefile")
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(value) = directive.args.first() else {
                continue;
            };
            if index > 0 {
                notes.push(note(
                    Some(directive.line),
                    Some(alias),
                    NoteReason::OnlyFirst {
                        keyword: "CertificateFile".to_owned(),
                        value: value.clone(),
                    },
                ));
                continue;
            }
            match path_of(value, alias) {
                // The certificate's field takes no variables: written as it is.
                Ok(path) => server.certificate = Some(path),
                Err(problem) => notes.push(note(
                    Some(directive.line),
                    Some(alias),
                    NoteReason::Path {
                        keyword: "CertificateFile".to_owned(),
                        value: value.clone(),
                        problem,
                    },
                )),
            }
        }

        let mut number = |keyword: &str, written: &str, min: u32| -> Option<u32> {
            let (directive, value) = first(&options, keyword)?;
            match value.parse::<u32>() {
                Ok(n) if n >= min => Some(n),
                _ => {
                    notes.push(note(
                        Some(directive.line),
                        Some(alias),
                        NoteReason::NotANumber {
                            keyword: written.to_owned(),
                            value: value.to_owned(),
                        },
                    ));
                    None
                }
            }
        };
        server.keepalive_interval = number("serveraliveinterval", "ServerAliveInterval", 0);
        server.keepalive_count = number("serveralivecountmax", "ServerAliveCountMax", 0);
        server.connect_timeout = number("connecttimeout", "ConnectTimeout", 1);

        let mut flag = |keyword: &str, written: &str| -> Option<bool> {
            let (directive, value) = first(&options, keyword)?;
            match value.to_ascii_lowercase().as_str() {
                "yes" | "true" => Some(true),
                "no" | "false" => Some(false),
                _ => {
                    notes.push(note(
                        Some(directive.line),
                        Some(alias),
                        NoteReason::NotYesOrNo {
                            keyword: written.to_owned(),
                            value: value.to_owned(),
                        },
                    ));
                    None
                }
            }
        };
        let session = SessionSection {
            agent_forwarding: flag("forwardagent", "ForwardAgent"),
            x11: flag("forwardx11", "ForwardX11"),
            ..SessionSection::default()
        };
        server.session = (session != SessionSection::default()).then_some(session);

        if let Some((directive, value)) = first(&options, "proxyjump") {
            if value.eq_ignore_ascii_case("none") {
                server.tunnel = Some(String::new());
            } else {
                let mut seen = vec![alias.to_ascii_lowercase()];
                match hops_of(&blocks, value, &mut seen, &mut notes) {
                    Ok(hops) => {
                        let profile = ProfileFile {
                            schema_version: SCHEMA_VERSION,
                            keepalive_interval: None,
                            keepalive_count: None,
                            connect_timeout: None,
                            proxy: None,
                            ssm: None,
                            kubernetes: None,
                            hops,
                        };
                        server.tunnel = Some(profile_name(
                            &mut profiles,
                            &format!("{folder}/via-{}", file_name(value)),
                            profile,
                        ));
                    }
                    Err(problem) => {
                        notes.push(note(
                            Some(directive.line),
                            Some(alias),
                            NoteReason::ProxyJump {
                                value: value.to_owned(),
                                problem,
                            },
                        ));
                        continue;
                    }
                }
            }
        }

        servers.push(ImportedServer {
            id: ConnectionId::new(id),
            alias: alias.clone(),
            line: Some(*line),
            server,
        });
    }
    // A jump that is also a host of the file says the same of itself twice.
    let mut said = HashSet::new();
    notes.retain(|note| said.insert(note.to_string()));
    notes.sort_by_key(|note| note.line.unwrap_or(0));
    ConnectionImport {
        servers,
        profiles,
        notes,
    }
}
