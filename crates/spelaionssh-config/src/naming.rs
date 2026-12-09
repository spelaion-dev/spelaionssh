//! The id of a new server or cluster: what its file is called, chosen from the name a person
//! gave it.

use crate::folder::{SERVERS_DIR, TEAM_DIR, invalid_id_reason, server_path};
use crate::{Config, ConnectionId, FolderRoot};

/// The id when a name leaves nothing usable.
const FALLBACK_ID: &str = "server";

impl Config {
    /// A free id for a new server of the personal folder, at the top of `servers/`, made from
    /// `name`: the characters a file's name cannot have become `-`, and `-2`, `-3`… is added
    /// until no server has it (letter case aside, as Windows compares names) and no file is
    /// there. The id is the file's name only: the name shown stays the one given.
    pub fn new_personal_id(&self, name: &str) -> ConnectionId {
        self.new_id_in(None, name)
    }

    /// [`new_personal_id`](Self::new_personal_id) in the layer `folder`: the personal folder
    /// (`None`) or an open team folder's `servers/`.
    pub fn new_id_in(&self, folder: Option<&FolderRoot>, name: &str) -> ConnectionId {
        let base = id_from_name(name);
        let servers = match folder {
            None => self.personal_folder().join(SERVERS_DIR),
            Some(root) => root.as_path().join(TEAM_DIR).join(SERVERS_DIR),
        };
        let taken = |id: &ConnectionId| {
            self.list().iter().any(|summary| {
                summary.key.folder.as_ref() == folder
                    && summary.key.id.as_str().to_lowercase() == id.as_str().to_lowercase()
            }) || server_path(&servers, id).exists()
        };
        let mut candidate = ConnectionId::new(base.clone());
        let mut n = 2u32;
        while invalid_id_reason(candidate.as_str()).is_some() || taken(&candidate) {
            candidate = ConnectionId::new(format!("{base}-{n}"));
            n += 1;
        }
        candidate
    }
}

impl Config {
    /// A free id for a new cluster of the layer `folder` (SSH-199), at the top of its
    /// `clusters/`, made from `name` as [`new_id_in`](Self::new_id_in) makes a server's: never
    /// one another cluster of that layer has (letter case aside) nor a file there.
    pub fn new_cluster_id_in(&self, folder: Option<&FolderRoot>, name: &str) -> String {
        let base = id_from_name(name);
        let clusters = self.clusters_dir(folder);
        let taken = |id: &str| {
            self.clusters().iter().any(|summary| {
                summary.key.folder.as_ref() == folder
                    && summary.key.id.to_lowercase() == id.to_lowercase()
            }) || server_path(&clusters, &ConnectionId::new(id)).exists()
        };
        let mut candidate = base.clone();
        let mut n = 2u32;
        while invalid_id_reason(&candidate).is_some() || taken(&candidate) {
            candidate = format!("{base}-{n}");
            n += 1;
        }
        candidate
    }
}

/// `name` as one part of an id: no `/` nor a character a file's name cannot have, no spaces or
/// dots at its ends, not starting with `_` (a folder file's prefix), never empty.
pub(crate) fn id_from_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced
        .trim_matches(|c: char| c == ' ' || c == '.' || c == '_')
        .to_owned();
    if trimmed.is_empty() {
        FALLBACK_ID.to_owned()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn config_with(files: &[&str]) -> (tempfile::TempDir, Config) {
        let dir = tempfile::tempdir().expect("a temporary folder");
        for file in files {
            let path = dir.path().join(SERVERS_DIR).join(file);
            fs::create_dir_all(path.parent().expect("a parent")).expect("its folder");
            fs::write(&path, "schema_version = 1\nhost = \"h\"\n").expect("the file");
        }
        let config = Config::load(dir.path(), &[]);
        (dir, config)
    }

    #[test]
    fn a_name_becomes_an_id_a_file_can_have() {
        let (_dir, config) = config_with(&[]);
        let id = |name: &str| config.new_personal_id(name).as_str().to_owned();
        assert_eq!(id("Web server 1"), "Web server 1");
        assert_eq!(id("prod/db: primary?"), "prod-db- primary-");
        assert_eq!(id("  .hidden.  "), "hidden");
        assert_eq!(id("_x"), "x");
        assert_eq!(id(""), "server");
        assert_eq!(id("///"), "---");
        // Windows reserves `con`: the next free one is taken.
        assert_eq!(id("con"), "con-2");
    }

    #[test]
    fn a_taken_id_gets_the_next_number_whatever_its_case() {
        let (_dir, config) = config_with(&["web.toml", "Web-2.toml", "prod/web-3.toml"]);
        // `prod/web-3` is in a folder: `web-3` at the top is free.
        assert_eq!(config.new_personal_id("WEB").as_str(), "WEB-3");
        assert_eq!(config.new_personal_id("db").as_str(), "db");
    }

    #[test]
    fn a_file_that_appeared_after_loading_is_not_overwritten() {
        let (dir, config) = config_with(&[]);
        fs::create_dir_all(dir.path().join(SERVERS_DIR)).expect("servers/");
        fs::write(dir.path().join(SERVERS_DIR).join("db.toml"), "broken").expect("the file");
        assert_eq!(config.new_personal_id("db").as_str(), "db-2");
    }
}
