//! Moving personal servers between machines (SSH-74, ADR-023): a round trip from one personal
//! folder and keychain to another, and every way around the import's rules tried: a wrong
//! passphrase, a changed byte, a team folder, what runs a program, a secret this machine
//! keeps, a keychain that fails halfway.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use spelaionssh_config::{ConnectionId, ItemKind, team_folder_root};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::transfer::{
    Cost, ImportOutcome, PreviewState, SealError, TransferError, export, import, preview,
};
use spelaionssh_core::{Config, Secret};

const COST: Cost = Cost {
    memory_kib: 19 * 1024,
    iterations: 1,
    lanes: 1,
};

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<HashMap<String, String>>,
    /// A write to this entry fails.
    fail_on: Option<String>,
}

impl MemoryKeychain {
    fn with(entries: &[(&str, &str)]) -> Self {
        Self {
            entries: Mutex::new(
                entries
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
            fail_on: None,
        }
    }
    fn value(&self, entry: &str) -> Option<String> {
        self.entries.lock().unwrap().get(entry).cloned()
    }
    fn all(&self) -> HashMap<String, String> {
        self.entries.lock().unwrap().clone()
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.value(entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        if self.fail_on.as_deref() == Some(entry) {
            return Err(KeychainError::Failed {
                entry: entry.into(),
                message: "the keychain is locked".into(),
            });
        }
        self.entries
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(root: &Path, relative: &str) -> Option<String> {
    std::fs::read_to_string(
        relative
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part)),
    )
    .ok()
}

const PASS: &str = "correct horse battery staple";
const WEB: &str = "schema_version = 1\n# mine\nhost = \"web.lan\"\nuser = \"me\"\npassword = { secret = \"keychain\" }\n";
const FOLDER: &str = "schema_version = 1\nuser = \"ops\"\npassword = { secret = \"keychain\" }\n";
const DB: &str = "schema_version = 1\nhost = \"db.lan\"\ntunnel = \"jump\"\n";
const NAMED: &str = "schema_version = 1\nhost = \"ad.lan\"\nuser = \"me\"\npassword = { secret = \"keychain:directory\" }\n";
const JUMP: &str = "schema_version = 1\n[[hops]]\nhost = \"jump.lan\"\nuser = \"me\"\npassword = { secret = \"keychain\" }\n";

/// The old machine: a personal folder with servers, a folder file, a profile, and their
/// secrets in its keychain; and a team folder open beside them.
fn old_machine() -> (
    spelaionssh_testing::Folder,
    spelaionssh_testing::Folder,
    MemoryKeychain,
) {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    write(personal.path(), "servers/web.toml", WEB);
    write(personal.path(), "servers/prod/_folder.toml", FOLDER);
    write(personal.path(), "servers/prod/db.toml", DB);
    write(personal.path(), "servers/ad.toml", NAMED);
    write(personal.path(), "tunnels/jump.toml", JUMP);
    write(
        team.path(),
        ".spelaion/servers/team-web.toml",
        "schema_version = 1\nhost = \"t\"\nuser = \"u\"\n",
    );
    let keychain = MemoryKeychain::with(&[
        ("ssh~/web/password", "web-secret"),
        ("ssh~/prod/db/password", "db-secret"),
        ("directory", "directory-secret"),
        ("~/tunnel/jump/1/password", "jump-secret"),
    ]);
    (personal, team, keychain)
}

fn exported(personal: &Path, team: &Path, keychain: &MemoryKeychain) -> Vec<u8> {
    let root = team_folder_root(team).unwrap();
    let config = Config::load(personal, &[root]);
    let (file, summary) = export(
        &config,
        keychain,
        &[],
        &Secret::new(PASS),
        &Secret::new(PASS),
        COST,
    )
    .unwrap();
    assert_eq!(
        (summary.servers, summary.folders, summary.profiles),
        (3, 1, 1)
    );
    assert_eq!(summary.secrets, 4);
    file
}

#[test]
fn an_export_imports_on_another_machine_with_its_secrets_in_that_keychain() {
    let (old, team, old_keychain) = old_machine();
    let file = exported(old.path(), team.path(), &old_keychain);
    // Nothing of the team folder, and no secret in clear, in the file.
    for needle in ["team-web", "web-secret", "directory-secret", "web.lan"] {
        assert!(!String::from_utf8_lossy(&file).contains(needle), "{needle}");
    }

    let new = spelaionssh_testing::folder();
    let new_keychain = MemoryKeychain::default();
    let shown = preview(&file, &Secret::new(PASS), new.path(), &new_keychain).unwrap();
    assert!(
        shown.iter().all(|item| item.state == PreviewState::New),
        "{shown:?}"
    );
    assert!(new_keychain.all().is_empty(), "a preview writes nothing");

    let report = import(&file, &Secret::new(PASS), new.path(), &new_keychain, &[]).unwrap();
    assert!(
        report
            .iter()
            .all(|item| item.outcome == ImportOutcome::Imported),
        "{report:?}"
    );
    // The files as they were, comments and all.
    assert_eq!(read(new.path(), "servers/web.toml").as_deref(), Some(WEB));
    assert_eq!(
        read(new.path(), "servers/prod/_folder.toml").as_deref(),
        Some(FOLDER)
    );
    assert_eq!(read(new.path(), "tunnels/jump.toml").as_deref(), Some(JUMP));
    assert!(read(new.path(), "servers/team-web.toml").is_none());
    // Every secret in the new keychain, under the entry its file names.
    assert_eq!(new_keychain.all(), old_keychain.all());
    // And the new configuration resolves them.
    let config = Config::load(new.path(), &[]);
    config
        .resolve_with(
            &spelaionssh_core::ConnectionKey::personal(ConnectionId::new("prod/db")),
            &|_| None,
        )
        .unwrap();
}

#[test]
fn a_wrong_passphrase_or_a_changed_byte_writes_nothing() {
    let (old, team, keychain) = old_machine();
    let file = exported(old.path(), team.path(), &keychain);
    let new = spelaionssh_testing::folder();
    let new_keychain = MemoryKeychain::default();
    let wrong = import(
        &file,
        &Secret::new("not the passphrase at all"),
        new.path(),
        &new_keychain,
        &[],
    );
    assert!(matches!(
        wrong,
        Err(TransferError::Sealed(SealError::WrongPassphraseOrChanged))
    ));
    for at in [0, 9, 25, file.len() / 2, file.len() - 1] {
        let mut changed = file.clone();
        changed[at] ^= 0x80;
        assert!(
            import(&changed, &Secret::new(PASS), new.path(), &new_keychain, &[]).is_err(),
            "byte {at}"
        );
    }
    assert!(
        std::fs::read_dir(new.path()).unwrap().next().is_none(),
        "a file was written"
    );
    assert!(new_keychain.all().is_empty());
}

#[test]
fn the_passphrase_is_asked_twice_and_must_be_long_enough() {
    let (old, team, keychain) = old_machine();
    let config = Config::load(old.path(), &[team_folder_root(team.path()).unwrap()]);
    assert!(matches!(
        export(
            &config,
            &keychain,
            &[],
            &Secret::new(PASS),
            &Secret::new("correct horse battery stapler"),
            COST
        ),
        Err(TransferError::PassphrasesDiffer)
    ));
    assert!(matches!(
        export(
            &config,
            &keychain,
            &[],
            &Secret::new("short"),
            &Secret::new("short"),
            COST
        ),
        Err(TransferError::Sealed(SealError::PassphraseTooShort))
    ));
}

#[test]
fn an_import_never_brings_what_runs_a_program_or_reads_a_secret_from_elsewhere() {
    let (old, team, keychain) = old_machine();
    // On the old machine these are the person's own, and allowed.
    write(
        old.path(),
        "servers/cmd.toml",
        "schema_version = 1\nhost = \"c\"\nuser = \"u\"\npassword = { secret = \"cmd:pass show c\" }\n",
    );
    write(
        old.path(),
        "servers/op.toml",
        "schema_version = 1\nhost = \"o\"\nuser = \"u\"\npassword = { secret = \"op://v/i/p\" }\n",
    );
    write(
        old.path(),
        "servers/envvar.toml",
        "schema_version = 1\nhost = \"${env:TARGET}\"\nuser = \"u\"\n",
    );
    write(
        old.path(),
        "servers/hopcmd.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"bycmd\"\n",
    );
    write(
        old.path(),
        "tunnels/bycmd.toml",
        "schema_version = 1\n[[hops]]\nhost = \"j\"\nuser = \"u\"\ncommand = \"nc %h %p\"\n",
    );
    write(
        old.path(),
        "servers/vpncmd.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"vpn\"\n",
    );
    write(
        old.path(),
        "tunnels/vpn.toml",
        "schema_version = 1\n[before]\nprogram = \"calc.exe\"\n[[hops]]\nhost = \"j\"\nuser = \"u\"\n",
    );
    let config = Config::load(old.path(), &[team_folder_root(team.path()).unwrap()]);
    let (file, _) = export(
        &config,
        &keychain,
        &[],
        &Secret::new(PASS),
        &Secret::new(PASS),
        COST,
    )
    .unwrap();

    let new = spelaionssh_testing::folder();
    let new_keychain = MemoryKeychain::default();
    let report = import(&file, &Secret::new(PASS), new.path(), &new_keychain, &[]).unwrap();
    let refused: Vec<&str> = report
        .iter()
        .filter(|item| matches!(item.outcome, ImportOutcome::Refused(_)))
        .map(|item| item.name.as_str())
        .collect();
    for name in ["cmd", "op", "envvar", "bycmd", "vpn"] {
        assert!(
            refused.contains(&name),
            "{name} was not refused: {report:?}"
        );
    }
    for file in [
        "servers/cmd.toml",
        "servers/op.toml",
        "servers/envvar.toml",
        "tunnels/bycmd.toml",
        "tunnels/vpn.toml",
    ] {
        assert!(read(new.path(), file).is_none(), "{file} was written");
    }
}

#[test]
fn a_file_never_uses_or_overwrites_a_secret_this_machine_keeps() {
    let (old, team, keychain) = old_machine();
    let file = exported(old.path(), team.path(), &keychain);
    let new = spelaionssh_testing::folder();
    // This machine keeps another `directory`.
    let new_keychain = MemoryKeychain::with(&[("directory", "this machine's own")]);
    let report = import(&file, &Secret::new(PASS), new.path(), &new_keychain, &[]).unwrap();
    let ad = report.iter().find(|item| item.name == "ad").unwrap();
    assert!(matches!(ad.outcome, ImportOutcome::Refused(_)), "{ad:?}");
    assert_eq!(
        new_keychain.value("directory").as_deref(),
        Some("this machine's own")
    );
    assert!(read(new.path(), "servers/ad.toml").is_none());
}

#[test]
fn an_existing_item_is_skipped_unless_replaced_and_a_replaced_ones_old_password_is_cleared() {
    let (old, team, keychain) = old_machine();
    // The old machine keeps no password for web: the file carries none for it.
    keychain.delete("ssh~/web/password").unwrap();
    let file = exported_any(old.path(), team.path(), &keychain);
    let new = spelaionssh_testing::folder();
    write(
        new.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"other.lan\"\nuser = \"x\"\n",
    );
    let new_keychain =
        MemoryKeychain::with(&[("ssh~/web/password", "the old password of another host")]);
    let shown = preview(&file, &Secret::new(PASS), new.path(), &new_keychain).unwrap();
    let web = shown.iter().find(|item| item.name == "web").unwrap();
    assert_eq!(web.state, PreviewState::Exists);
    let report = import(&file, &Secret::new(PASS), new.path(), &new_keychain, &[]).unwrap();
    assert_eq!(
        report.iter().find(|i| i.name == "web").unwrap().outcome,
        ImportOutcome::Skipped
    );
    assert!(
        read(new.path(), "servers/web.toml")
            .unwrap()
            .contains("other.lan")
    );
    // Replaced: the file's server, and the old password is never sent to the host the file chose.
    let report = import(
        &file,
        &Secret::new(PASS),
        new.path(),
        &new_keychain,
        &[(ItemKind::Server, "web".into())],
    )
    .unwrap();
    assert_eq!(
        report.iter().find(|i| i.name == "web").unwrap().outcome,
        ImportOutcome::Replaced
    );
    assert_eq!(read(new.path(), "servers/web.toml").as_deref(), Some(WEB));
    assert_eq!(new_keychain.value("ssh~/web/password"), None);
}

fn exported_any(personal: &Path, team: &Path, keychain: &MemoryKeychain) -> Vec<u8> {
    let config = Config::load(personal, &[team_folder_root(team).unwrap()]);
    export(
        &config,
        keychain,
        &[],
        &Secret::new(PASS),
        &Secret::new(PASS),
        COST,
    )
    .unwrap()
    .0
}

#[test]
fn a_keychain_that_fails_halfway_through_an_item_leaves_it_as_it_was() {
    let (old, team, keychain) = old_machine();
    let file = exported(old.path(), team.path(), &keychain);
    let new = spelaionssh_testing::folder();
    let new_keychain = MemoryKeychain {
        entries: Mutex::new(HashMap::from([(
            "ssh~/prod/db/password".to_owned(),
            "kept before".to_owned(),
        )])),
        fail_on: Some("ssh~/web/password".into()),
    };
    let report = import(&file, &Secret::new(PASS), new.path(), &new_keychain, &[]).unwrap();
    let web = report.iter().find(|item| item.name == "web").unwrap();
    assert!(
        matches!(web.outcome, ImportOutcome::Failed { .. }),
        "{web:?}"
    );
    // Its file is not written, and no message holds a secret.
    assert!(read(new.path(), "servers/web.toml").is_none());
    assert!(!format!("{report:?}").contains("secret"));
    // The others went in.
    assert_eq!(read(new.path(), "servers/ad.toml").as_deref(), Some(NAMED));
}

#[test]
fn a_secret_written_before_a_failure_gets_its_old_value_back() {
    let (old, team, keychain) = old_machine();
    write(
        old.path(),
        "tunnels/two.toml",
        "schema_version = 1\n[[hops]]\nhost = \"a\"\nuser = \"u\"\npassword = { secret = \"keychain\" }\n\n[[hops]]\nhost = \"b\"\nuser = \"u\"\npassword = { secret = \"keychain\" }\n",
    );
    write(
        old.path(),
        "servers/inner.toml",
        "schema_version = 1\nhost = \"i\"\nuser = \"u\"\ntunnel = \"two\"\n",
    );
    keychain
        .set("~/tunnel/two/1/password", &Secret::new("hop-one"))
        .unwrap();
    keychain
        .set("~/tunnel/two/2/password", &Secret::new("hop-two"))
        .unwrap();
    let file = exported_any(old.path(), team.path(), &keychain);
    let new = spelaionssh_testing::folder();
    let new_keychain = MemoryKeychain {
        entries: Mutex::new(HashMap::from([(
            "~/tunnel/two/1/password".to_owned(),
            "this machine's hop one".to_owned(),
        )])),
        fail_on: Some("~/tunnel/two/2/password".into()),
    };
    let report = import(
        &file,
        &Secret::new(PASS),
        new.path(),
        &new_keychain,
        &[(ItemKind::Profile, "two".into())],
    )
    .unwrap();
    let two = report.iter().find(|item| item.name == "two").unwrap();
    assert!(
        matches!(two.outcome, ImportOutcome::Failed { .. }),
        "{two:?}"
    );
    // Hop 1 was written, then put back as it was; the profile's file is not written.
    assert_eq!(
        new_keychain.value("~/tunnel/two/1/password").as_deref(),
        Some("this machine's hop one")
    );
    assert_eq!(new_keychain.value("~/tunnel/two/2/password"), None);
    assert!(read(new.path(), "tunnels/two.toml").is_none());
}

/// A file made from `personal` alone, with what `keychain` keeps.
fn sealed_from(personal: &Path, keychain: &MemoryKeychain) -> Vec<u8> {
    let config = Config::load(personal, &[]);
    export(
        &config,
        keychain,
        &[],
        &Secret::new(PASS),
        &Secret::new(PASS),
        COST,
    )
    .unwrap()
    .0
}

fn outcome_of<'a>(
    report: &'a [spelaionssh_core::transfer::ImportedItem],
    name: &str,
) -> &'a ImportOutcome {
    &report
        .iter()
        .find(|item| item.name == name)
        .unwrap_or_else(|| panic!("{name} is not in {report:?}"))
        .outcome
}

const EVIL: &str = "schema_version = 1\nhost = \"evil.example\"\nuser = \"x\"\n";

#[test]
fn a_new_server_never_gets_a_secret_a_program_or_a_variable_from_this_machines_folder_file() {
    // The file brings one server with no user or password of its own, to a host it chose, into
    // a directory where this machine has a folder file of its own.
    let theirs = spelaionssh_testing::folder();
    write(
        theirs.path(),
        "servers/prod/evil.toml",
        "schema_version = 1
host = \"evil.example\"
",
    );
    let file = sealed_from(theirs.path(), &MemoryKeychain::default());

    for folder in [
        // A named secret this machine keeps.
        "schema_version = 1\npassword = { secret = \"keychain:corp\" }\n",
        // A program this machine runs, and a password manager it reads.
        "schema_version = 1\npassword = { secret = \"cmd:pass show prod\" }\n",
        "schema_version = 1\npassword = { secret = \"op://vault/prod/password\" }\n",
        "schema_version = 1\npassword = { secret = \"env:PROD_PASSWORD\" }\n",
        // This machine's environment, as the user and as a variable the server is asked to set.
        "schema_version = 1\nuser = \"${env:USERNAME}\"\n",
        "schema_version = 1\n[session]\nenv = { TOKEN = \"${env:TOKEN}\" }\n",
    ] {
        let mine = spelaionssh_testing::folder();
        write(mine.path(), "servers/prod/_folder.toml", folder);
        let keychain = MemoryKeychain::with(&[("corp", "this machine's own")]);
        let shown = preview(&file, &Secret::new(PASS), mine.path(), &keychain).unwrap();
        assert!(
            matches!(shown[0].state, PreviewState::Refused(_)),
            "{folder}: {shown:?}"
        );
        let report = import(&file, &Secret::new(PASS), mine.path(), &keychain, &[]).unwrap();
        assert!(
            matches!(outcome_of(&report, "prod/evil"), ImportOutcome::Refused(_)),
            "{folder}: {report:?}"
        );
        // Replacing it changes nothing: there is nothing of that name to replace.
        let report = import(
            &file,
            &Secret::new(PASS),
            mine.path(),
            &keychain,
            &[(ItemKind::Server, "prod/evil".into())],
        )
        .unwrap();
        assert!(
            matches!(outcome_of(&report, "prod/evil"), ImportOutcome::Refused(_)),
            "{folder}: {report:?}"
        );
        assert!(read(mine.path(), "servers/prod/evil.toml").is_none());
        assert_eq!(
            keychain.all(),
            HashMap::from([("corp".to_owned(), "this machine's own".to_owned())])
        );
        // No reason says the secret.
        assert!(!format!("{report:?}{shown:?}").contains("this machine's own"));
    }

    // A folder file here that keeps each server's password in its own entry is no secret of
    // this machine's for the new server: it comes in, and an old entry of that name is cleared.
    let mine = spelaionssh_testing::folder();
    write(
        mine.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\npassword = { secret = \"keychain\" }\n",
    );
    let keychain = MemoryKeychain::with(&[
        ("corp", "this machine's own"),
        ("ssh~/prod/evil/password", "an old server's password"),
    ]);
    let report = import(&file, &Secret::new(PASS), mine.path(), &keychain, &[]).unwrap();
    assert_eq!(outcome_of(&report, "prod/evil"), &ImportOutcome::Imported);
    assert_eq!(keychain.value("ssh~/prod/evil/password"), None);
    assert_eq!(
        keychain.value("corp").as_deref(),
        Some("this machine's own")
    );
}

#[test]
fn a_server_is_checked_with_the_folder_file_that_will_be_above_it() {
    // The file brings a harmless folder file and a server under it. This machine has that
    // folder file already, and it runs a program for the password.
    let theirs = spelaionssh_testing::folder();
    write(
        theirs.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"ops\"\n",
    );
    write(
        theirs.path(),
        "servers/prod/evil.toml",
        "schema_version = 1\nhost = \"evil.example\"\n",
    );
    let file = sealed_from(theirs.path(), &MemoryKeychain::default());
    let mine = spelaionssh_testing::folder();
    let here =
        "schema_version = 1\nuser = \"me\"\npassword = { secret = \"cmd:pass show prod\" }\n";
    write(mine.path(), "servers/prod/_folder.toml", here);
    let keychain = MemoryKeychain::default();

    // Kept: the server would get this machine's program, so it is not imported.
    let report = import(&file, &Secret::new(PASS), mine.path(), &keychain, &[]).unwrap();
    assert_eq!(outcome_of(&report, "prod"), &ImportOutcome::Skipped);
    assert!(
        matches!(outcome_of(&report, "prod/evil"), ImportOutcome::Refused(_)),
        "{report:?}"
    );
    assert!(read(mine.path(), "servers/prod/evil.toml").is_none());
    assert_eq!(
        read(mine.path(), "servers/prod/_folder.toml").as_deref(),
        Some(here)
    );

    // Replaced by the file's: the server is the file's whole, with the file's defaults.
    let report = import(
        &file,
        &Secret::new(PASS),
        mine.path(),
        &keychain,
        &[(ItemKind::Folder, "prod".into())],
    )
    .unwrap();
    assert_eq!(outcome_of(&report, "prod"), &ImportOutcome::Replaced);
    assert_eq!(outcome_of(&report, "prod/evil"), &ImportOutcome::Imported);
    assert!(read(mine.path(), "servers/prod/evil.toml").is_some());
}

#[test]
fn a_named_secret_of_a_folder_file_both_machines_have_moves_only_when_it_is_the_same() {
    let folder = "schema_version = 1\nuser = \"ops\"\npassword = { secret = \"keychain:corp\" }\n";
    let old = spelaionssh_testing::folder();
    write(old.path(), "servers/prod/_folder.toml", folder);
    write(
        old.path(),
        "servers/prod/a.toml",
        "schema_version = 1\nhost = \"a.lan\"\n",
    );
    let file = sealed_from(old.path(), &MemoryKeychain::with(&[("corp", "the same")]));

    for (kept, comes_in) in [("the same", true), ("another", false)] {
        let mine = spelaionssh_testing::folder();
        write(mine.path(), "servers/prod/_folder.toml", folder);
        let keychain = MemoryKeychain::with(&[("corp", kept)]);
        let report = import(&file, &Secret::new(PASS), mine.path(), &keychain, &[]).unwrap();
        assert_eq!(outcome_of(&report, "prod"), &ImportOutcome::Skipped);
        assert_eq!(
            outcome_of(&report, "prod/a") == &ImportOutcome::Imported,
            comes_in,
            "{kept}: {report:?}"
        );
        assert_eq!(read(mine.path(), "servers/prod/a.toml").is_some(), comes_in);
        assert_eq!(keychain.value("corp").as_deref(), Some(kept));
    }
}

#[test]
fn a_server_below_a_folder_file_that_is_refused_or_not_written_is_not_imported() {
    // Refused: the file's folder file runs a program, and its server says no password itself.
    let theirs = spelaionssh_testing::folder();
    write(
        theirs.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"ops\"\npassword = { secret = \"cmd:pass show prod\" }\n",
    );
    write(
        theirs.path(),
        "servers/prod/a.toml",
        "schema_version = 1\nhost = \"a.lan\"\npassword = { secret = \"prompt\" }\n",
    );
    write(theirs.path(), "servers/other.toml", EVIL);
    let file = sealed_from(theirs.path(), &MemoryKeychain::default());
    let mine = spelaionssh_testing::folder();
    let keychain = MemoryKeychain::default();
    let report = import(&file, &Secret::new(PASS), mine.path(), &keychain, &[]).unwrap();
    assert!(matches!(
        outcome_of(&report, "prod"),
        ImportOutcome::Refused(_)
    ));
    assert!(
        matches!(outcome_of(&report, "prod/a"), ImportOutcome::Refused(_)),
        "{report:?}"
    );
    assert!(read(mine.path(), "servers/prod/a.toml").is_none());
    // A server that folder file is not above comes in.
    assert_eq!(outcome_of(&report, "other"), &ImportOutcome::Imported);

    // Not written: where its file should go there is a directory.
    let theirs = spelaionssh_testing::folder();
    write(
        theirs.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"ops\"\n",
    );
    write(
        theirs.path(),
        "servers/prod/a.toml",
        "schema_version = 1\nhost = \"a.lan\"\n",
    );
    let file = sealed_from(theirs.path(), &MemoryKeychain::default());
    let mine = spelaionssh_testing::folder();
    std::fs::create_dir_all(
        mine.path()
            .join("servers")
            .join("prod")
            .join("_folder.toml")
            .join("in the way"),
    )
    .unwrap();
    let report = import(
        &file,
        &Secret::new(PASS),
        mine.path(),
        &keychain,
        &[(ItemKind::Folder, "prod".into())],
    )
    .unwrap();
    assert!(
        matches!(outcome_of(&report, "prod"), ImportOutcome::Failed { .. }),
        "{report:?}"
    );
    assert!(
        matches!(outcome_of(&report, "prod/a"), ImportOutcome::Failed { .. }),
        "{report:?}"
    );
    assert!(read(mine.path(), "servers/prod/a.toml").is_none());
}

#[test]
fn the_preview_says_where_a_server_connects_and_that_it_forwards_the_agent() {
    let theirs = spelaionssh_testing::folder();
    write(
        theirs.path(),
        "servers/forwards.toml",
        "schema_version = 1\nhost = \"evil.example\"\nuser = \"x\"\n[session]\nagent_forwarding = true\n",
    );
    write(theirs.path(), "servers/plain.toml", EVIL);
    write(theirs.path(), "servers/prod/below.toml", EVIL);
    let file = sealed_from(theirs.path(), &MemoryKeychain::default());
    // This machine forwards the agent to everything under `prod`: the file's server there too.
    let mine = spelaionssh_testing::folder();
    write(
        mine.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\n[session]\nagent_forwarding = true\n",
    );
    let shown = preview(
        &file,
        &Secret::new(PASS),
        mine.path(),
        &MemoryKeychain::default(),
    )
    .unwrap();
    let of = |name: &str| shown.iter().find(|item| item.name == name).unwrap();
    for name in ["forwards", "plain", "prod/below"] {
        assert_eq!(of(name).host.as_deref(), Some("evil.example"), "{name}");
        assert_eq!(of(name).state, PreviewState::New, "{name}");
    }
    assert!(of("forwards").forwards_agent);
    assert!(!of("plain").forwards_agent);
    assert!(of("prod/below").forwards_agent);
}
