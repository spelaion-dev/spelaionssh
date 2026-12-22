# One container with the server and the client in it: nothing is published.
FROM alpine:3.22
RUN apk add --no-cache openssh-server openssh-keygen openssh-sftp-server openssh-client-default \
    fish bash coreutils python3 \
 && for user in ash:/bin/sh bash:/bin/bash fish:/usr/bin/fish forced:/bin/sh chroot:/bin/sh one:/bin/sh; do \
      adduser -D -s "${user#*:}" "${user%%:*}" && echo "${user%%:*}:x" | chpasswd; done \
 && ssh-keygen -A && ssh-keygen -q -t ed25519 -N '' -f /root/.ssh/id_ed25519 \
 && cp /root/.ssh/id_ed25519.pub /etc/ssh/spike_keys && chmod 644 /etc/ssh/spike_keys \
 && printf 'echo "started $(date +%%s)" >> /tmp/forced.log\necho "Welcome to the menu"\n' > /usr/local/bin/menu
COPY sshd.conf /etc/ssh/spike.conf
COPY inside.sh held.py /
CMD ["sh", "/inside.sh"]
