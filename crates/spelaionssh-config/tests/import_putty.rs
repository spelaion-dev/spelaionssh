//! Import from PuTTY's saved sessions (CONN-7, SSH-70): a registry export written for the tests,
//! with an SSH jump server that is another saved session, proxies with a stored password (HTTP
//! and SOCKS 4), one the app cannot take, Telnet, a serial line and PuTTY's own defaults, gives the
//! expected servers, network profiles and report, read as the registry editor writes it
//! (UTF-16) or as text; written to a personal folder, every server resolves. The same sessions
//! as files of `~/.putty/sessions` give the same servers. No test reads this computer's
//! registry or anyone's real sessions.

#[path = "support/passwords.rs"]
mod passwords;

use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, ForwardKind, ProfileProxy, ProfileProxyKind,
    Protocol, PuttySessionsError, ResolvedEndpoint, USER_FILE, import_putty,
    putty_sessions_from_dir, putty_sessions_from_reg, save_import,
};

use passwords::Saved;

const REG: &str = include_str!("fixtures/putty/sessions.reg");
const PROXY_PASSWORD: &str = "made-up-proxy-password";

fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

#[test]
fn a_registry_export_imports_to_the_expected_tree_and_report() {
    let mut notes = Vec::new();
    let sessions = putty_sessions_from_reg(&utf16(REG), &mut notes).expect("read");
    let names: Vec<&str> = sessions.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Default Settings",
            "bastion",
            "web 1",
            "web2",
            "app via proxy",
            "old socks",
            "through a command",
            "core switch",
            "console",
            "no host",
        ]
    );
    // Read as text it is the same.
    let mut text_notes = Vec::new();
    assert_eq!(
        putty_sessions_from_reg(REG.as_bytes(), &mut text_notes).unwrap(),
        sessions
    );
    let mut import = import_putty(&sessions, "putty");
    notes.append(&mut import.notes);
    import.notes = notes;

    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "putty/bastion",
            "putty/web-1",
            "putty/web2",
            "putty/app-via-proxy",
            "putty/old-socks",
            "putty/core-switch",
        ]
    );
    let server = |id: &str| {
        &import
            .servers
            .iter()
            .find(|s| s.id.as_str() == id)
            .unwrap()
            .server
    };

    let bastion = server("putty/bastion");
    assert_eq!(bastion.host, "bastion.example.test");
    assert_eq!(bastion.port, None, "22 is the default");
    assert_eq!(bastion.user.as_deref(), Some("ops"));
    assert_eq!(
        bastion.identity_file.as_deref(),
        Some(r"C:\Users\ana\keys\ops.ppk"),
        "a .ppk key is read as it is"
    );
    assert_eq!(
        bastion.auth.as_deref(),
        Some(
            &[
                AuthMethod::Agent,
                AuthMethod::Key,
                AuthMethod::KeyboardInteractive,
                AuthMethod::Password
            ][..]
        )
    );
    assert_eq!(bastion.terminal, None, "PuTTY's default xterm says nothing");
    assert_eq!(bastion.tunnel, None);

    let web = server("putty/web-1");
    assert_eq!(web.name.as_deref(), Some("web 1"));
    assert_eq!(web.port, Some(2222));
    assert_eq!(web.user.as_deref(), Some("ana"));
    assert_eq!(web.tunnel.as_deref(), Some("putty/via-bastion"));
    assert_eq!(web.keepalive_interval, Some(30));
    assert_eq!(
        web.terminal.as_ref().and_then(|t| t.term_type.as_deref()),
        Some("xterm-256color")
    );
    let session = web.session.as_ref().expect("session");
    assert_eq!(session.agent_forwarding, Some(true));
    assert_eq!(session.x11, None);
    assert_eq!(session.log, Some(true));
    assert_eq!(
        session
            .env
            .as_ref()
            .and_then(|env| env.get("LANG"))
            .map(String::as_str),
        Some("C.UTF-8")
    );
    let forwards = web.forwards.as_ref().expect("forwards");
    assert_eq!(forwards.len(), 2, "{forwards:?}");
    assert_eq!(forwards[0].kind, ForwardKind::Local);
    assert_eq!(
        (
            forwards[0].port,
            forwards[0].to_host.as_deref(),
            forwards[0].to_port
        ),
        (8080, Some("localhost"), Some(80))
    );
    assert_eq!(forwards[1].kind, ForwardKind::Dynamic);
    assert!(forwards.iter().all(|forward| forward.starts_with_session()));

    // The jump is another saved session, so the hop is that session's host, user and key; the
    // two servers that go through it share one profile.
    let web2 = server("putty/web2");
    assert_eq!(web2.host, "web2.example.test");
    assert_eq!(web2.user.as_deref(), Some("deploy"), "user@host");
    assert_eq!(web2.tunnel.as_deref(), Some("putty/via-bastion"));
    assert_eq!(import.profiles.len(), 3, "{:#?}", import.profiles);
    let jump = &import.profiles[0];
    assert_eq!(jump.name, "putty/via-bastion");
    assert_eq!(jump.profile.hops.len(), 1);
    assert_eq!(jump.profile.hops[0].host, "bastion.example.test");
    assert_eq!(jump.profile.hops[0].user, "ops");
    assert_eq!(
        jump.profile.hops[0].identity_file.as_deref(),
        Some(r"C:\Users\ana\keys\ops.ppk")
    );

    // An HTTP proxy is the profile's proxy; its stored password is never imported: the
    // keychain is asked, and it is empty until the person answers.
    let app = server("putty/app-via-proxy");
    assert_eq!(
        app.tunnel.as_deref(),
        Some("putty/via-http-proxy.example.test")
    );
    let proxy = import.profiles[1].profile.proxy.as_ref().expect("proxy");
    assert_eq!(proxy.host, "proxy.example.test");
    assert_eq!(proxy.port, 3128);
    assert_eq!(proxy.user.as_deref(), Some("ana"));
    assert_eq!(
        proxy.password.as_ref().map(|p| p.secret.as_str()),
        Some("keychain")
    );

    // A SOCKS4 proxy: its user id, and no password, stored or asked, since SOCKS4 has none.
    assert_eq!(
        server("putty/old-socks").tunnel.as_deref(),
        Some("putty/via-socks4-socks.example.test")
    );
    assert_eq!(
        import.profiles[2].profile.proxy,
        Some(ProfileProxy {
            kind: ProfileProxyKind::Socks4,
            host: "socks.example.test".into(),
            port: 1080,
            user: Some("ana".into()),
            password: None,
        })
    );

    let switch = server("putty/core-switch");
    assert_eq!(switch.protocol, Some(Protocol::Telnet));
    assert_eq!(switch.port, None, "23 is Telnet's default");
    assert_eq!(switch.user, None);

    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    let has = |part: &str| report.iter().any(|line| line.contains(part));
    assert!(
        has("(Default Settings): PuTTY's default settings are not a server"),
        "{report:#?}"
    );
    assert!(has("(web 1): imported as `putty/web-1`"), "{report:#?}");
    assert!(
        has("the forward `L0.0.0.0:9000=db.example.test:5432` is not imported"),
        "{report:#?}"
    );
    assert!(has("(web 1): compression is not imported"), "{report:#?}");
    assert!(
        has("PuTTY's file `C:\\logs\\&H.log` is not imported"),
        "{report:#?}"
    );
    assert!(has("(bastion): 4 more of PuTTY's settings"), "{report:#?}");
    assert!(
        has("(app via proxy): the proxy's stored password is not imported"),
        "{report:#?}"
    );
    assert!(
        has("(old socks): the proxy's stored password is not imported: SOCKS4 has none"),
        "{report:#?}"
    );
    assert!(
        has("(old socks): PuTTY looked up the server's name on this computer (`ProxyDNS`)"),
        "{report:#?}"
    );
    assert!(
        has(
            "(through a command): not imported: it is reached through the local command `plink.exe -nc %host:%port gw.example.test`"
        ),
        "{report:#?}"
    );
    assert!(
        has("(console): not imported: it is a session of `serial`"),
        "{report:#?}"
    );
    assert!(
        has("(no host): not imported: it names no host"),
        "{report:#?}"
    );
    assert!(
        has("SshHostKeys]` is not one of PuTTY's saved sessions: not read"),
        "{report:#?}"
    );
    // Every note about a session names its line in the export.
    assert!(
        import.notes.iter().all(|note| note.line.is_some()),
        "{report:#?}"
    );

    // The stored password is nowhere in what the import gives.
    assert!(!format!("{import:?}").contains(PROXY_PASSWORD));
}

#[test]
fn a_putty_import_written_to_the_personal_folder_resolves_and_holds_no_password() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join(USER_FILE),
        "schema_version = 1\n\n[vars]\nname = \"ana\"\n",
    )
    .unwrap();
    let sessions = putty_sessions_from_reg(REG.as_bytes(), &mut Vec::new()).unwrap();
    let import = import_putty(&sessions, "putty");
    let written = save_import(root, &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    assert_eq!(written.written.len(), 9, "{:?}", written.written);

    let config = Config::load(root, &[]);
    for imported in &import.servers {
        config
            .resolve(&personal(imported.id.as_str()))
            .unwrap_or_else(|error| panic!("{}: {error:?}", imported.id.as_str()));
    }
    let web = config.resolve(&personal("putty/web-1")).unwrap();
    let ResolvedEndpoint::Ssh { server } = &web.endpoint else {
        panic!("SSH");
    };
    assert_eq!(server.user, "ana");
    let hops: Vec<(&str, &str)> = web
        .route
        .hops
        .iter()
        .map(|hop| (hop.host.as_str(), hop.user.as_str()))
        .collect();
    assert_eq!(hops, [("bastion.example.test", "ops")]);

    for file in &written.written {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(!text.contains(PROXY_PASSWORD), "{}", file.display());
    }
}

#[test]
fn the_files_of_putty_sessions_give_the_same_servers_as_the_registry() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("web%201"),
        "HostName=web1.example.test\nPortNumber=2222\nProtocol=ssh\nUserName=ana\n\
         ProxyMethod=6\nProxyHost=bastion\nProxyPort=22\nAgentFwd=1\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("bastion"),
        "HostName=bastion.example.test\nPortNumber=22\nProtocol=ssh\nUserName=ops\n",
    )
    .unwrap();
    let sessions = putty_sessions_from_dir(dir.path()).expect("read");
    let import = import_putty(&sessions, "putty");
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["putty/bastion", "putty/web-1"]);
    let web = &import.servers[1].server;
    assert_eq!(web.port, Some(2222));
    assert_eq!(web.tunnel.as_deref(), Some("putty/via-bastion"));
    assert_eq!(
        web.session.as_ref().and_then(|s| s.agent_forwarding),
        Some(true)
    );
    // A file has no lines to name.
    assert!(import.servers.iter().all(|s| s.line.is_none()));
}

/// Before PuTTY 0.58 a SOCKS proxy was `ProxyType` 2, with its version apart.
#[test]
fn an_old_puttys_socks_version_chooses_the_proxys_protocol() {
    for (version, kind) in [
        ("4", ProfileProxyKind::Socks4),
        ("5", ProfileProxyKind::Socks5),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("old"),
            format!("HostName=old.example.test\nProtocol=ssh\nProxyType=2\nProxySOCKSVersion={version}\nProxyHost=gw\nProxyPort=1081\n"),
        )
        .unwrap();
        let import = import_putty(&putty_sessions_from_dir(dir.path()).unwrap(), "putty");
        let proxy = import.profiles[0].profile.proxy.as_ref().unwrap();
        assert_eq!((proxy.kind, proxy.port), (kind, 1081), "SOCKS {version}");
    }
}

/// Every text of PuTTY's that lands in a field where the app replaces variables is read back as
/// PuTTY has it, and the ones in a field that takes none are written as they are.
#[test]
fn a_dollar_of_a_session_reads_back_as_putty_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = |name: &str, lines: &str| {
        std::fs::write(dir.path().join(name), lines).unwrap();
    };
    for (name, method) in [("socks4", 1), ("socks5", 2), ("http", 3), ("jump", 6)] {
        let proxy = "ProxyHost=gw$${x}\nProxyUsername=ops${user.a}$\n";
        session(
            name,
            &format!("HostName=h.example.test\nUserName=ana\nProxyMethod={method}\n{proxy}"),
        );
    }
    session(
        "all%24%24%7Bx%7D",
        "HostName=h$${x}\nUserName=ana${user.a}$\nPublicKeyFile=/k$${x}.ppk\n\
         DetachedCertificate=/c$${x}.pub\nTerminalType=t$${x}\nEnvironment=A$$B=v$${x}\n\
         PortForwardings=L8080=d$${x}:80\n",
    );
    session("US%24%20box", "HostName=h.example.test\nUserName=ana\n");

    let import = import_putty(&putty_sessions_from_dir(dir.path()).unwrap(), "putty");
    let root = tempfile::tempdir().unwrap();
    let written = save_import(root.path(), &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    let config = Config::load(root.path(), &[]);
    let resolve = |id: &str| {
        config
            .resolve(&personal(id))
            .unwrap_or_else(|error| panic!("{id}: {error:?}"))
    };

    for id in ["putty/socks4", "putty/socks5", "putty/http"] {
        let proxy = resolve(id).route.proxy.expect("proxy");
        assert_eq!(proxy.host, "gw$${x}", "{id}");
        assert_eq!(proxy.user.as_deref(), Some("ops${user.a}$"), "{id}");
    }
    let hop = resolve("putty/jump").route.hops.remove(0);
    assert_eq!(hop.host, "gw$${x}");
    assert_eq!(hop.user, "ops${user.a}$");

    let all = resolve("putty/all$${x}");
    assert_eq!(all.name, "all$${x}");
    let ResolvedEndpoint::Ssh { server } = &all.endpoint else {
        panic!("SSH");
    };
    assert_eq!(server.host, "h$${x}");
    assert_eq!(server.user, "ana${user.a}$");
    let key = server.identity_file.as_ref().expect("key");
    assert!(key.ends_with("k$${x}.ppk"), "{key:?}");
    let certificate = server.certificate.as_ref().expect("certificate");
    assert!(certificate.ends_with("c$${x}.pub"), "{certificate:?}");
    assert_eq!(all.terminal.term_type, "t$${x}");
    assert_eq!(all.session.env, [("A$$B".to_owned(), "v$${x}".to_owned())]);
    assert_eq!(all.forwards[0].to_host.as_deref(), Some("d$${x}"));

    // The tree shows a name as its file has it: one that reads as itself is not escaped.
    let plain = import
        .servers
        .iter()
        .find(|server| server.alias == "US$ box")
        .expect("imported");
    assert_eq!(plain.server.name.as_deref(), Some("US$ box"));
    assert_eq!(resolve(plain.id.as_str()).name, "US$ box");
}

/// PuTTY's `ProxyDNS`: 0 looks the server's name up here, 2 leaves it to the proxy, and 1 (or
/// no value), its default, looks it up here for SOCKS4 only. A network profile has no field for
/// it and the app always gives the proxy the name, so the report says when PuTTY did not.
#[test]
fn a_name_putty_looked_up_here_is_reported_since_the_proxy_gets_it() {
    let (socks4, socks5, http, jump) = (1, 2, 3, 6);
    let name = "h.example.test";
    for (host, method, dns, reported) in [
        (name, socks4, None, true),
        (name, socks4, Some(0), true),
        (name, socks4, Some(1), true),
        (name, socks4, Some(2), false),
        (name, socks5, None, false),
        (name, socks5, Some(0), true),
        (name, socks5, Some(1), false),
        (name, socks5, Some(2), false),
        (name, http, Some(0), true),
        (name, http, Some(1), false),
        (name, jump, Some(0), true),
        (name, jump, Some(1), false),
        // An address has no name to look up, and no proxy is no one to give it to.
        ("ana@192.0.2.7", socks4, Some(0), false),
        ("[2001:db8::7]", socks5, Some(0), false),
        (name, 0, Some(0), false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let dns_line = dns.map_or(String::new(), |dns| format!("ProxyDNS={dns}\n"));
        std::fs::write(
            dir.path().join("web"),
            format!("HostName={host}\nProxyMethod={method}\nProxyHost=gw\n{dns_line}"),
        )
        .unwrap();
        let import = import_putty(&putty_sessions_from_dir(dir.path()).unwrap(), "putty");
        assert_eq!(import.servers.len(), 1);
        let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
        let case = format!("{host}, ProxyMethod {method}, ProxyDNS {dns:?}: {report:#?}");
        let said = report.iter().any(|line| line.contains("ProxyDNS"));
        assert_eq!(said, reported, "{case}");
        // It is read, so it is not one of the settings the report only counts.
        assert_eq!(import.notes.len(), usize::from(reported), "{case}");
    }
}

#[test]
fn what_is_not_a_registry_export_is_refused_with_its_line() {
    assert_eq!(
        putty_sessions_from_reg(b"HostName=x\n", &mut Vec::new()),
        Err(PuttySessionsError::NotARegistryExport)
    );
    let broken = "Windows Registry Editor Version 5.00\n\n\
                  [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\a]\n\
                  \"HostName\"=\"unclosed\n";
    match putty_sessions_from_reg(broken.as_bytes(), &mut Vec::new()) {
        Err(PuttySessionsError::RegistryExport { line, .. }) => assert_eq!(line, 4),
        other => panic!("{other:?}"),
    }
}

#[test]
fn hostile_session_names_stay_inside_the_folder() {
    let reg = "Windows Registry Editor Version 5.00\n\n\
               [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\..%2F..%2Fescape]\n\
               \"HostName\"=\"x.example.test\"\n\n\
               [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\con]\n\
               \"HostName\"=\"y.example.test\"\n\n\
               [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\dollar]\n\
               \"HostName\"=\"$HOME.example.test\"\n";
    let sessions = putty_sessions_from_reg(reg.as_bytes(), &mut Vec::new()).unwrap();
    assert_eq!(sessions[0].name, "../../escape");
    let import = import_putty(&sessions, "putty");
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["putty/escape", "putty/dollar"]);
    // A `$` of PuTTY's is a `$`, never a variable.
    assert_eq!(import.servers[1].server.host, "$$HOME.example.test");
    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    assert!(
        report
            .iter()
            .any(|line| line.contains("(con): not imported")),
        "{report:#?}"
    );
}
