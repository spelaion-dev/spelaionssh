# A host of containers (SSH-93, ADR-015): an OpenSSH server whose accounts reach a Docker
# daemon of its own (Docker in Docker, so nothing of the machine's Docker is reached), and
# Podman, both a stand-in and the real one (SSH-177). Its accounts, all logging in with
# testing/docker's keys:
#   spelaion           in the `docker` group: the real engine
#   spelaion-denied    not in it: the engine's own "permission denied"
#   spelaion-noengine  a PATH with neither engine
#   spelaion-podman    a PATH with no `docker` and the stand-in `podman` (stand-in/podman)
#   spelaion-rootless  a PATH with no `docker` and the real Podman, rootless
#   spelaion-podman-docker  the same, and a `docker` that runs it (podman-docker/docker, SSH-400)
FROM docker:27-dind

RUN apk add --no-cache --upgrade openssh-client-common openssh-server openssh-sftp-server \
      podman crun fuse-overlayfs shadow-uidmap \
 && (addgroup -S docker 2>/dev/null || true) \
 && for user in spelaion spelaion-denied spelaion-noengine spelaion-podman; do \
      adduser -D -s /bin/sh "$user" && echo "$user:*" | chpasswd -e; \
    done \
 && adduser -D -s /bin/sh -u 1100 spelaion-rootless \
 && adduser -D -s /bin/sh -u 1101 spelaion-podman-docker \
 && printf '%s:*\n' spelaion-rootless spelaion-podman-docker | chpasswd -e \
 && printf '%s:65536\n' spelaion-rootless:200000 spelaion-podman-docker:300000 > /etc/subuid \
 && cp /etc/subuid /etc/subgid \
 && adduser spelaion docker \
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_config /etc/ssh/sshd_config
COPY entrypoint.sh /etc/spelaion/entrypoint.sh
COPY stand-in/podman /opt/stand-in/podman
COPY podman-docker/docker /opt/podman-docker/docker
RUN chmod 755 /opt/stand-in/podman /opt/podman-docker/docker
# Rootless Podman inside a container: no systemd, no cgroups to delegate, no network needed.
COPY containers.conf /etc/containers/containers.conf
COPY storage.conf /etc/containers/storage.conf

EXPOSE 22
ENTRYPOINT []
CMD ["/bin/sh", "/etc/spelaion/entrypoint.sh"]
