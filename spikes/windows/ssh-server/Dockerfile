# The SSH server the windows spike moves a session on: OpenSSH with vim and htop, the two
# full-screen programs the experiment watches. Never expose it: the password is in this file.
# The measuring script binds it to 127.0.0.1 and removes it when done.
FROM alpine:3.22
RUN apk add --no-cache openssh-server vim htop ncurses-terminfo-base \
 && ssh-keygen -A \
 && adduser -D -s /bin/sh spike \
 && echo 'spike:spike' | chpasswd
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e", "-o", "PasswordAuthentication=yes"]
