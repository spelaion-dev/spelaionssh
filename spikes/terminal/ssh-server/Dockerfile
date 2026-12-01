# An SSH server to flood from, for the spike's `--ssh` runs. Never expose it: the password is
# in this file. The measuring script binds it to 127.0.0.1 and removes it when done.
FROM alpine:3.22
RUN apk add --no-cache openssh-server \
 && ssh-keygen -A \
 && adduser -D -s /bin/sh spike \
 && echo 'spike:spike' | chpasswd \
 && awk 'BEGIN { while (bytes < 104857600) { line = sprintf("2026-12-01T10:%02d:%02d.%03dZ worker %d queue flush checkpoint replica lag %d ms GET /api/v1/items %d", n / 60 % 60, n % 60, n % 1000, n % 17, n % 900, 200 + n % 300); n++; print line; bytes += length(line) + 1 } }' > /flood.txt
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e", "-o", "PasswordAuthentication=yes"]
