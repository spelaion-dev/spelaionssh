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
use std::fmt;
use std::path::{Path, PathBuf};

use crate::folder::{invalid_id_reason, server_path};
use crate::model::{SCHEMA_VERSION, ServerFile, SessionSection};
use crate::profiles::{ProfileFile, ProfileHop, profile_path, save_personal_profile};
use crate::save::save_personal_server;
use crate::{AuthMethod, ConnectionId, SERVERS_DIR};

/// The user an imported server logs in as when the file names none: the person's own name in
/// `user.toml`, asked for once if it is not there (OpenSSH would take the local account's).
pub const DEFAULT_USER: &str = "${user.name}";

/// What an OpenSSH `config` gives: the servers and network profiles to write, and the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSshImport {
    pub servers: Vec<ImportedServer>,
    pub profiles: Vec<ImportedProfile>,
    /// Everything not imported, or imported differently from what the file says, in the
    /// file's order.
    pub notes: Vec<ImportNote>,
}

/// One host of the file, as a personal server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedServer {
    /// Under the folder the import was asked for (`openssh/web-1`).
    pub id: ConnectionId,
    /// The name the file gives it (`Host web-1`).
    pub alias: String,
    /// The line of its `Host`.
    pub line: usize,
    pub server: ServerFile,
}

/// A `ProxyJump` chain, as a network profile of `tunnels/` (SpelaionDB's format, no field
/// added).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedProfile {
    /// Its path under `tunnels/` without `.toml` (`openssh/via-bastion`).
    pub name: String,
    pub profile: ProfileFile,
}

/// A line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportNote {
    /// The line of the file it is about; `None` for the file as a whole.
    pub line: Option<usize>,
    /// The host it is about, when it is one host's.
    pub host: Option<String>,
    pub message: String,
}

impl fmt::Display for ImportNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, &self.host) {
            (Some(line), Some(host)) => write!(f, "line {line} ({host}): {}", self.message),
            (Some(line), None) => write!(f, "line {line}: {}", self.message),
            (None, Some(host)) => write!(f, "{host}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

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

    fn label(&self) -> String {
        match &self.kind {
            Kind::Global => "before any Host".into(),
            Kind::Match => "Match".into(),
            Kind::Host(patterns) => {
                let words: Vec<String> = patterns
                    .iter()
                    .map(|(pattern, negated)| {
                        if *negated {
                            format!("!{pattern}")
                        } else {
                            pattern.clone()
                        }
                    })
                    .collect();
                format!("Host {}", words.join(" "))
            }
        }
    }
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
            notes.push(note(
                Some(line),
                None,
                "a quote is not closed: the line is skipped",
            ));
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
                notes.push(note(
                    Some(line),
                    None,
                    "a Match block is not imported: its conditions are evaluated by ssh when it \
                     connects; nothing up to the next Host or Match is used",
                ));
                blocks.push(Block {
                    line,
                    kind: Kind::Match,
                    directives: Vec::new(),
                });
            }
            "include" => notes.push(note(
                Some(line),
                None,
                &format!(
                    "`Include {}` is not followed: import that file on its own",
                    words.join(" ")
                ),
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

fn note(line: Option<usize>, host: Option<&str>, message: &str) -> ImportNote {
    ImportNote {
        line,
        host: host.map(str::to_owned),
        message: message.to_owned(),
    }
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
fn path_of(value: &str, host: &str) -> Result<String, &'static str> {
    if value.contains("${") {
        return Err("environment variables in a path are not imported");
    }
    let replaced =
        tokens(value, host).ok_or("a % token other than %h, %d or %% is not imported")?;
    Ok(replaced)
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
                    &format!(
                        "`HostName {value}`: a % token other than %h or %% is not imported; the \
                         host's name is used"
                    ),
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
                &format!("`Port {value}` is not a port: 22 is used"),
            ));
            None
        }
    });
    let user = first(options, "user").and_then(|(directive, value)| {
        if value.contains('%') {
            notes.push(note(
                Some(directive.line),
                Some(name),
                &format!("`User {value}`: a % token is not imported; {DEFAULT_USER} is used"),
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
                &format!("`IdentityFile {value}`: only the first IdentityFile is imported"),
            ));
            continue;
        }
        if value.eq_ignore_ascii_case("none") {
            continue;
        }
        match path_of(value, name) {
            Ok(path) => identity_file = Some(path),
            Err(why) => notes.push(note(
                Some(directive.line),
                Some(name),
                &format!("`IdentityFile {value}`: {why}"),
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
                &format!(
                    "`IdentityAgent {value}` is not imported: the app uses the system's agent \
                     (Settings → Keys and agents)"
                ),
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
) -> Result<Vec<ProfileHop>, String> {
    let mut hops = Vec::new();
    for spec in value.split(',') {
        let spec = spec.trim();
        let (user, name, port) =
            jump_of(spec).ok_or_else(|| format!("`{spec}` is not a jump ssh reads"))?;
        let key = name.to_ascii_lowercase();
        if seen.contains(&key) || seen.len() >= MAX_JUMPS {
            return Err(format!("the jumps through `{name}` go round in a circle"));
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
            return Err(format!(
                "the jump `{name}` is reached with a ProxyCommand, which is not imported"
            ));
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

/// A name for a file from free text: what a file name cannot have becomes `-`.
fn file_name(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|@,[]= "#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.' || c == '_');
    if trimmed.is_empty() {
        "host".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Reads an OpenSSH `config` and says what it gives: a server under `folder` (an id folder of
/// `servers/`, such as `openssh`) for each host it names, a network profile under `folder` of
/// `tunnels/` for each different `ProxyJump`, and the report. Nothing is written.
pub fn import_openssh(text: &str, folder: &str) -> OpenSshImport {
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
        match &block.kind {
            Kind::Match => continue,
            Kind::Host(patterns) => {
                let pattern_block = patterns
                    .iter()
                    .any(|(pattern, negated)| *negated || has_wildcard(pattern));
                if pattern_block && served.is_empty() {
                    notes.push(note(
                        Some(block.line),
                        None,
                        &format!(
                            "`{}` matches none of the hosts the file names: nothing of it is \
                             imported",
                            block.label()
                        ),
                    ));
                    continue;
                }
            }
            Kind::Global => {
                if served.is_empty() {
                    continue;
                }
            }
        }
        for directive in &block.directives {
            let keyword = directive.keyword.as_str();
            // A host reached through a ProxyCommand is not imported at all: said per host.
            if IMPORTED.contains(&keyword) || keyword == "proxycommand" {
                continue;
            }
            let written = format!("{} {}", directive.written, directive.args.join(" "));
            let why = if RUNS_A_PROGRAM.contains(&keyword) {
                "it runs a program, and an imported file never chooses one"
            } else {
                "the app has no field for it"
            };
            notes.push(note(
                Some(directive.line),
                None,
                &format!(
                    "`{}` ({}) is not imported: {why}",
                    written.trim(),
                    block.label()
                ),
            ));
        }
    }

    let mut servers: Vec<ImportedServer> = Vec::new();
    let mut profiles: Vec<ImportedProfile> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    for (alias, line) in &aliases {
        let options = effective(&blocks, alias);
        let id_name = file_name(alias);
        let id = format!("{folder}/{id_name}");
        if let Some(reason) = invalid_id_reason(&id) {
            notes.push(note(
                Some(*line),
                Some(alias),
                &format!("not imported: `{id}` cannot be a server's id ({reason})"),
            ));
            continue;
        }
        if !ids.insert(id.to_ascii_lowercase()) {
            notes.push(note(
                Some(*line),
                Some(alias),
                &format!("not imported: another host of the file is already `{id}`"),
            ));
            continue;
        }
        if id_name != *alias {
            notes.push(note(
                Some(*line),
                Some(alias),
                &format!("imported as `{id}`: its name has characters a file's cannot"),
            ));
        }
        // Reaching it directly would go around the way its file says to reach it.
        if let Some((directive, value)) = first(&options, "proxycommand")
            && !value.eq_ignore_ascii_case("none")
        {
            notes.push(note(
                Some(directive.line),
                Some(alias),
                &format!(
                    "not imported: it is reached through `ProxyCommand {}`, and an imported \
                     file never chooses a program to run; give it a network profile instead",
                    directive.args.join(" ")
                ),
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
                    &format!(
                        "`CertificateFile {value}`: only the first CertificateFile is imported"
                    ),
                ));
                continue;
            }
            match path_of(value, alias) {
                // The certificate's field takes no variables: written as it is.
                Ok(path) => server.certificate = Some(path),
                Err(why) => notes.push(note(
                    Some(directive.line),
                    Some(alias),
                    &format!("`CertificateFile {value}`: {why}"),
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
                        &format!("`{written} {value}` is not a number the app takes"),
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
                        &format!("`{written} {value}` is not imported: only yes or no"),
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
                        server.tunnel = Some(profile_name(&mut profiles, folder, value, profile));
                    }
                    Err(why) => {
                        notes.push(note(
                            Some(directive.line),
                            Some(alias),
                            &format!("not imported: `ProxyJump {value}` cannot be ({why})"),
                        ));
                        continue;
                    }
                }
            }
        }

        servers.push(ImportedServer {
            id: ConnectionId::new(id),
            alias: alias.clone(),
            line: *line,
            server,
        });
    }
    // A jump that is also a host of the file says the same of itself twice.
    let mut said = HashSet::new();
    notes.retain(|note| said.insert(note.to_string()));
    notes.sort_by_key(|note| note.line.unwrap_or(0));
    OpenSshImport {
        servers,
        profiles,
        notes,
    }
}

/// The name of the profile for `profile`: the one already made for the same hops, or a new one
/// named after the jumps (`openssh/via-bastion`).
fn profile_name(
    profiles: &mut Vec<ImportedProfile>,
    folder: &str,
    value: &str,
    profile: ProfileFile,
) -> String {
    if let Some(same) = profiles.iter().find(|known| known.profile == profile) {
        return same.name.clone();
    }
    let base = format!("{folder}/via-{}", file_name(value));
    let mut name = base.clone();
    let mut number = 2;
    while profiles.iter().any(|known| known.name == name) {
        name = format!("{base}-{number}");
        number += 1;
    }
    profiles.push(ImportedProfile {
        name: name.clone(),
        profile,
    });
    name
}

/// What writing an import did, file by file.
#[derive(Debug, Default)]
pub struct ImportWritten {
    pub written: Vec<PathBuf>,
    /// Already there: kept as they are, never replaced.
    pub kept: Vec<PathBuf>,
    /// Not written, with why.
    pub failed: Vec<(PathBuf, String)>,
}

/// Writes `import` into the personal folder `personal`: its profiles in `tunnels/`, its servers
/// in `servers/`. A file that is already there is kept and listed, never replaced; a server
/// whose profile could not be written is not written either.
pub fn save_openssh_import(personal: &Path, import: &OpenSshImport) -> ImportWritten {
    let mut done = ImportWritten::default();
    let mut missing_profiles: HashSet<&str> = HashSet::new();
    for imported in &import.profiles {
        let file = match profile_path(personal, &imported.name) {
            Ok(file) => file,
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed
                    .push((personal.join(&imported.name), error.to_string()));
                continue;
            }
        };
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        match save_personal_profile(personal, &imported.name, &imported.profile) {
            Ok(file) => done.written.push(file),
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed.push((file, error.to_string()));
            }
        }
    }
    for imported in &import.servers {
        let file = server_path(&personal.join(SERVERS_DIR), &imported.id);
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        if let Some(tunnel) = imported.server.tunnel.as_deref()
            && missing_profiles.contains(tunnel)
        {
            done.failed.push((
                file,
                format!("its network profile `{tunnel}` was not written"),
            ));
            continue;
        }
        match save_personal_server(personal, &imported.id, &imported.server) {
            Ok(file) => done.written.push(file),
            Err(error) => done.failed.push((file, error.to_string())),
        }
    }
    done
}
