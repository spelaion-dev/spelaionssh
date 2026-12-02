# Every server of the test environment but the proxies: the bastions, the targets and the
# Telnet server, chosen at startup by ROLE (see entrypoint.sh). The `keys` service also uses it,
# for ssh-keygen. Built after the SSH-2 spike's images (spikes/ssh-hops/docker).
FROM alpine:3.22

# vim and htop: the full-screen programs the core's copy of the screen is tested with.
RUN apk add --no-cache openssh-server openssh-keygen openssh-sftp-server busybox-extras socat \
    vim htop \
 && adduser -D -s /bin/sh spelaion \
 # The target's password; the bastions refuse passwords. Also the Telnet login.
 && echo 'spelaion:spelaion-test' | chpasswd \
 && mkdir -p /etc/ssh/authorized_keys \
 # No host keys in the image: each server gets its own from ./keys (gen-keys.sh).
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_bastion.conf sshd_target.conf entrypoint.sh knock.sh gate.sh /etc/spelaion/

EXPOSE 22 23 2200 2201 24241 24242/udp 24243
CMD ["/bin/sh", "/etc/spelaion/entrypoint.sh"]
