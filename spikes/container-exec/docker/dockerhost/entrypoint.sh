#!/bin/sh
# `spike` may use the socket: a group with the socket's own group id, as on a host where the
# account is in the `docker` group.
set -eu
ssh-keygen -A
gid=$(stat -c %g /var/run/docker.sock)
if ! getent group "$gid" >/dev/null; then
  addgroup -g "$gid" dockersock
fi
addgroup spike "$(getent group "$gid" | cut -d: -f1)"
exec /usr/sbin/sshd -D -e
