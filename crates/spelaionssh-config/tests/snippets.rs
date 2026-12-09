//! The person's snippets (WORK-9, SSH-73): one file each under `ssh/snippets/`, saved, deleted,
//! exported and imported, a broken file shown beside the rest.

use std::fs;

use spelaionssh_config::{
    SNIPPET_SCHEMA_URL, SnippetFile, SnippetFileError, SnippetImport, delete_snippet,
    export_snippets, import_snippets, load_snippets, save_snippet,
};

/// A second command a broken line would run.
const SECOND: &str = "rm -rf ~";

fn snippet(name: &str, line: &str) -> SnippetFile {
    SnippetFile {
        schema_version: 1,
        name: Some(name.into()),
        description: None,
        line: line.into(),
        keys: None,
        button: None,
    }
}

#[test]
fn a_saved_snippet_is_a_file_of_its_own_and_lists_back() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path();
    let id = save_snippet(
        personal,
        None,
        &snippet("Disk: free", "df -h ${server.host}"),
    )
    .unwrap();
    assert_eq!(id, "Disk- free");
    // A second one of the same name has its own file.
    let second = save_snippet(personal, None, &snippet("Disk: free", "df -h")).unwrap();
    assert_eq!(second, "Disk- free-2");
    let text = fs::read_to_string(personal.join("ssh/snippets/Disk- free.toml")).unwrap();
    assert!(
        text.starts_with(&format!("#:schema {SNIPPET_SCHEMA_URL}\n")),
        "{text}"
    );

    let mut pinned = snippet("Uptime", "uptime");
    pinned.keys = Some("Ctrl+Alt+U".into());
    pinned.button = Some(true);
    save_snippet(personal, Some("ops/uptime"), &pinned).unwrap();

    let (snippets, problems) = load_snippets(personal);
    assert!(problems.is_empty(), "{problems:?}");
    let ids: Vec<&str> = snippets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["Disk- free", "Disk- free-2", "ops/uptime"]);
    let uptime = &snippets[2];
    assert_eq!(uptime.name, "Uptime");
    assert_eq!(uptime.keys.as_deref(), Some("Ctrl+Alt+U"));
    assert!(uptime.button);
    assert!(!snippets[0].button);

    // Edited in place, then deleted.
    save_snippet(
        personal,
        Some("ops/uptime"),
        &snippet("Uptime", "uptime -p"),
    )
    .unwrap();
    let (snippets, _) = load_snippets(personal);
    assert_eq!(snippets[2].line, "uptime -p");
    delete_snippet(personal, "ops/uptime").unwrap();
    assert!(matches!(
        delete_snippet(personal, "ops/uptime"),
        Err(SnippetFileError::NotFound(_))
    ));
    assert_eq!(load_snippets(personal).0.len(), 2);
}

#[test]
fn a_line_that_is_not_a_snippet_s_is_never_saved() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path();
    let broken = format!("ls\r{SECOND}");
    for line in ["", broken.as_str(), "echo ${HOME}"] {
        assert!(matches!(
            save_snippet(personal, None, &snippet("bad", line)),
            Err(SnippetFileError::Invalid(_))
        ));
    }
    assert!(matches!(
        save_snippet(personal, Some("../escape"), &snippet("x", "ls")),
        Err(SnippetFileError::Invalid(_))
    ));
    assert!(!personal.join("ssh").exists());
}

#[test]
fn a_broken_file_is_named_and_the_rest_still_load() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path();
    let snippets = personal.join("ssh/snippets");
    fs::create_dir_all(&snippets).unwrap();
    fs::write(
        snippets.join("good.toml"),
        "schema_version = 1\nline = \"uptime\"\n",
    )
    .unwrap();
    fs::write(
        snippets.join("shell.toml"),
        "schema_version = 1\nline = \"echo ${PATH}\"\n",
    )
    .unwrap();
    fs::write(
        snippets.join("two.toml"),
        format!("schema_version = 1\nline = \"\"\"\nls\n{SECOND}\"\"\"\n"),
    )
    .unwrap();
    fs::write(
        snippets.join("unknown.toml"),
        "schema_version = 1\nline = \"ls\"\nrun = \"x\"\n",
    )
    .unwrap();
    fs::write(
        snippets.join("newer.toml"),
        "schema_version = 2\nline = \"ls\"\n",
    )
    .unwrap();

    let (found, problems) = load_snippets(personal);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "good");
    assert_eq!(problems.len(), 4, "{problems:?}");
    let shell = problems
        .iter()
        .find(|p| p.file.ends_with("shell.toml"))
        .unwrap();
    assert_eq!(shell.line, Some(2));
    assert!(shell.message.contains("$${PATH}"), "{}", shell.message);
    let two = problems
        .iter()
        .find(|p| p.file.ends_with("two.toml"))
        .unwrap();
    assert!(two.message.contains("line break"), "{}", two.message);
}

#[test]
fn an_export_imports_what_is_new_and_leaves_what_is_here() {
    let from = tempfile::tempdir().unwrap();
    save_snippet(from.path(), Some("uptime"), &snippet("Uptime", "uptime")).unwrap();
    let mut pinned = snippet("Host", "echo ${server.host}");
    pinned.button = Some(true);
    save_snippet(from.path(), Some("ops/host"), &pinned).unwrap();
    let text = export_snippets(&load_snippets(from.path()).0).unwrap();

    let to = tempfile::tempdir().unwrap();
    save_snippet(to.path(), Some("uptime"), &snippet("Mine", "uptime -p")).unwrap();
    let file = to.path().join("export.toml");
    let report = import_snippets(to.path(), &file, &text).unwrap();
    assert_eq!(
        report,
        [
            ("ops/host".to_owned(), SnippetImport::Imported),
            ("uptime".to_owned(), SnippetImport::Exists),
        ]
    );
    let (snippets, _) = load_snippets(to.path());
    assert_eq!(snippets[0].line, "echo ${server.host}");
    assert!(snippets[0].button);
    assert_eq!(snippets[1].line, "uptime -p");

    // An exported line that is not a snippet's, or an id that leaves the folder, is refused.
    let hostile = "schema_version = 1\n[[snippet]]\nid = \"../../servers/x\"\nline = \"ls\"\n\
                   [[snippet]]\nid = \"bad\"\nline = \"echo ${env:TOKEN}\"\n";
    let report = import_snippets(to.path(), &file, hostile).unwrap();
    assert!(
        matches!(report[0].1, SnippetImport::Refused(_)),
        "{report:?}"
    );
    assert!(
        matches!(report[1].1, SnippetImport::Refused(_)),
        "{report:?}"
    );
    assert!(!to.path().join("ssh/snippets/bad.toml").exists());
}
