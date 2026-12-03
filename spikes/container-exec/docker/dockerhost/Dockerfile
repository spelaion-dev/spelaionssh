# The host of the containers: OpenSSH with a shell and the Docker client. Its daemon is the
# machine's, through the socket compose mounts.
FROM alpine:3.20

RUN apk add --no-cache openssh-server openssh-keygen docker-cli \
 && adduser -D -s /bin/sh spike \
 && echo 'spike:*' | chpasswd -e \
 && mkdir -p /etc/ssh/authorized_keys \
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_config /etc/ssh/sshd_config
COPY entrypoint.sh /entrypoint.sh

EXPOSE 22
CMD ["/bin/sh", "/entrypoint.sh"]
