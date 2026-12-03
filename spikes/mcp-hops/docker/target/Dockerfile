# A plain OpenSSH server with a shell: what an agent's command runs on.
FROM alpine:3.20

RUN apk add --no-cache openssh-server openssh-keygen \
 && adduser -D -s /bin/sh spike \
 # Alpine locks accounts without a password and sshd rejects them even with a key.
 && echo 'spike:*' | chpasswd -e \
 && mkdir -p /etc/ssh/authorized_keys \
 # No host keys in the image: each container generates its own when it starts, so
 # recreating a container changes its host key (the "changed key" case).
 && rm -f /etc/ssh/ssh_host_*

COPY sshd_config /etc/ssh/sshd_config

EXPOSE 22
CMD ["/bin/sh", "-c", "ssh-keygen -A && exec /usr/sbin/sshd -D -e"]
