//! Color schemes (SSH-49, TERM-4): the app's and the person's, listed, saved and deleted
//! through `spelaionssh-config`, and the scheme a connection's files name. These commands only
//! translate; a scheme is colors and nothing else.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    AnsiColors, Field, SchemeFile, delete_scheme, load_schemes, personal_folder, save_scheme,
};
use spelaionssh_desktop_macros::command;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};

/// A scheme's colors, `#rrggbb` or `#rrggbbaa`: the 16 in the terminal's order (black, red,
/// green, yellow, blue, magenta, cyan, white, then each bright one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SchemeColors {
    pub name: String,
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub selection: String,
    pub ansi: Vec<String>,
}

/// A scheme in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SchemeItem {
    pub id: String,
    /// One of the app's own: duplicated, never changed.
    pub builtin: bool,
    pub colors: SchemeColors,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SchemesItem {
    pub schemes: Vec<SchemeItem>,
    /// The scheme files that do not load: why, with the file.
    pub problems: Vec<String>,
}

fn colors_of(file: &SchemeFile) -> SchemeColors {
    let c = &file.colors;
    SchemeColors {
        name: file.name.clone(),
        background: file.background.clone(),
        foreground: file.foreground.clone(),
        cursor: file.cursor.clone(),
        selection: file.selection.clone(),
        ansi: [
            &c.black,
            &c.red,
            &c.green,
            &c.yellow,
            &c.blue,
            &c.magenta,
            &c.cyan,
            &c.white,
            &c.bright_black,
            &c.bright_red,
            &c.bright_green,
            &c.bright_yellow,
            &c.bright_blue,
            &c.bright_magenta,
            &c.bright_cyan,
            &c.bright_white,
        ]
        .into_iter()
        .cloned()
        .collect(),
    }
}

fn file_of(colors: SchemeColors) -> CmdResult<SchemeFile> {
    let ansi: [String; 16] =
        colors
            .ansi
            .try_into()
            .map_err(|ansi: Vec<String>| CommandError::NotSaved {
                reason: crate::reasons::ReasonItem::SchemeColors {
                    found: u32::try_from(ansi.len()).unwrap_or(u32::MAX),
                },
            })?;
    let [
        black,
        red,
        green,
        yellow,
        blue,
        magenta,
        cyan,
        white,
        bright_black,
        bright_red,
        bright_green,
        bright_yellow,
        bright_blue,
        bright_magenta,
        bright_cyan,
        bright_white,
    ] = ansi;
    Ok(SchemeFile {
        schema_version: 1,
        name: colors.name,
        background: colors.background,
        foreground: colors.foreground,
        cursor: colors.cursor,
        selection: colors.selection,
        colors: AnsiColors {
            black,
            red,
            green,
            yellow,
            blue,
            magenta,
            cyan,
            white,
            bright_black,
            bright_red,
            bright_green,
            bright_yellow,
            bright_blue,
            bright_magenta,
            bright_cyan,
            bright_white,
        },
    })
}

/// The app's schemes, then the person's.
#[command]
pub async fn color_schemes() -> CmdResult<SchemesItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let (schemes, problems) = load_schemes(&personal);
    Ok(SchemesItem {
        schemes: schemes
            .iter()
            .map(|scheme| SchemeItem {
                id: scheme.id.clone(),
                builtin: scheme.builtin,
                colors: colors_of(&scheme.file),
            })
            .collect(),
        problems: problems.iter().map(ToString::to_string).collect(),
    })
}

/// Saves the person's scheme `id`, a new one or one of theirs replaced whole.
#[command]
pub async fn save_color_scheme(id: String, colors: SchemeColors) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    save_scheme(&personal, &id, &file_of(colors)?)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::scheme(error)))?;
    Ok(())
}

/// Deletes the person's scheme `id`. Sessions that used it go back to the default.
#[command]
pub async fn delete_color_scheme(id: String) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    delete_scheme(&personal, &id)
        .map_err(|error| crate::reasons::not_deleted(crate::reasons::scheme(error)))?;
    Ok(())
}

/// The scheme a connection's files name, its own or a folder's above it; `null` for the
/// person's default, or for a connection that does not load.
#[command]
pub async fn connection_scheme(key: ConnectionKeyItem) -> CmdResult<Option<String>> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = crate::connections::load_all(&personal);
    let key = key.into();
    Ok(config.inherited(&key).ok().and_then(|inherited| {
        inherited.origin(&Field::TerminalScheme)?;
        inherited
            .server()
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.scheme.clone())
    }))
}
