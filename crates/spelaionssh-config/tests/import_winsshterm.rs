//! Import from WinSSHTerm's connections file (CONN-7, SSH-70): a file written for the tests,
//! with folders, a jump server shared by two connections, a SOCKS 5 and a SOCKS 4 proxy, a
//! local command, RDP and VNC clients, a tool of the person's and attributes this import does
//! not know, gives the expected tree and report; written to a personal folder, every server
//! resolves. No test reads anyone's real WinSSHTerm file or key file.

#[path = "support/passwords.rs"]
mod passwords;

use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, FilesProtocol, ProfileProxy, ProfileProxyKind,
    ResolvedEndpoint, USER_FILE, WinSshTermError, import_winsshterm, save_import,
};

use passwords::Saved;

const XML: &str = include_str!("fixtures/winsshterm/connections.xml");
const STORED_PASSWORD: &str = "bWFkZS11cC1lbmNyeXB0ZWQ=";

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

#[test]
fn a_connections_file_imports_to_the_expected_tree_and_report() {
    let import = import_winsshterm(XML, "winsshterm").expect("read");

    // The tree: the file's folders, in its order.
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "winsshterm/Production/EU/web-eu-1",
            "winsshterm/Production/EU/web-eu-2",
            "winsshterm/Production/db",
            "winsshterm/Production/legacy",
            "winsshterm/Desktops/win-desk",
            "winsshterm/Desktops/vnc-box",
            "winsshterm/Desktops/scripted",
            "winsshterm/newer",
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

    let web1 = server("winsshterm/Production/EU/web-eu-1");
    assert_eq!(web1.host, "web-eu-1.example.test");
    assert_eq!(web1.port, None, "22 is the default");
    assert_eq!(web1.description.as_deref(), Some("Front web"));
    assert_eq!(web1.user.as_deref(), Some("deploy"));
    assert_eq!(web1.identity_file.as_deref(), Some(r"C:\Keys\deploy.ppk"));
    assert_eq!(
        web1.certificate.as_deref(),
        Some(r"C:\Keys\deploy-cert.pub")
    );
    assert_eq!(
        web1.auth.as_deref(),
        Some(
            &[
                AuthMethod::Agent,
                AuthMethod::Key,
                AuthMethod::KeyboardInteractive,
                AuthMethod::Password
            ][..]
        )
    );
    assert_eq!(web1.session, None, "\"don't forward\" X11");
    assert_eq!(
        web1.files.as_ref().and_then(|files| files.protocol),
        Some(FilesProtocol::Sftp)
    );
    assert_eq!(
        web1.tunnel.as_deref(),
        Some("winsshterm/via-jump.example.test")
    );

    // One profile per distinct jump server or proxy, shared.
    let web2 = server("winsshterm/Production/EU/web-eu-2");
    assert_eq!(web2.port, Some(2222));
    assert_eq!(web2.tunnel, web1.tunnel);
    assert_eq!(
        web2.files.as_ref().and_then(|files| files.protocol),
        Some(FilesProtocol::Scp)
    );
    assert_eq!(import.profiles.len(), 3, "{:#?}", import.profiles);
    let jump = &import.profiles[0];
    assert_eq!(jump.name, "winsshterm/via-jump.example.test");
    let jump = jump.profile.way_to_open().unwrap();
    assert_eq!(jump.hops[0].host, "jump.example.test");
    assert_eq!(jump.hops[0].user, "ops");
    assert_eq!(jump.hops[0].port, None);

    let db = server("winsshterm/Production/db");
    assert_eq!(db.user.as_deref(), Some("${user.name}"));
    assert_eq!(
        db.tunnel.as_deref(),
        Some("winsshterm/via-socks-socks.example.test")
    );
    let way = import.profiles[1].profile.way_to_open().unwrap();
    let socks = way.proxy.expect("proxy");
    assert_eq!(socks.kind, ProfileProxyKind::Socks5);
    assert_eq!(
        (socks.host.as_str(), socks.port),
        ("socks.example.test", 1080)
    );
    let legacy = server("winsshterm/Production/legacy");
    assert_eq!(
        legacy.tunnel.as_deref(),
        Some("winsshterm/via-socks4-socks4.example.test")
    );
    assert_eq!(
        import.profiles[2].profile.way_to_open().unwrap().proxy,
        Some(ProfileProxy {
            kind: ProfileProxyKind::Socks4,
            host: "socks4.example.test".into(),
            port: 1081,
            user: Some("ops".into()),
            password: None,
        })
    );

    // RDP and VNC clients: the server's tool of that name, opening instead of a terminal, on
    // the file's port.
    let desk = server("winsshterm/Desktops/win-desk");
    assert_eq!(desk.name.as_deref(), Some("win desk"));
    assert_eq!(desk.port, None, "3389 is RDP's port, not SSH's");
    let tools = desk.tools.as_ref().expect("tools");
    assert_eq!(tools[0].name, "rdp");
    assert_eq!(tools[0].port, None, "3389 is the tool's default");
    assert_eq!(tools[0].open, Some(true));
    let vnc = server("winsshterm/Desktops/vnc-box");
    let tools = vnc.tools.as_ref().expect("tools");
    assert_eq!((tools[0].name.as_str(), tools[0].port), ("vnc", Some(5901)));

    // A tool of the person's is never imported as something that runs.
    let scripted = server("winsshterm/Desktops/scripted");
    assert_eq!(scripted.tools, None);
    assert_eq!(scripted.session.as_ref().and_then(|s| s.x11), Some(true));

    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    let has = |part: &str| report.iter().any(|line| line.contains(part));
    assert!(
        has("(web-eu-2): its stored password is not imported: WinSSHTerm keeps it encrypted"),
        "{report:#?}"
    );
    assert!(!has("(legacy)"), "nothing of it was left out: {report:#?}");
    assert!(
        has("(win desk): imported as `winsshterm/Desktops/win-desk`"),
        "{report:#?}"
    );
    assert!(
        has("(scripted): its launch tool `My PowerShell tool` is not imported"),
        "{report:#?}"
    );
    assert!(
        has(
            "(gw): not imported: it is reached through the local command `plink.exe -nc %host:%port gw.example.test`"
        ),
        "{report:#?}"
    );
    assert!(
        has("(nowhere): not imported: it names no host"),
        "{report:#?}"
    );
    assert!(
        has(
            "(newer): not imported, as this import does not know them yet: `SomeNewerField`, `AnotherOne`"
        ),
        "{report:#?}"
    );
    // Every note names its line in the file.
    assert!(
        import.notes.iter().all(|note| note.line.is_some()),
        "{report:#?}"
    );
    // Neither a stored password nor the value of an attribute this import does not know is
    // in what it gives.
    let everything = format!("{import:?}");
    assert!(!everything.contains(STORED_PASSWORD));
    assert!(!everything.contains("made-up-value"));
}

#[test]
fn a_winsshterm_import_written_to_the_personal_folder_resolves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join(USER_FILE),
        "schema_version = 1\n\n[vars]\nname = \"ana\"\n",
    )
    .unwrap();
    let import = import_winsshterm(XML, "winsshterm").unwrap();
    let written = save_import(root, &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    assert_eq!(written.written.len(), 11, "{:?}", written.written);
    assert!(
        root.join("servers/winsshterm/Production/EU/web-eu-1.toml")
            .is_file()
    );

    let config = Config::load(root, &[]);
    for imported in &import.servers {
        config
            .resolve(&personal(imported.id.as_str()))
            .unwrap_or_else(|error| panic!("{}: {error:?}", imported.id.as_str()));
    }
    let web = config
        .resolve(&personal("winsshterm/Production/EU/web-eu-1"))
        .unwrap();
    let ResolvedEndpoint::Ssh { server } = &web.endpoint else {
        panic!("SSH");
    };
    assert_eq!(server.user, "deploy");
    let hops: Vec<(&str, &str)> = web
        .route
        .hops
        .iter()
        .map(|hop| (hop.host.as_str(), hop.user.as_str()))
        .collect();
    assert_eq!(hops, [("jump.example.test", "ops")]);
    for file in &written.written {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(!text.contains(STORED_PASSWORD), "{}", file.display());
    }
}

#[test]
fn what_is_not_winsshterms_file_is_refused() {
    assert!(matches!(
        import_winsshterm("not xml", "winsshterm"),
        Err(WinSshTermError::NotXml(_))
    ));
    assert_eq!(
        import_winsshterm("<mRemoteNG/>", "winsshterm"),
        Err(WinSshTermError::NotWinSshTerm("mRemoteNG".into()))
    );
    // A DTD is refused: no entity of a file is ever expanded.
    let dtd = "<!DOCTYPE x [<!ENTITY a 'aaaa'>]><WinSSHTerm><Node Name='&a;' Type='Connection' \
               Hostname='h.example.test'/></WinSSHTerm>";
    assert!(matches!(
        import_winsshterm(dtd, "winsshterm"),
        Err(WinSshTermError::NotXml(_))
    ));
}

/// Every text of the file that lands in a field where the app replaces variables is read back
/// as the file has it, and the ones in a field that takes none are written as they are.
#[test]
fn a_dollar_of_the_file_reads_back_as_winsshterm_has_it() {
    let mut nodes = String::from(
        "<Node Name='all$${x}' Type='Connection' Hostname='h$${x}' Descr='d$${x}' \
         Username='ana${user.a}$' PrivateKey='/k$${x}.ppk' Certificate='/c$${x}.pub'/>\
         <Node Name='US$ box' Type='Connection' Hostname='h.example.test' Username='ana'/>",
    );
    for kind in ["socks4", "socks5", "http", "jump"] {
        nodes += &format!(
            "<Node Name='{kind}' Type='Connection' Hostname='h.example.test' Username='ana' \
             pSshProxy='enabled' pType='{kind}' "
        );
        nodes += "pHost='gw$${x}' pUser='ops${user.a}$'/>";
    }
    let xml = format!("<WinSSHTerm Version='1'>{nodes}</WinSSHTerm>");
    let import = import_winsshterm(&xml, "winsshterm").unwrap();
    let root = tempfile::tempdir().unwrap();
    let written = save_import(root.path(), &import, &mut Saved::default());
    assert!(written.failed.is_empty(), "{:?}", written.failed);
    let config = Config::load(root.path(), &[]);
    let resolve = |id: &str| {
        config
            .resolve(&personal(id))
            .unwrap_or_else(|error| panic!("{id}: {error:?}"))
    };

    for id in ["winsshterm/socks4", "winsshterm/socks5", "winsshterm/http"] {
        let proxy = resolve(id).route.proxy.expect("proxy");
        assert_eq!(proxy.host, "gw$${x}", "{id}");
        assert_eq!(proxy.user.as_deref(), Some("ops${user.a}$"), "{id}");
    }
    let hop = resolve("winsshterm/jump").route.hops.remove(0);
    assert_eq!(hop.host, "gw$${x}");
    assert_eq!(hop.user, "ops${user.a}$");

    let imported = |alias: &str| {
        import
            .servers
            .iter()
            .find(|server| server.alias == alias)
            .expect("imported")
    };
    let all = imported("all$${x}");
    assert_eq!(all.server.description.as_deref(), Some("d$${x}"));
    let all = resolve(all.id.as_str());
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

    // The tree shows a name as its file has it: one that reads as itself is not escaped.
    let plain = imported("US$ box");
    assert_eq!(plain.server.name.as_deref(), Some("US$ box"));
    assert_eq!(resolve(plain.id.as_str()).name, "US$ box");
}

#[test]
fn hostile_names_stay_inside_the_folder() {
    let xml = "<WinSSHTerm Version='1'>\
               <Node Name='..' Type='Container'>\
               <Node Name='../../escape' Type='Connection' Hostname='x.example.test'/>\
               </Node>\
               <Node Name='con' Type='Connection' Hostname='y.example.test'/>\
               <Node Name='dup' Type='Connection' Hostname='a.example.test'/>\
               <Node Name='dup' Type='Connection' Hostname='b.example.test'/>\
               </WinSSHTerm>";
    let import = import_winsshterm(xml, "winsshterm").unwrap();
    let ids: Vec<&str> = import.servers.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["winsshterm/host/escape", "winsshterm/dup"]);
    let report: Vec<String> = import.notes.iter().map(ToString::to_string).collect();
    assert!(
        report
            .iter()
            .any(|line| line.contains("(con): not imported")),
        "{report:#?}"
    );
    assert!(
        report
            .iter()
            .any(|line| line.contains("(dup): not imported: another connection")),
        "{report:#?}"
    );
}
