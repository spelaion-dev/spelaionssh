#!/bin/sh
# Starts the server ROLE names: bastion, target, target-nosftp or telnet.
set -eu

ssh_server() { # sshd_config to use
  # The host key comes from ./keys, mounted at /keys, whose permissions sshd would refuse (on
  # Windows every mounted file is 0777): it gets a private copy.
  key="/keys/hostkeys/${HOSTKEY:?HOSTKEY names the server in ./keys/hostkeys}/ssh_host_ed25519_key"
  install -m 600 "$key" /etc/ssh/ssh_host_ed25519_key
  install -m 644 "$key.pub" /etc/ssh/ssh_host_ed25519_key.pub
  cp "/etc/spelaion/$1" /etc/ssh/sshd_config
}

case "${ROLE:-}" in
  bastion)
    ssh_server sshd_bastion.conf
    ;;
  target)
    ssh_server sshd_target.conf
    # What a forward reaches: an echo service that only listens on the target's loopback.
    socat TCP-LISTEN:7777,bind=127.0.0.1,fork,reuseaddr EXEC:cat &
    ;;
  target-nosftp)
    ssh_server sshd_target.conf
    sed -i '/^Subsystem/d' /etc/ssh/sshd_config
    socat TCP-LISTEN:7777,bind=127.0.0.1,fork,reuseaddr EXEC:cat &
    ;;
  telnet)
    exec telnetd -F -p 23 -l /bin/login
    ;;
  *)
    echo "ROLE must be bastion, target, target-nosftp or telnet, not '${ROLE:-}'" >&2
    exit 64
    ;;
esac

exec /usr/sbin/sshd -D -e
