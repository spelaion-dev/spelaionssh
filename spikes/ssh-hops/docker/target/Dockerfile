# The target: an ordinary OpenSSH server with a shell, SFTP and something to forward to.
FROM alpine:3.20

RUN apk add --no-cache openssh-server openssh-keygen openssh-sftp-server socat sudo \
 && adduser -D -s /bin/sh spike \
 && adduser -D -s /bin/sh other \
 && echo 'spike:*' | chpasswd -e \
 && mkdir -p /etc/ssh/authorized_keys \
 && rm -f /etc/ssh/ssh_host_* \
 # ADR-010, "browsing as another user": the SFTP program through sudo, without a password.
 && echo 'spike ALL=(root) NOPASSWD: /usr/lib/ssh/sftp-server' > /etc/sudoers.d/sftp \
 && chmod 440 /etc/sudoers.d/sftp

COPY sshd_config /etc/ssh/sshd_config
COPY entrypoint.sh /entrypoint.sh

EXPOSE 22
CMD ["/bin/sh", "/entrypoint.sh"]
