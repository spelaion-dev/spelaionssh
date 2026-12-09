//! A link in a terminal's output, opened in the system's browser on a modified click (SSH-49,
//! TERM-2). The text comes from a server, so it is never run: only an `http` or `https` URL with
//! a host is opened, as the system opens any link, and anything else is refused.

use spelaionssh_desktop_macros::command;

use crate::error::{CmdResult, CommandError};
use crate::reasons::ReasonItem;

/// `url` as it is opened, or why it is not.
fn checked(url: &str) -> Result<tauri::Url, ReasonItem> {
    let parsed = tauri::Url::parse(url.trim()).map_err(|error| ReasonItem::NotALink {
        url: url.to_owned(),
        detail: error.to_string(),
    })?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some_and(|host| !host.is_empty()) => Ok(parsed),
        "http" | "https" => Err(ReasonItem::LinkHasNoHost {
            url: url.to_owned(),
        }),
        other => Err(ReasonItem::LinkScheme {
            scheme: other.to_owned(),
        }),
    }
}

/// Opens the link `url` in the system's browser.
#[command]
pub async fn open_link(url: String) -> CmdResult<()> {
    let url = checked(&url).map_err(|reason| CommandError::NotOpened { reason })?;
    // The system's own way to open a link, given the URL as one argument, never a shell line.
    open::that_detached(url.as_str()).map_err(|error| CommandError::NotOpened {
        reason: ReasonItem::System {
            detail: error.to_string(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::checked;
    use crate::reasons::ReasonItem;

    #[test]
    fn only_a_web_link_with_a_host_is_opened() {
        assert_eq!(
            checked("https://wiki.alpinelinux.org/").unwrap().as_str(),
            "https://wiki.alpinelinux.org/"
        );
        assert!(checked(" http://10.0.0.5:8080/x?y=1 ").is_ok());
        assert_eq!(
            checked("ms-settings:"),
            Err(ReasonItem::LinkScheme {
                scheme: "ms-settings".into()
            })
        );
        assert!(
            matches!(checked("http://"), Err(ReasonItem::NotALink { url, .. }) if url == "http://")
        );
        for refused in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:",
            "smb://host/share",
            "http://",
            "calc.exe",
        ] {
            assert!(checked(refused).is_err(), "{refused}");
        }
    }
}
