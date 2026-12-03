#!/bin/sh
# Starts the host of containers (SSH-93): its own Docker daemon, two containers made from
# nothing but this image's busybox (no image is pulled, so it works offline), and sshd.
set -eu

# The host key from ./keys, copied: sshd refuses the mount's permissions on Windows.
dir=/keys/hostkeys/dockerhost
install -m 600 "$dir/ssh_host_ed25519_key" /etc/ssh/ssh_host_ed25519_key
install -m 644 "$dir/ssh_host_ed25519_key.pub" /etc/ssh/ssh_host_ed25519_key.pub

# Docker's daemon, on its socket only, usable by the `docker` group.
dockerd --host unix:///var/run/docker.sock --group docker >/var/log/dockerd.log 2>&1 &
i=0
until docker info >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -lt 120 ] || { cat /var/log/dockerd.log; exit 1; }
  sleep 0.5
done

# An image of busybox alone, and two containers of it: "app" running, "idle" created.
rootfs=$(mktemp -d)
mkdir -p "$rootfs/bin" "$rootfs/lib"
cp /bin/busybox "$rootfs/bin/"
cp /lib/ld-musl-*.so.1 "$rootfs/lib/"
ln -s busybox "$rootfs/bin/sh"
ln -s busybox "$rootfs/bin/sleep"
tar -C "$rootfs" -c . | docker import - spelaion/app:test >/dev/null
docker rm -f app idle >/dev/null 2>&1 || true
docker run -d --name app --label tier=web --label team=ops spelaion/app:test /bin/sleep 2147483647 >/dev/null
docker create --name idle --label tier=batch spelaion/app:test /bin/sleep 1 >/dev/null
touch /run/containers-ready

exec /usr/sbin/sshd -D -e
