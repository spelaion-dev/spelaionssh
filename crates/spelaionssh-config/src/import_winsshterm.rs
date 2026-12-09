//! Import from WinSSHTerm's connections file, `connections.xml` (CONN-7, SSH-70): each
//! connection becomes a personal server in the folders it was in, each different jump server
//! or proxy a network profile shared by the connections that went the same way, and the report
//! says the rest, line by line: nothing is dropped silently.
//!
//! The file is a tree of `<Node>`s under `<WinSSHTerm>`: a `Type="Container"` is a folder, a
//! `Type="Connection"` a connection, with its fields as attributes. WinSSHTerm's own format is
//! not published; the attributes read here are the ones its author's migration tool writes
//! (Migrate2WinSSHTerm): `Name`, `Descr`, `Username`, `Password`, `PrivateKey`, `Hostname`,
//! `Port`, `Certificate`, `LaunchToolInt`, `sX11`, `cfProt`, and the proxy's `pSshProxy`,
//! `pType`, `pHost`, `pPort`, `pUser` and `pTelnetCmd`. Any other attribute of a connection is
//! named in the report, never its value, which may be a secret.
//!
//! What is never imported, and why the report says so:
//! - a stored password: WinSSHTerm keeps it encrypted with its own key file, which this import
//!   never reads; the server asks for it the first time, and the keychain can keep it then;
//! - a connection reached through a proxy the app cannot take (SOCKS 4, a local command):
//!   reaching it directly would go around the way its file says to reach it, so it is not
//!   imported at all;
//! - a launch tool that is a script of the person's: an imported file never chooses something
//!   to run.

use std::collections::BTreeSet;

use crate::folder::invalid_id_reason;
use crate::import::{
    ConnectionImport, DEFAULT_USER, ImportNote, ImportedProfile, ImportedServer, file_name, note,
    profile_name,
};
use crate::model::{
    FilesProtocol, FilesSection, SCHEMA_VERSION, ServerFile, SessionSection, ToolUse,
};
use crate::profiles::{ProfileFile, ProfileHop, ProfileProxy, ProfileProxyKind};
use crate::{AuthMethod, ConnectionId};

/// Why WinSSHTerm's file could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WinSshTermError {
    #[error("it is not an XML file: {0}")]
    NotXml(String),
    #[error("it is not WinSSHTerm's connections file: its root is <{0}>, not <WinSSHTerm>")]
    NotWinSshTerm(String),
}

/// The attributes of a connection this import reads. Any other is named in the report.
const KNOWN: [&str; 19] = [
    "Name",
    "Type",
    "Expanded",
    "Descr",
    "Username",
    "Password",
    "PrivateKey",
    "Hostname",
    "Port",
    "Certificate",
    "LaunchToolInt",
    "sX11",
    "cfProt",
    "pSshProxy",
    "pType",
    "pHost",
    "pPort",
    "pUser",
    "pTelnetCmd",
];

/// A text for a field where the app replaces variables: a `$` of the file stays a `$`.
fn literal(text: &str) -> String {
    text.replace('$', "$$")
}

/// A connection's attribute that says something: `None` when absent or empty.
fn said<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute(name)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn port_of(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|port| *port > 0)
}

/// The ways a server or hop tries: the agent, its key, the questions the server asks, then a
/// password.
fn auth_for(has_key: bool) -> Vec<AuthMethod> {
    let mut methods = vec![AuthMethod::Agent];
    if has_key {
        methods.push(AuthMethod::Key);
    }
    methods.push(AuthMethod::KeyboardInteractive);
    methods.push(AuthMethod::Password);
    methods
}

/// The way to a connection that its proxy gives: nothing, a profile, or why it cannot be
/// imported.
enum Route {
    Direct,
    Profile(Box<ProfileFile>, String),
    Refused(String),
}

fn route_of(node: roxmltree::Node<'_, '_>) -> Route {
    let enabled =
        said(node, "pSshProxy").is_some_and(|value| value.eq_ignore_ascii_case("enabled"));
    if !enabled {
        return Route::Direct;
    }
    let kind = said(node, "pType").unwrap_or_default();
    let host = said(node, "pHost");
    let port = said(node, "pPort").and_then(port_of);
    let user = said(node, "pUser");
    let lower = kind.to_ascii_lowercase();
    let proxy = |kind: ProfileProxyKind, default_port: u16, label: &str| match host {
        None => Route::Refused("its proxy names no host".into()),
        Some(host) => Route::Profile(
            Box::new(ProfileFile {
                schema_version: SCHEMA_VERSION,
                keepalive_interval: None,
                keepalive_count: None,
                connect_timeout: None,
                proxy: Some(ProfileProxy {
                    kind,
                    host: host.to_owned(),
                    port: port.unwrap_or(default_port),
                    user: user.map(str::to_owned),
                    password: None,
                }),
                ssm: None,
                kubernetes: None,
                hops: Vec::new(),
            }),
            format!("{label}-{}", file_name(host)),
        ),
    };
    match lower.as_str() {
        "socks5" => proxy(ProfileProxyKind::Socks5, 1080, "socks"),
        "http" => proxy(ProfileProxyKind::Http, 80, "http"),
        "socks4" => Route::Refused(
            "it goes through a SOCKS 4 proxy, which the app does not have yet".into(),
        ),
        "local" => Route::Refused(format!(
            "it is reached through the local command `{}`, and an imported file never chooses a \
             program to run; give it a network profile instead",
            said(node, "pTelnetCmd").unwrap_or_default()
        )),
        _ if lower.contains("jump") => match host {
            None => Route::Refused("its jump server names no host".into()),
            Some(host) => {
                let hop = ProfileHop {
                    host: literal(host),
                    port: port.filter(|port| *port != 22),
                    user: user.map(literal).unwrap_or_else(|| DEFAULT_USER.to_owned()),
                    auth: auth_for(false),
                    identity_file: None,
                    password: None,
                    command: None,
                };
                Route::Profile(
                    Box::new(ProfileFile {
                        schema_version: SCHEMA_VERSION,
                        keepalive_interval: None,
                        keepalive_count: None,
                        connect_timeout: None,
                        proxy: None,
                        ssm: None,
                        kubernetes: None,
                        hops: vec![hop],
                    }),
                    file_name(host),
                )
            }
        },
        _ => Route::Refused(format!(
            "its proxy is of a kind this import does not know (`{kind}`)"
        )),
    }
}

/// What a launch tool becomes: the server's tool of that name, which opens instead of a
/// terminal, or why it is not imported.
fn tool_of(name: &str, port: Option<u16>) -> Result<Option<ToolUse>, String> {
    let (tool, default_port) = match name.to_ascii_lowercase().as_str() {
        "" => return Ok(None),
        "rdp client" => ("rdp", 3389),
        "vnc client" => ("vnc", 5900),
        "http client" => ("browser", 80),
        _ => {
            return Err(format!(
                "its launch tool `{name}` is not imported: a tool of your own is a program, and \
                 an imported file never chooses one to run"
            ));
        }
    };
    Ok(Some(ToolUse {
        name: tool.to_owned(),
        port: port.filter(|port| *port != default_port),
        open: Some(true),
        scheme: None,
        path: None,
    }))
}

/// Everything about one connection, as the walk over the tree finds it.
struct Walk<'a> {
    folder: &'a str,
    text: &'a str,
    notes: Vec<ImportNote>,
    servers: Vec<ImportedServer>,
    profiles: Vec<ImportedProfile>,
    ids: BTreeSet<String>,
}

impl Walk<'_> {
    fn line_of(&self, node: roxmltree::Node<'_, '_>) -> usize {
        let start = node.range().start.min(self.text.len());
        self.text[..start].matches('\n').count() + 1
    }

    fn walk(&mut self, parent: roxmltree::Node<'_, '_>, folders: &[String]) {
        for node in parent.children().filter(roxmltree::Node::is_element) {
            let line = self.line_of(node);
            if node.tag_name().name() != "Node" {
                self.notes.push(note(
                    Some(line),
                    None,
                    &format!(
                        "<{}> is not a folder or a connection: not read",
                        node.tag_name().name()
                    ),
                ));
                continue;
            }
            let name = node.attribute("Name").unwrap_or_default().trim().to_owned();
            match node.attribute("Type").unwrap_or_default() {
                "Container" => {
                    let mut inside = folders.to_vec();
                    inside.push(file_name(&name));
                    self.walk(node, &inside);
                }
                "Connection" => self.connection(node, line, &name, folders),
                other => self.notes.push(note(
                    Some(line),
                    Some(&name),
                    &format!(
                        "not imported: a node of type `{other}` is not a folder or a connection"
                    ),
                )),
            }
        }
    }

    fn connection(
        &mut self,
        node: roxmltree::Node<'_, '_>,
        line: usize,
        name: &str,
        folders: &[String],
    ) {
        let mut notes = Vec::new();
        let mut say = |message: &str| notes.push(note(Some(line), Some(name), message));
        let Some(host) = said(node, "Hostname") else {
            say("not imported: it names no host");
            self.notes.append(&mut notes);
            return;
        };
        let id_name = file_name(name);
        let mut parts = vec![self.folder.to_owned()];
        parts.extend(folders.iter().cloned());
        parts.push(id_name.clone());
        let id = parts.join("/");
        let refused = if let Some(reason) = invalid_id_reason(&id) {
            Some(format!(
                "not imported: `{id}` cannot be a server's id ({reason})"
            ))
        } else if self.ids.contains(&id.to_ascii_lowercase()) {
            Some(format!(
                "not imported: another connection of its folder is already `{id}`"
            ))
        } else {
            None
        };
        if let Some(why) = refused {
            say(&why);
            self.notes.append(&mut notes);
            return;
        }
        let tunnel = match route_of(node) {
            Route::Refused(why) => {
                say(&format!("not imported: {why}"));
                self.notes.append(&mut notes);
                return;
            }
            Route::Direct => None,
            Route::Profile(profile, label) => Some(profile_name(
                &mut self.profiles,
                &format!("{}/via-{label}", self.folder),
                *profile,
            )),
        };
        if id_name != name {
            say(&format!(
                "imported as `{id}`: its name has characters a file's cannot"
            ));
        }

        let port = said(node, "Port").and_then(port_of);
        if let Some(written) = said(node, "Port")
            && port.is_none()
        {
            say(&format!("`Port {written}` is not a port: 22 is used"));
        }
        let mut server = ServerFile::new(literal(host));
        server.name = Some(name.to_owned());
        server.description = said(node, "Descr").map(str::to_owned);
        server.tunnel = tunnel;
        match tool_of(said(node, "LaunchToolInt").unwrap_or_default(), port) {
            // The port is the tool's: the server's SSH port is its own default.
            Ok(Some(tool)) => server.tools = Some(vec![tool]),
            Ok(None) => server.port = port.filter(|port| *port != 22),
            Err(why) => {
                say(&why);
                server.port = port.filter(|port| *port != 22);
            }
        }
        let key = said(node, "PrivateKey");
        server.user = Some(
            said(node, "Username")
                .map(literal)
                .unwrap_or_else(|| DEFAULT_USER.to_owned()),
        );
        server.auth = Some(auth_for(key.is_some()));
        // A `.ppk` key is read as it is.
        server.identity_file = key.map(literal);
        server.certificate = said(node, "Certificate").map(str::to_owned);
        if said(node, "Password").is_some() {
            say(
                "its stored password is not imported: WinSSHTerm keeps it encrypted with its own \
                 key file, which this import never reads; it is asked the first time, and the \
                 keychain can keep it then",
            );
        }

        let mut session = SessionSection::default();
        if let Some(x11) = said(node, "sX11") {
            match x11.to_ascii_lowercase().as_str() {
                "don't forward" | "dont forward" | "no" | "false" | "disabled" => {}
                "forward" | "yes" | "true" | "enabled" => session.x11 = Some(true),
                _ => say(&format!("its X11 setting `{x11}` is not imported")),
            }
        }
        server.session = (session != SessionSection::default()).then_some(session);
        if let Some(protocol) = said(node, "cfProt") {
            let protocol = match protocol.to_ascii_lowercase().as_str() {
                "sftp" => Some(FilesProtocol::Sftp),
                "scp" => Some(FilesProtocol::Scp),
                _ => {
                    say(&format!(
                        "its protocol for copying files `{protocol}` is not imported: SFTP, and \
                         SCP where there is none"
                    ));
                    None
                }
            };
            server.files = protocol.map(|protocol| FilesSection {
                protocol: Some(protocol),
                ..FilesSection::default()
            });
        }

        let unknown: Vec<&str> = node
            .attributes()
            .map(|attribute| attribute.name())
            .filter(|name| !KNOWN.contains(name))
            .collect();
        if !unknown.is_empty() {
            say(&format!(
                "not imported, as this import does not know them yet: {}",
                unknown
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if node.children().any(|child| child.is_element()) {
            say("what is inside a connection's node is not read");
        }

        self.ids.insert(id.to_ascii_lowercase());
        self.notes.append(&mut notes);
        self.servers.push(ImportedServer {
            id: ConnectionId::new(id),
            alias: name.to_owned(),
            line: Some(line),
            server,
        });
    }
}

/// Reads WinSSHTerm's connections file and says what it gives: a server under `folder` (an id
/// folder of `servers/`, such as `winsshterm`), in the file's folders, for each connection, a
/// network profile under `folder` of `tunnels/` for each different jump server or proxy, and
/// the report. Nothing is written.
pub fn import_winsshterm(text: &str, folder: &str) -> Result<ConnectionImport, WinSshTermError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let document = roxmltree::Document::parse(text)
        .map_err(|error| WinSshTermError::NotXml(error.to_string()))?;
    let root = document.root_element();
    if root.tag_name().name() != "WinSSHTerm" {
        return Err(WinSshTermError::NotWinSshTerm(
            root.tag_name().name().to_owned(),
        ));
    }
    let mut walk = Walk {
        folder,
        text,
        notes: Vec::new(),
        servers: Vec::new(),
        profiles: Vec::new(),
        ids: BTreeSet::new(),
    };
    if let Some(version) = root.attribute("Version")
        && version != "1"
    {
        walk.notes.push(note(
            Some(1),
            None,
            &format!(
                "the file is of WinSSHTerm's version {version}, and this import reads version 1: \
                 check what it gives"
            ),
        ));
    }
    walk.walk(root, &[]);
    walk.notes.sort_by_key(|note| note.line.unwrap_or(0));
    Ok(ConnectionImport {
        servers: walk.servers,
        profiles: walk.profiles,
        notes: walk.notes,
    })
}
