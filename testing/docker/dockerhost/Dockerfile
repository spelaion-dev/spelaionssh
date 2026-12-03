# A host of containers (SSH-93, ADR-015): an OpenSSH server whose accounts reach a Docker
# daemon of its own (Docker in Docker, so nothing of the machine's Docker is reached), and a
# stand-in Podman. Its accounts, all logging in with testing/docker's keys:
#   spelaion           in the `docker` group: the real engine
#   spelaion-denied    not in it: the engine's own "permission denied"
#   spelaion-noengine  a PATH with neither engine
#   spelaion-podman    a PATH with no `docker` and the stand-in `podman` (stand-in/podman)
FROM docker:27-dind

RUN apk add --no-cache --upgrade openssh-client-common openssh-server openssh-sftp-server \
 && (addgroup -S docker 2>/dev/null || true) \
 && for user in spelaion spelaion-denied spelaion-noengine spelaion-podman; do \
      adduser -D -s /bin/sh "$user" && echo "$user:*" | chpasswd -e; \
    done \
 && adduser spelaion docker \
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_config /etc/ssh/sshd_config
COPY entrypoint.sh /etc/spelaion/entrypoint.sh
COPY stand-in/podman /opt/stand-in/podman
RUN chmod 755 /opt/stand-in/podman

EXPOSE 22
ENTRYPOINT []
CMD ["/bin/sh", "/etc/spelaion/entrypoint.sh"]
