#!/bin/sh
# Starts the host of containers (SSH-93): its own Docker daemon, two containers made from
# nothing but this image's busybox (no image is pulled, so it works offline), the same two
# under rootless Podman (SSH-177), one of the account whose `docker` is Podman (SSH-400), and sshd.
set -eu

# The host key from ./keys, copied: sshd refuses the mount's permissions on Windows.
dir=/keys/hostkeys/dockerhost
install -m 600 "$dir/ssh_host_ed25519_key" /etc/ssh/ssh_host_ed25519_key
install -m 644 "$dir/ssh_host_ed25519_key.pub" /etc/ssh/ssh_host_ed25519_key.pub

# Docker's daemon, on its socket, usable by the `docker` group; and on TCP for this machine's
# `docker` in the tests of SSH-98, only with a client certificate of keys/dockertls (copied:
# the mount's permissions may be anyone's on Windows).
install -d -m 700 /etc/docker-tls
for file in ca.pem server-cert.pem server-key.pem; do
  install -m 600 "/keys/dockertls/$file" "/etc/docker-tls/$file"
done
dockerd --host unix:///var/run/docker.sock --group docker \
  --host tcp://0.0.0.0:2376 --tlsverify --tlscacert /etc/docker-tls/ca.pem \
  --tlscert /etc/docker-tls/server-cert.pem --tlskey /etc/docker-tls/server-key.pem \
  >/var/log/dockerd.log 2>&1 &
i=0
until docker info >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -lt 120 ] || { cat /var/log/dockerd.log; exit 1; }
  sleep 0.5
done

# An image of busybox alone, and four containers of it: "app" running, "idle" created,
# "talker" running and printing a numbered line every second (for a logs session, SSH-94), and
# "limited" running held to 2 ms of CPU every 100 ms, the period of Docker's `--cpus` and of
# Kubernetes' limits (SSH-234): its shell reads what reaches it up to a period late.
rootfs=$(mktemp -d)
mkdir -p "$rootfs/bin" "$rootfs/lib"
cp /bin/busybox "$rootfs/bin/"
cp /lib/ld-musl-*.so.1 "$rootfs/lib/"
ln -s busybox "$rootfs/bin/sh"
ln -s busybox "$rootfs/bin/sleep"
cat > "$rootfs/bin/talk" <<'TALK'
#!/bin/sh
i=0
while true; do
  i=$((i + 1))
  echo "line-$i"
  sleep 1
done
TALK
chmod 755 "$rootfs/bin/talk"
tar -C "$rootfs" -c . | docker import - spelaion/app:test >/dev/null
docker rm -f app idle talker limited cycler >/dev/null 2>&1 || true
docker run -d --name app --label tier=web --label team=ops spelaion/app:test /bin/sleep 2147483647 >/dev/null
docker create --name idle --label tier=batch spelaion/app:test /bin/sleep 1 >/dev/null
# "talker" shares `team=ops` with "app": a label two containers carry (SSH-96).
docker run -d --name talker --label team=ops spelaion/app:test /bin/talk >/dev/null
# Limited once running: this daemon refuses a limit as a container is created (its cgroup is
# not nested as Docker's own dind script nests it), but takes one on a running container.
docker run -d --name limited spelaion/app:test /bin/sleep 2147483647 >/dev/null
docker update --cpus 0.02 limited >/dev/null
# "cycler" is stopped, started and restarted by the containers test alone: no other test uses
# it, so that test never stops a container another one needs (SSH-251).
docker run -d --name cycler spelaion/app:test /bin/sleep 2147483647 >/dev/null

# Three more for the files of a container (SSH-97): "files", of an image with every applet of
# busybox installed (stat, cat, mv and the rest); "lean", whose image has only a shell, `stat`,
# `cat` and `readlink` (browsed and downloaded from, nothing changed); and "bare", of one with
# busybox alone and no shell, whose files cannot be reached. ("app" has a shell but no `stat`.)
files_root=$(mktemp -d)
mkdir -p "$files_root/bin" "$files_root/lib" "$files_root/data"
install -d -m 1777 "$files_root/tmp"
cp /bin/busybox "$files_root/bin/"
cp /lib/ld-musl-*.so.1 "$files_root/lib/"
/bin/busybox --install -s "$files_root/bin"
echo "spelaion" > "$files_root/data/hello.txt"
tar -C "$files_root" -c . | docker import - spelaion/files:test >/dev/null
lean_root=$(mktemp -d)
mkdir -p "$lean_root/bin" "$lean_root/lib" "$lean_root/data"
cp /bin/busybox "$lean_root/bin/"
cp /lib/ld-musl-*.so.1 "$lean_root/lib/"
for applet in sh stat cat readlink sleep; do ln -s busybox "$lean_root/bin/$applet"; done
echo "spelaion" > "$lean_root/data/hello.txt"
tar -C "$lean_root" -c . | docker import - spelaion/lean:test >/dev/null
bare_root=$(mktemp -d)
mkdir -p "$bare_root/bin" "$bare_root/lib"
cp /bin/busybox "$bare_root/bin/"
cp /lib/ld-musl-*.so.1 "$bare_root/lib/"
tar -C "$bare_root" -c . | docker import - spelaion/bare:test >/dev/null
docker rm -f files lean bare >/dev/null 2>&1 || true
docker run -d --name files spelaion/files:test /bin/sleep 2147483647 >/dev/null
docker run -d --name lean spelaion/lean:test /bin/sleep 2147483647 >/dev/null
docker run -d --name bare spelaion/bare:test /bin/busybox sleep 2147483647 >/dev/null

# The same image and two containers for rootless Podman (SSH-177), as spelaion-rootless:
# "web" running, "batch" created. Its runtime folder is the one sshd gives its sessions.
install -d -o spelaion-rootless -g spelaion-rootless -m 700 /run/user/1100
tar -C "$rootfs" -c . > /tmp/app.tar
chmod 644 /tmp/app.tar
su -s /bin/sh spelaion-rootless -c '
  export XDG_RUNTIME_DIR=/run/user/1100
  podman import /tmp/app.tar spelaion/app:test >/dev/null
  podman rm -f web batch >/dev/null 2>&1 || true
  podman run -d --name web --stop-timeout 1 --label tier=web --label team=ops spelaion/app:test /bin/sleep 2147483647 >/dev/null
  podman create --name batch --label tier=batch spelaion/app:test /bin/sleep 1 >/dev/null
' || { echo "rootless Podman did not start its containers" >&2; exit 1; }

# And for the account whose `docker` is Podman (SSH-400): "web", running and printing a numbered
# line every second, for its shell and its logs.
install -d -o spelaion-podman-docker -g spelaion-podman-docker -m 700 /run/user/1101
su -s /bin/sh spelaion-podman-docker -c '
  export XDG_RUNTIME_DIR=/run/user/1101
  podman import /tmp/app.tar spelaion/app:test >/dev/null
  podman rm -f web >/dev/null 2>&1 || true
  podman run -d --name web --stop-timeout 1 --label tier=web spelaion/app:test /bin/talk >/dev/null
' || { echo "the Podman of podman-docker did not start its container" >&2; exit 1; }
rm -f /tmp/app.tar
touch /run/containers-ready

exec /usr/sbin/sshd -D -e
