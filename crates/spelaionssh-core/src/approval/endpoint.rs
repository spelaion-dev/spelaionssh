//! Where the approval endpoint is (ADR-034): a named pipe on Windows that refuses remote
//! clients, a Unix socket in the personal folder elsewhere. Never a network listener. Both
//! are named after the personal folder, so two folders (two people, or two tests) never meet.
//!
//! The endpoint's name and permissions are not the barrier: a pipe's default security lets
//! other users read it, and anyone may take a name first. The key is (`wire`).

use std::io;
use std::path::{Path, PathBuf};

use tokio::io::{AsyncRead, AsyncWrite};

/// The file the running app writes its key to, in the personal folder.
pub(crate) fn key_file(personal: &Path) -> PathBuf {
    personal.join("ssh").join("approval.key")
}

/// Where the app listens for `spelaionssh mcp`, for one personal folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointAddress {
    #[cfg(windows)]
    pipe: String,
    #[cfg(unix)]
    socket: PathBuf,
}

impl EndpointAddress {
    /// The address for the personal folder `personal`.
    pub fn of(personal: &Path) -> Self {
        #[cfg(windows)]
        {
            use sha2::Digest as _;
            // Windows names a folder in any letter case; the pipe is the same for each.
            let named = personal.to_string_lossy().to_lowercase();
            let digest = sha2::Sha256::digest(named.as_bytes());
            Self {
                pipe: format!(
                    r"\\.\pipe\spelaionssh-approval-{}",
                    super::wire::hex(&digest[..12])
                ),
            }
        }
        #[cfg(unix)]
        {
            Self {
                socket: personal.join("ssh").join("approval.sock"),
            }
        }
    }

    /// The pipe's name, or the socket's path: what a test's own endpoint listens on.
    #[cfg(windows)]
    pub fn pipe_name(&self) -> &str {
        &self.pipe
    }

    /// The socket's path: what a test's own endpoint listens on.
    #[cfg(unix)]
    pub fn socket_path(&self) -> &Path {
        &self.socket
    }
}

impl std::fmt::Display for EndpointAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(windows)]
        {
            f.write_str(&self.pipe)
        }
        #[cfg(unix)]
        {
            write!(f, "{}", self.socket.display())
        }
    }
}

/// A connection to or from the endpoint.
pub(crate) trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

pub(crate) type Stream = Box<dyn Duplex>;

/// Windows' `ERROR_PIPE_BUSY`: every instance of the pipe has a client.
#[cfg(windows)]
const ERROR_PIPE_BUSY: i32 = 231;

/// Whether [`connect`] failed because the endpoint is held and has no room for one more client:
/// the pipe's instances are all taken, or the socket's queue is full.
pub(crate) fn no_room(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        error.raw_os_error() == Some(ERROR_PIPE_BUSY)
    }
    #[cfg(unix)]
    {
        error.kind() == io::ErrorKind::WouldBlock
    }
}

/// Connects to the endpoint at `address`.
pub(crate) async fn connect(address: &EndpointAddress) -> io::Result<Stream> {
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        // Every instance busy: another client is being let in; it is over in a moment.
        let mut tries = 0;
        loop {
            match ClientOptions::new().open(&address.pipe) {
                Ok(client) => return Ok(Box::new(client)),
                Err(error) if no_room(&error) && tries < 50 => {
                    tries += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }
    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(&address.socket).await?;
        Ok(Box::new(stream))
    }
}

/// Why the endpoint could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum EndpointError {
    /// Another program holds the endpoint's name: another SpelaionSSH of the same folder, or
    /// someone else. The app does not answer there.
    #[error(
        "{address} is held by another program, so this SpelaionSSH cannot approve agents' commands"
    )]
    Taken { address: String },
    #[error("the approval endpoint {address} could not be opened: {source}")]
    Io {
        address: String,
        #[source]
        source: io::Error,
    },
    #[error("the approval key could not be written to {file}: {source}", file = file.display())]
    Key {
        file: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// The app's end: it accepts one connection after another.
pub(crate) struct Listener {
    address: EndpointAddress,
    #[cfg(windows)]
    next: tokio::net::windows::named_pipe::NamedPipeServer,
    #[cfg(unix)]
    listener: tokio::net::UnixListener,
}

impl Listener {
    /// Listens at `address`, as its first and only holder.
    pub(crate) fn bind(address: &EndpointAddress) -> Result<Self, EndpointError> {
        let failed = |source: io::Error| EndpointError::Io {
            address: address.to_string(),
            source,
        };
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ServerOptions;
            // `first_pipe_instance`: if the name exists, someone else holds it.
            let first = ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&address.pipe);
            match first {
                Ok(next) => Ok(Self {
                    address: address.clone(),
                    next,
                }),
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    Err(EndpointError::Taken {
                        address: address.to_string(),
                    })
                }
                Err(error) => Err(failed(error)),
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let socket = &address.socket;
            if let Some(parent) = socket.parent() {
                std::fs::create_dir_all(parent).map_err(failed)?;
            }
            if socket.exists() {
                // Someone answers there: it is held. Nobody does: a file a closed app left.
                if std::os::unix::net::UnixStream::connect(socket).is_ok() {
                    return Err(EndpointError::Taken {
                        address: address.to_string(),
                    });
                }
                std::fs::remove_file(socket).map_err(failed)?;
            }
            let listener = tokio::net::UnixListener::bind(socket).map_err(|error| {
                if error.kind() == io::ErrorKind::AddrInUse {
                    EndpointError::Taken {
                        address: address.to_string(),
                    }
                } else {
                    failed(error)
                }
            })?;
            std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
                .map_err(failed)?;
            Ok(Self {
                address: address.clone(),
                listener,
            })
        }
    }

    /// The next client.
    pub(crate) async fn accept(&mut self) -> io::Result<Stream> {
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ServerOptions;
            self.next.connect().await?;
            let following = ServerOptions::new()
                .reject_remote_clients(true)
                .create(&self.address.pipe)?;
            let connected = std::mem::replace(&mut self.next, following);
            Ok(Box::new(connected))
        }
        #[cfg(unix)]
        {
            let (stream, _) = self.listener.accept().await?;
            Ok(Box::new(stream))
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.address.socket);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_personal_folder_has_its_own_address() {
        let one = EndpointAddress::of(Path::new("/home/a/.config/spelaion"));
        let other = EndpointAddress::of(Path::new("/home/b/.config/spelaion"));
        assert_ne!(one, other);
        assert_eq!(
            one,
            EndpointAddress::of(Path::new("/home/a/.config/spelaion"))
        );
    }

    #[tokio::test]
    async fn a_second_holder_of_the_address_is_refused() {
        let folder = spelaionssh_testing::folder();
        let address = EndpointAddress::of(folder.path());
        let _first = Listener::bind(&address).unwrap();
        assert!(matches!(
            Listener::bind(&address),
            Err(EndpointError::Taken { .. })
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_socket_a_closed_app_left_is_replaced() {
        let folder = spelaionssh_testing::folder();
        let address = EndpointAddress::of(folder.path());
        std::fs::create_dir_all(address.socket_path().parent().unwrap()).unwrap();
        drop(std::os::unix::net::UnixListener::bind(address.socket_path()).unwrap());
        assert!(address.socket_path().exists());
        let _listener = Listener::bind(&address).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            address
                .socket_path()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
}
