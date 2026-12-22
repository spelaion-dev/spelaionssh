//! The team repository template (SSH-89, `templates/team-repository/`): what the guide tells a
//! team to copy must pass `spelaionssh check --strict`, load, and resolve once trusted and given
//! each person's values, so the guide's first connection works as written.

#[path = "support/passwords.rs"]
mod passwords;

use std::collections::BTreeMap;
use std::path::PathBuf;

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, Listing, ResolveError, check_team_folder,
    set_user_variables, team_folder_root,
};

use passwords::Saved;

fn template() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/team-repository")
}

#[test]
fn the_template_passes_the_strict_check() {
    let report = check_team_folder(&template()).unwrap();
    assert!(report.findings.is_empty(), "{:#?}", report.findings);
    assert!(report.servers >= 2 && report.profiles >= 1, "{report:?}");
}

#[test]
fn the_template_loads_and_its_first_connection_asks_only_each_persons_values() {
    let personal = tempfile::tempdir().unwrap();
    let root = team_folder_root(&template()).unwrap();
    let load = || Config::load(personal.path(), std::slice::from_ref(&root));
    let config = load();
    assert!(config.problems().is_empty(), "{:#?}", config.problems());
    assert!(
        config
            .list()
            .iter()
            .all(|summary| matches!(summary.listing, Listing::Server(_)))
    );
    let web = ConnectionKey::in_folder(root.clone(), ConnectionId::new("prod/web-1"));
    // Nothing is used before it is trusted (the guide's step 6).
    assert!(matches!(
        config.resolve_with(&web, &|_| None),
        Err(ResolveError::Untrusted { .. })
    ));
    // Trusted: what is missing is each person's own values, all together.
    trust_in_memory(&load(), &root);
    match load().resolve_with(&web, &|_| None) {
        Err(ResolveError::MissingVariables { names }) => {
            assert_eq!(names, ["user.name", "user.key"]);
        }
        other => panic!("{other:?}"),
    }
    set_user_variables(
        personal.path(),
        &BTreeMap::from([
            ("name".to_owned(), "ana".to_owned()),
            ("key".to_owned(), "~/.ssh/id_ed25519".to_owned()),
        ]),
    )
    .unwrap();
    let resolved = load().resolve_with(&web, &|_| None).unwrap();
    assert_eq!(resolved.route.hops.len(), 1, "through the bastion");
}

/// Trusts the template folder: the trust file goes to the personal folder, never the template.
fn trust_in_memory(config: &Config, root: &spelaionssh_config::FolderRoot) {
    let file = config
        .trust_folder(root, &mut Saved::default())
        .unwrap()
        .file;
    assert!(file.starts_with(config.personal_folder()));
}
