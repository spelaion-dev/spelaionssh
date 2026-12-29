//! The keys page's list (SSH-135): every key file a server names, its variables replaced, with
//! the servers that use it; a server of a team folder that is not trusted names nothing; a key
//! unlocked until the app closes says so. No server is reached.

use std::path::Path;

use spelaionssh_config::FolderRoot;
use spelaionssh_core::keys::{KeyEntry, canonical, keys};
use spelaionssh_core::{Config, KeyFile, Prompts, Secret};

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn server(name: &str, identity: &str) -> String {
    format!(
        "schema_version = 1\nname = \"{name}\"\nhost = \"h\"\nuser = \"u\"\nauth = [\"key\"]\n\
         identity_file = '{identity}'\n"
    )
}

#[test]
fn every_key_a_server_names_is_listed_with_its_servers() {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    let keys_dir = spelaionssh_testing::folder();
    let id_a = keys_dir.path().join("id_a");
    let id_b = keys_dir.path().join("id_b");
    std::fs::write(&id_a, "not a key").unwrap();
    write(
        personal.path(),
        "user.toml",
        &format!("[vars]\nkeys = '{}'\n", keys_dir.path().display()),
    );
    write(
        personal.path(),
        "servers/web.toml",
        &server("Web", &id_a.display().to_string()),
    );
    write(
        personal.path(),
        "servers/db.toml",
        &server("Db", &id_a.display().to_string()),
    );
    // A variable names the key: it is listed as replaced.
    write(
        personal.path(),
        "servers/api.toml",
        &server("Api", "${user.keys}/id_b"),
    );
    write(
        personal.path(),
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"sw\"\n",
    );
    // A team folder not trusted: its server's key is not listed.
    let id_team = keys_dir.path().join("id_team");
    write(
        team.path(),
        ".spelaion/servers/t.toml",
        &server("Team", &id_team.display().to_string()),
    );
    let config = Config::load(personal.path(), &[FolderRoot::new(team.path())]);
    let prompts = Prompts::new();
    let unlocked = prompts.unlocked_keys();
    unlocked.keep(&canonical(&id_a), &Secret::new("passphrase"));

    let listed = keys(&config, &prompts);
    let find = |path: &Path| -> &KeyEntry {
        listed
            .iter()
            .find(|entry| entry.path == path)
            .unwrap_or_else(|| panic!("{} listed in {listed:?}", path.display()))
    };
    let a = find(&id_a);
    assert_eq!(a.servers, ["Db", "Web"]);
    assert_eq!(a.file, KeyFile::Unreadable);
    assert!(a.unlocked);
    let b = find(&id_b);
    assert_eq!(b.servers, ["Api"]);
    assert_eq!(b.file, KeyFile::Missing);
    assert!(!b.unlocked);
    assert!(
        listed.iter().all(|entry| entry.path != id_team),
        "{listed:?}"
    );
    // Nothing of a passphrase is in what the page gets.
    assert!(
        !format!("{listed:?}").contains("passphrase\""),
        "{listed:?}"
    );

    // Locked: no longer unlocked.
    unlocked.forget(&canonical(&id_a));
    assert!(
        !keys(&config, &prompts)
            .iter()
            .any(|entry| entry.unlocked && entry.path == id_a)
    );
}

/// SSH-163: a key file the person added to the page is listed, with no server, after a
/// restart; removed, it is not.
#[test]
fn a_key_the_person_added_is_listed_until_removed() {
    let personal = spelaionssh_testing::folder();
    let keys_dir = spelaionssh_testing::folder();
    let deploy = keys_dir.path().join("id_deploy");
    std::fs::write(&deploy, "not a key").unwrap();
    spelaionssh_config::add_key_file(personal.path(), &deploy.display().to_string()).unwrap();
    let prompts = Prompts::new();
    let listed = keys(&Config::load(personal.path(), &[]), &prompts);
    let entry = listed
        .iter()
        .find(|entry| entry.path == deploy)
        .expect("listed");
    assert!(entry.added);
    assert!(entry.servers.is_empty());
    assert!(!entry.in_keychain);
    spelaionssh_config::remove_key_file(personal.path(), &deploy).unwrap();
    assert!(
        keys(&Config::load(personal.path(), &[]), &prompts)
            .iter()
            .all(|entry| entry.path != deploy)
    );
}
