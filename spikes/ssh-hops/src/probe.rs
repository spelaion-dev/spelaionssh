//! What `russh-sftp` gives a file explorer against OpenSSH's sftp-server, checked one thing
//! at a time. Each line starts with `[ok]`, `[gap]` or `[info]`; the ADR quotes them.

use std::io::SeekFrom;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{RawSftpSession, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, Packet, SftpString, StatusCode};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::conn::{self, RouteSpec};
use crate::uses::open_sftp;

const F: &str = "/srv/fixtures";
const S: &str = "/srv/fixtures/scratch";

fn line(ok: bool, text: impl AsRef<str>) {
    println!("{} {}", if ok { "[ok] " } else { "[gap]" }, text.as_ref());
}

fn info(text: impl AsRef<str>) {
    println!("[info] {}", text.as_ref());
}

fn status_of<T>(result: &Result<T, SftpError>) -> String {
    match result {
        Ok(_) => "Ok".to_string(),
        Err(SftpError::Status(status)) => {
            format!("Status({:?}, {:?})", status.status_code, status.error_message)
        }
        Err(other) => format!("{other:?}"),
    }
}

fn is_status<T>(result: &Result<T, SftpError>, code: StatusCode) -> bool {
    matches!(result, Err(SftpError::Status(status)) if status.status_code == code)
}

fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}

fn mode(attrs: &FileAttributes) -> String {
    attrs.permissions.map(|p| format!("{p:06o}")).unwrap_or_else(|| "-".into())
}

pub async fn run(spec: &RouteSpec) -> Result<()> {
    let route = conn::connect(spec).await?;
    let target = route.target();
    info(format!(
        "russh-sftp built with raw-string: {}; route of {} hops",
        cfg!(feature = "raw-names"),
        route.timings.len()
    ));

    // ------------------------------------------------------------------ protocol and extensions
    {
        let channel = target.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        let raw = RawSftpSession::new(channel.into_stream());
        let version = raw.init().await.map_err(|e| anyhow!("init: {e}"))?;
        let mut extensions: Vec<_> =
            version.extensions.iter().map(|(name, v)| format!("{name}={v}")).collect();
        extensions.sort();
        info(format!("server speaks SFTP v{} with: {}", version.version, extensions.join(", ")));
        match raw.limits().await {
            Ok(l) => info(format!(
                "limits@openssh.com: packet {} read {} write {} handles {}",
                l.max_packet_len, l.max_read_len, l.max_write_len, l.max_open_handles
            )),
            Err(e) => info(format!("limits@openssh.com failed: {e}")),
        }

        // An extension the crate has no method for, through its generic `extended` call:
        // owner and group names, which the explorer shows instead of numbers.
        let ids = |list: &[u32]| {
            let mut out = ((list.len() * 4) as u32).to_be_bytes().to_vec();
            for id in list {
                out.extend_from_slice(&id.to_be_bytes());
            }
            out
        };
        let mut payload = ids(&[0, 1000, 1001, 4242]);
        payload.extend(ids(&[0, 1000]));
        match raw.extended("users-groups-by-id@openssh.com", payload).await {
            Ok(Packet::ExtendedReply(reply)) => {
                let names = parse_name_lists(&reply.data);
                line(true, format!("users-groups-by-id@openssh.com through RawSftpSession::extended: {names:?}"));
            }
            Ok(other) => line(false, format!("users-groups-by-id answered {other:?}")),
            Err(e) => line(false, format!("users-groups-by-id failed: {e}")),
        }

        // Listing in batches: the first rows of a big folder before the whole listing.
        let started = Instant::now();
        let handle = raw.opendir(format!("{F}/many")).await.map_err(|e| anyhow!("opendir: {e}"))?.handle;
        let mut batches = Vec::new();
        let mut first = None;
        loop {
            match raw.readdir(handle.clone()).await {
                Ok(name) => {
                    first.get_or_insert(started.elapsed());
                    if batches.is_empty() {
                        if let Some(file) = name.files.iter().find(|f| f.filename != "." && f.filename != "..") {
                            info(format!("a raw entry's longname: {:?}", file.longname));
                        }
                    }
                    batches.push(name.files.len());
                }
                Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => break,
                Err(e) => return Err(anyhow!("readdir: {e}")),
            }
        }
        let _ = raw.close(handle).await;
        line(true, format!(
            "RawSftpSession lists in batches: {} entries in {} batches (largest {}), first batch after {}, all after {}",
            batches.iter().sum::<usize>(),
            batches.len(),
            batches.iter().max().unwrap_or(&0),
            ms(first.unwrap_or_default()),
            ms(started.elapsed())
        ));
    }

    let sftp = open_sftp(target, Default::default()).await?;

    // ------------------------------------------------------------------ listing
    let started = Instant::now();
    let entries: Vec<_> = sftp.read_dir(F).await.map_err(|e| anyhow!("read_dir: {e}"))?.collect();
    info(format!("read_dir({F}): {} entries in {}", entries.len(), ms(started.elapsed())));
    let mut odd_names = Vec::new();
    for entry in &entries {
        let name = entry.file_name();
        let meta = entry.metadata();
        let utf8 = std::str::from_utf8(name.as_bytes()).is_ok();
        let lossy = name.to_string().contains('\u{fffd}');
        println!(
            "         {:<28} {:?} mode={} size={} uid={:?} gid={:?} user={:?} group={:?} mtime={:?}{}",
            format!("{name:?}"),
            entry.file_type(),
            mode(&meta),
            meta.size.unwrap_or(0),
            meta.uid,
            meta.gid,
            meta.user,
            meta.group,
            meta.mtime,
            if !utf8 || lossy { "  <- not UTF-8" } else { "" }
        );
        if !utf8 || lossy {
            odd_names.push(entry.path());
        }
    }
    line(false, "read_dir drops the server's longname and leaves user/group as None: names of owners need users-groups-by-id or parsing the raw longname");
    line(false, "FileType is Dir/File/Symlink/Other: FIFOs, sockets and devices are told apart only by the raw mode bits (which are there)");

    let started = Instant::now();
    let many = sftp.read_dir(format!("{F}/many")).await.map_err(|e| anyhow!("read_dir many: {e}"))?.count();
    line(many == 10000, format!("read_dir of a folder with {many} entries: {} (it returns only when the whole listing has arrived)", ms(started.elapsed())));

    // ------------------------------------------------------------------ stat, links, sizes
    let followed = sftp.metadata(format!("{F}/link-to-plain")).await;
    let itself = sftp.symlink_metadata(format!("{F}/link-to-plain")).await;
    line(
        followed.as_ref().is_ok_and(|m| m.file_type().is_file()) && itself.as_ref().is_ok_and(|m| m.file_type().is_symlink()),
        "metadata follows a link (stat) and symlink_metadata does not (lstat)",
    );
    let target_of = sftp.read_link(format!("{F}/link-to-plain")).await;
    line(target_of.as_ref().is_ok_and(|t| *t == "plain.txt"), format!("read_link: {:?}", target_of.as_ref().map(|t| t.to_string())));
    let broken = sftp.metadata(format!("{F}/broken-link")).await;
    let broken_itself = sftp.symlink_metadata(format!("{F}/broken-link")).await;
    line(
        is_status(&broken, StatusCode::NoSuchFile) && broken_itself.is_ok(),
        format!("a broken link: stat gives {}, lstat works", status_of(&broken)),
    );
    let big = sftp.metadata(format!("{F}/sparse-5g.bin")).await;
    line(big.as_ref().is_ok_and(|m| m.size == Some(5 << 30)), format!("a 5 GiB file's size: {:?}", big.as_ref().map(|m| m.size)));
    let fifo = sftp.symlink_metadata(format!("{F}/fifo")).await.map_err(|e| anyhow!("{e}"))?;
    info(format!("a FIFO: file_type {:?}, raw mode {}", fifo.file_type(), mode(&fifo)));

    // Creating links. OpenSSH's server reads SSH_FXP_SYMLINK's arguments the other way round
    // from the draft; a client has to know which server it talks to.
    let _ = sftp.remove_file(format!("{S}/new-link")).await;
    let made = sftp.symlink(format!("{S}/new-link"), "../plain.txt").await;
    let reads_back = sftp.read_link(format!("{S}/new-link")).await;
    line(
        made.is_ok() && reads_back.as_ref().is_ok_and(|t| *t == "../plain.txt"),
        format!(
            "symlink(path = scratch/new-link, target = ../plain.txt) against OpenSSH: {}, read_link(new-link) = {:?}",
            status_of(&made),
            reads_back.as_ref().map(|t| t.to_string())
        ),
    );
    if !(made.is_ok() && reads_back.is_ok()) {
        // The other order, as OpenSSH wants it on the wire.
        let swapped = sftp.symlink("../plain.txt", format!("{S}/new-link")).await;
        let reads_back = sftp.read_link(format!("{S}/new-link")).await;
        info(format!(
            "with the arguments swapped: {}, read_link(new-link) = {:?}",
            status_of(&swapped),
            reads_back.as_ref().map(|t| t.to_string())
        ));
    }
    let _ = sftp.remove_file(format!("{S}/hard2")).await;
    let hard = sftp.hardlink(format!("{F}/plain.txt"), format!("{S}/hard2")).await;
    line(matches!(hard, Ok(true)), format!("hardlink@openssh.com: {hard:?}"));

    // ------------------------------------------------------------------ rename
    sftp.write(format!("{S}/a"), b"a").await.map_err(|e| anyhow!("write a: {e}"))?;
    sftp.write(format!("{S}/b"), b"b").await.map_err(|e| anyhow!("write b: {e}"))?;
    let plain = sftp.rename(format!("{S}/a"), format!("{S}/b")).await;
    info(format!("rename onto an existing file (SFTP v3): {}", status_of(&plain)));
    let posix = sftp.posix_rename(format!("{S}/a"), format!("{S}/b")).await;
    let replaced = sftp.read(format!("{S}/b")).await;
    line(matches!(posix, Ok(true)) && replaced.as_deref().is_ok_and(|c| c == b"a"), format!("posix_rename replaces the destination: {posix:?}"));

    // ------------------------------------------------------------------ permissions, times, owner
    let set = |attrs: FileAttributes| sftp.set_metadata(format!("{S}/b"), attrs);
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(0o640);
    let chmod = set(attrs).await;
    let now = sftp.metadata(format!("{S}/b")).await.map_err(|e| anyhow!("{e}"))?;
    line(chmod.is_ok() && now.permissions.map(|p| p & 0o7777) == Some(0o640), format!("chmod 640: mode now {}", mode(&now)));
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(0o4755);
    let _ = set(attrs).await;
    let now = sftp.metadata(format!("{S}/b")).await.map_err(|e| anyhow!("{e}"))?;
    line(now.permissions.map(|p| p & 0o7777) == Some(0o4755), format!("chmod 4755 (setuid bit): mode now {}", mode(&now)));
    let mut attrs = FileAttributes::empty();
    attrs.atime = Some(1_000_000_000);
    attrs.mtime = Some(1_000_000_000);
    let utime = set(attrs).await;
    let now = sftp.metadata(format!("{S}/b")).await.map_err(|e| anyhow!("{e}"))?;
    line(utime.is_ok() && now.mtime == Some(1_000_000_000), format!("setting mtime: {:?} (whole seconds in 32 bits: SFTP v3 has no more)", now.mtime));
    let mut attrs = FileAttributes::empty();
    attrs.uid = Some(0);
    attrs.gid = Some(0);
    let chown = set(attrs).await;
    line(is_status(&chown, StatusCode::PermissionDenied), format!("chown to root as a user: {}", status_of(&chown)));
    info("chmod/chown/utime of a link itself needs lsetstat@openssh.com: no method in the crate, reachable through `extended`");

    // ------------------------------------------------------------------ errors
    let denied = sftp.read(format!("{F}/root-only/secret.txt")).await;
    line(is_status(&denied, StatusCode::PermissionDenied), format!("reading a file without permission: {}", status_of(&denied)));
    let missing = sftp.metadata(format!("{F}/nope")).await;
    line(is_status(&missing, StatusCode::NoSuchFile), format!("stat of a missing file: {}", status_of(&missing)));
    let dir_as_file = sftp.read(format!("{F}/dir")).await;
    info(format!("reading a folder as a file: {}", status_of(&dir_as_file)));
    {
        // The same failure through `File`'s AsyncRead/AsyncWrite: is the status code kept?
        let mut file = sftp.open(format!("{F}/dir")).await.map_err(|e| anyhow!("{e}"))?;
        let mut buffer = [0u8; 16];
        let error = file.read(&mut buffer).await.err();
        info(format!("the same through File::read: {error:?} (an io::Error: the SFTP status code is gone)"));
    }

    // ------------------------------------------------------------------ resume
    let data: Vec<u8> = (0..3 * 1048576 + 123u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let path = format!("{S}/resume.bin");
    let _ = sftp.remove_file(path.as_str()).await;
    sftp.write(path.as_str(), &data[..1 << 20]).await.map_err(|e| anyhow!("{e}"))?;
    let have = sftp.metadata(path.as_str()).await.map_err(|e| anyhow!("{e}"))?.size.unwrap_or(0);
    {
        let mut file = sftp.open_with_flags(path.as_str(), OpenFlags::WRITE).await.map_err(|e| anyhow!("{e}"))?;
        file.seek(SeekFrom::Start(have)).await?;
        file.write_all(&data[have as usize..]).await?;
        file.sync_all().await.map_err(|e| anyhow!("fsync: {e}"))?;
        file.shutdown().await?;
    }
    let back = sftp.read(path.as_str()).await.map_err(|e| anyhow!("{e}"))?;
    line(back == data, format!("resuming an upload: opened without truncating, seek to {have}, wrote the rest, fsync; {} bytes match", back.len()));
    {
        let mut file = sftp.open(path.as_str()).await.map_err(|e| anyhow!("{e}"))?;
        file.seek(SeekFrom::Start(2 << 20)).await?;
        let mut rest = Vec::new();
        file.read_to_end(&mut rest).await?;
        line(rest == data[2 << 20..], format!("resuming a download: seek to {} and read to the end, {} bytes match", 2 << 20, rest.len()));
    }
    {
        let mut file = sftp
            .open_with_flags(path.as_str(), OpenFlags::WRITE | OpenFlags::APPEND)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        file.write_all(b"tail").await?;
        file.shutdown().await?;
        let size = sftp.metadata(path.as_str()).await.map_err(|e| anyhow!("{e}"))?.size;
        line(size == Some(data.len() as u64 + 4), format!("append mode: size {size:?}"));
    }

    // ------------------------------------------------------------------ names that are not UTF-8
    info(format!("{} names in the listing are not UTF-8", odd_names.len()));
    for path in &odd_names {
        let meta = sftp.symlink_metadata(path.clone()).await;
        let reachable = match &meta {
            Ok(m) if m.file_type().is_dir() => sftp.read_dir(path.clone()).await.map(|d| format!("{} entries", d.count())),
            Ok(_) => sftp.read(path.clone()).await.map(|c| format!("content {:?}", String::from_utf8_lossy(&c))),
            Err(e) => Err(e.clone()),
        };
        line(reachable.is_ok(), format!("using the listed name {path:?} again: {}", match &reachable {
            Ok(what) => what.clone(),
            Err(_) => status_of(&reachable),
        }));
    }
    #[cfg(feature = "raw-names")]
    {
        let odd = SftpString::from(format!("{S}/").into_bytes()).join(b"n\xf1o-made-here.txt");
        let created = sftp.write(odd.clone(), b"made").await;
        let moved = SftpString::from(format!("{S}/").into_bytes()).join(b"n\xf1o-renamed.txt");
        let renamed = sftp.rename(odd.clone(), moved.clone()).await;
        let read = sftp.read(moved.clone()).await;
        line(
            created.is_ok() && renamed.is_ok() && read.as_deref().is_ok_and(|c| c == b"made"),
            format!("creating, renaming and reading a name that is not UTF-8 ({moved:?})"),
        );
        let _ = sftp.remove_file(moved).await;
    }
    #[cfg(not(feature = "raw-names"))]
    {
        let _: Option<SftpString> = None;
        info("without raw-string a path is a String: a name that is not UTF-8 cannot even be written down");
    }

    // ------------------------------------------------------------------ the rest of the basics
    let made = sftp.create_dir(format!("{S}/newdir")).await;
    let exists = sftp.try_exists(format!("{S}/newdir")).await;
    let removed = sftp.remove_dir(format!("{S}/newdir")).await;
    let gone = sftp.try_exists(format!("{S}/newdir")).await;
    line(made.is_ok() && matches!(exists, Ok(true)) && removed.is_ok() && matches!(gone, Ok(false)), "create_dir, try_exists, remove_dir");
    let nonempty = sftp.remove_dir(format!("{F}/dir")).await;
    info(format!("remove_dir of a folder that is not empty: {} (deleting a tree is the client's loop)", status_of(&nonempty)));
    let space = sftp.fs_info("/data").await;
    line(matches!(space, Ok(Some(_))), format!("statvfs: {:?}", space.as_ref().map(|s| s.as_ref().map(|s| (s.fragment_size * s.blocks, s.fragment_size * s.blocks_avail)))));
    let home = sftp.expand_path("~").await;
    let here = sftp.canonicalize(".").await;
    line(home.is_ok() && here.is_ok(), format!("expand_path(~) = {:?}, canonicalize(.) = {:?}", home.map(|h| h.map(|h| h.to_string())), here.map(|h| h.to_string())));

    // ------------------------------------------------------------------ cancelling and sharing
    {
        let mut file = sftp.open("/data/big.bin").await.map_err(|e| anyhow!("{e}"))?;
        let mut buffer = vec![0u8; 1 << 20];
        let mut total = 0usize;
        while total < 32 << 20 {
            total += file.read(&mut buffer).await?;
        }
        drop(file); // cancel: up to 16 reads are still in flight
        let started = Instant::now();
        let after = sftp.metadata("/data/big.bin").await;
        line(after.is_ok(), format!("dropping a File in the middle of a download: the session answers a stat {} later", ms(started.elapsed())));
    }
    {
        // Browsing while a transfer runs on the same SFTP channel.
        let mut file = sftp.open("/data/big.bin").await.map_err(|e| anyhow!("{e}"))?;
        let reader = tokio::spawn(async move {
            let mut buffer = vec![0u8; 1 << 20];
            let mut total = 0u64;
            let started = Instant::now();
            while total < 512 << 20 {
                let read = file.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                total += read as u64;
            }
            anyhow::Ok(total as f64 / 1048576.0 / started.elapsed().as_secs_f64())
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut times = Vec::new();
        while !reader.is_finished() && times.len() < 200 {
            let started = Instant::now();
            let listed = sftp.read_dir(F).await.map_err(|e| anyhow!("{e}"))?.count();
            assert!(listed > 10);
            times.push(started.elapsed());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let rate = reader.await??;
        times.sort();
        if times.is_empty() {
            info("the transfer ended before a listing could be timed");
        } else {
            line(true, format!(
                "listing a folder while a download runs on the same SFTP channel ({rate:.0} MiB/s): n={} median {} max {}",
                times.len(),
                ms(times[times.len() / 2]),
                ms(*times.last().unwrap())
            ));
        }
    }
    {
        // Two transfers at once on one SFTP channel.
        let started = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let mut file = sftp.open("/data/big.bin").await.map_err(|e| anyhow!("{e}"))?;
            tasks.push(tokio::spawn(async move {
                let mut buffer = vec![0u8; 1 << 20];
                let mut total = 0u64;
                while total < 256 << 20 {
                    let read = file.read(&mut buffer).await?;
                    if read == 0 {
                        break;
                    }
                    total += read as u64;
                }
                anyhow::Ok(total)
            }));
        }
        let mut total = 0;
        for task in tasks {
            total += task.await??;
        }
        line(true, format!("two downloads at once on one SFTP channel: {:.0} MiB/s together", total as f64 / 1048576.0 / started.elapsed().as_secs_f64()));
    }

    // ------------------------------------------------------------------ as another user (ADR-010)
    {
        let channel = target.channel_open_session().await?;
        channel.exec(true, "sudo -n /usr/lib/ssh/sftp-server").await?;
        match SftpSession::new(channel.into_stream()).await {
            Ok(root) => {
                let secret = root.read(format!("{F}/root-only/secret.txt")).await;
                line(secret.as_deref().is_ok_and(|c| c == b"secret\n"), format!("SFTP as root: the server's sftp-server through sudo on an exec channel reads root's file: {}", status_of(&secret)));
            }
            Err(e) => line(false, format!("SFTP through sudo: {e}")),
        }
    }

    // ------------------------------------------------------------------ a request that never ends
    {
        // Opening a FIFO blocks OpenSSH's sftp-server (one process, one thread) for good.
        let stuck = open_sftp(target, Default::default()).await?;
        stuck.set_timeout(2);
        let started = Instant::now();
        let opened = stuck.open(format!("{F}/fifo")).await.map(|_| ());
        info(format!("opening a FIFO for reading: {} after {}", status_of(&opened), ms(started.elapsed())));
        let started = Instant::now();
        let after = stuck.metadata(format!("{F}/plain.txt")).await;
        line(false, format!("after that the same SFTP channel is stuck: stat gives {} after {} (the server process is blocked in open)", status_of(&after), ms(started.elapsed())));
        let _ = stuck.close().await;
        let started = Instant::now();
        let fresh = open_sftp(target, Default::default()).await?;
        let works = fresh.metadata(format!("{F}/plain.txt")).await;
        line(works.is_ok(), format!("a new SFTP channel on the same connection works at once ({}): no reconnect, no new authentication", ms(started.elapsed())));
    }

    route.close().await;
    Ok(())
}

/// `users-groups-by-id@openssh.com` answers two strings, each a sequence of strings.
fn parse_name_lists(data: &[u8]) -> Vec<Vec<String>> {
    fn take<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
        let len = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let value = data.get(4..4 + len)?;
        *data = &data[4 + len..];
        Some(value)
    }
    let mut data = data;
    let mut lists = Vec::new();
    while let Some(mut list) = take(&mut data) {
        let mut names = Vec::new();
        while let Some(name) = take(&mut list) {
            names.push(String::from_utf8_lossy(name).into_owned());
        }
        lists.push(names);
    }
    lists
}
