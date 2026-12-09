# Port forwards

A server's port forwards are set in its editor and started from the tree, with no terminal.

## Setting them

A server's **Forwards** section lists them; **Add a forward** adds one, of a **Kind**:

- **Local:** a **Port** on this computer's `127.0.0.1`, forwarded **To host** and **To port**
  as the server reaches them. For example, `127.0.0.1:15432` to `db.internal:5432`.
- **Remote:** a **Port** on the server's `127.0.0.1`, forwarded to a **To host** and **To port**
  as this computer reaches them.
- **Dynamic (SOCKS):** a SOCKS proxy on this computer's `127.0.0.1` **Port**, whose connections
  go out through the server.

A local or dynamic forward listens on `127.0.0.1` only, and a remote one on the server's
`127.0.0.1`: there is no field for another address. Port `0` lets the system (or, for a remote
forward, the server) choose a free one, and the Forwards view says which. A folder's forwards,
in its `_folder.toml`, reach every server below it unless the server lists its own: a list
replaces the folder's whole. A Telnet server has none.

## Starting and stopping them

**Start forwards**, in a server's menu in the tree, starts every forward the server's files
list, through its route, with no terminal needed. A server with none says so.

A forward whose **Starts** is **With a session**, in the editor, also starts on its own when a
session of the server connects, on that session's connection, unless it is running already. It
stops when the server's last session closes, and a session you connect again starts it again.

**Forwards**, on the activity bar, counts the forwards running and lists every forward of every
window, each with what it does and its state: **Opening…**, **Listening on 127.0.0.1:…**, **The
server listens on its port …**, **Failed:** with the reason, or **Stopped**. **Stop the forward
of …** stops one; **Clear stopped and failed** removes those that ended. **Show or hide the
forwards**, in the palette, opens the view.

A forward whose connection ends fails, saying why, and is not opened again on its own. A tool
started for a server behind a network profile is listed here too, with the forward that carries
it ([Tools](tools.md)).
