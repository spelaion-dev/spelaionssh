#!/bin/sh
# Prepares what the experiment reads, then runs sshd.
set -eu
ssh-keygen -A

# 1 GiB of random bytes (nothing to compress), in memory (see compose.yaml).
if [ ! -f /data/big.bin ]; then
  head -c 1073741824 /dev/urandom > /data/big.bin
  chmod 644 /data/big.bin
fi
sha256sum /data/big.bin | cut -d' ' -f1 > /data/big.bin.sha256

# A folder of awkward files for the file-explorer probes.
F=/srv/fixtures
rm -rf "$F"
mkdir -p "$F/dir" "$F/many" "$F/scratch"
printf 'hello\n' > "$F/plain.txt"
printf 'inside\n' > "$F/dir/inner.txt"
ln -s plain.txt "$F/link-to-plain"
ln -s dir "$F/link-to-dir"
ln -s /nowhere/missing "$F/broken-link"
ln "$F/plain.txt" "$F/hard-plain"
mkfifo "$F/fifo"
printf 'ro\n' > "$F/readonly.txt" && chmod 444 "$F/readonly.txt"
printf '#!/bin/sh\n' > "$F/setuid-script" && chmod 4755 "$F/setuid-script"
mkdir "$F/sticky" && chmod 1777 "$F/sticky"
# Names: UTF-8, a space, a newline, and bytes that are not UTF-8 (Latin-1 "café", a lone 0xff).
printf 'utf8\n' > "$F/ñandú-✓.txt"
printf 'space\n' > "$F/with space.txt"
printf 'newline\n' > "$F/$(printf 'line\nbreak.txt')"
printf 'latin1\n' > "$F/$(printf 'caf\351-latin1.txt')"
printf 'ff\n' > "$F/$(printf 'bad-\377-byte.txt')"
mkdir "$F/$(printf 'dir-\351')" && printf 'x\n' > "$F/$(printf 'dir-\351')/inside.txt"
# Larger than 4 GiB without using the space.
truncate -s 5G "$F/sparse-5g.bin"
# A big folder.
i=0; while [ "$i" -lt 10000 ]; do : > "$F/many/file-$i.txt"; i=$((i + 1)); done
chown -R spike:spike "$F"
# Not the user's: another owner, and a folder only root can read.
printf 'theirs\n' > "$F/owned-by-other.txt" && chown other:other "$F/owned-by-other.txt"
mkdir "$F/root-only" && printf 'secret\n' > "$F/root-only/secret.txt" && chmod 700 "$F/root-only"

# What the forward reaches: an echo service that only listens on the target's loopback.
socat TCP-LISTEN:7777,bind=127.0.0.1,fork,reuseaddr EXEC:cat &

exec /usr/sbin/sshd -D -e
