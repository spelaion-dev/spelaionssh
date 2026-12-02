//! The JSON Schema of each file, generated from its Rust types (ADR-017). The repository keeps
//! a copy under `schema/`, which a test keeps equal to what the types generate.

use crate::model::{FOLDER_SCHEMA_URL, FolderFile, SERVER_SCHEMA_URL, ServerFile};

/// The JSON Schema of a server file, with its address as `$id`.
pub fn server_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(ServerFile);
    schema.insert("$id".into(), SERVER_SCHEMA_URL.into());
    schema
}

/// The JSON Schema of a folder file (`_folder.toml`), with its address as `$id`.
pub fn folder_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(FolderFile);
    schema.insert("$id".into(), FOLDER_SCHEMA_URL.into());
    schema
}
