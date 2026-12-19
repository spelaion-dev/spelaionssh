//! `docs/mcp-security.md` names the test that proves each of its claims (SSH-65). This keeps
//! the names true: every `file: test` it cites must be a test in that file, so renaming or
//! removing one fails here until the document says what proves the claim now. A test of the
//! page's scripts (`.mjs`) is cited by its name, as `test("…")` declares it, and a smoke step by
//! its `name: "…"`.

use std::path::Path;

#[test]
fn every_test_the_threat_model_names_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let document = std::fs::read_to_string(root.join("docs/mcp-security.md")).unwrap();
    let cited: Vec<(String, String)> = document
        .lines()
        .filter_map(|line| {
            let quoted = line.trim().strip_prefix("- `")?.strip_suffix('`')?;
            let (file, test) = quoted.split_once(": ")?;
            Some((file.to_owned(), test.to_owned()))
        })
        .collect();
    assert!(cited.len() >= 20, "too few tests cited: {cited:?}");
    for (file, test) in &cited {
        let source = std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|error| panic!("{file}, cited by docs/mcp-security.md: {error}"));
        let declared = if file.ends_with(".mjs") {
            let quoted = serde_json::to_string(test).unwrap();
            source.lines().any(|line| {
                let line = line.trim_start();
                line.starts_with(&format!("test({quoted},"))
                    || line.starts_with(&format!("name: {quoted},"))
            })
        } else {
            source.lines().any(|line| {
                line.trim_start().starts_with(&format!("async fn {test}()"))
                    || line.trim_start().starts_with(&format!("fn {test}()"))
            })
        };
        assert!(
            declared,
            "{file} has no test {test}, which docs/mcp-security.md cites"
        );
    }
}
