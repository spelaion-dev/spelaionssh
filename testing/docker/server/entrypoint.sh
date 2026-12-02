#!/bin/sh
# Starts the server ROLE names: bastion, target, target-nosftp or telnet. OLD_MACS=1 gives a
# bastion the old server's listeners on 2200 and 2201 as well.
set -eu

ssh_server() { # sshd_config to use
  # The host keys come from ./keys, mounted at /keys, whose permissions sshd would refuse (on
  # Windows every mounted file is 0777): each gets a private copy. The config names the ed25519
  # one; any other type the server has in ./keys (bastion1's ECDSA and RSA) is added after it.
  dir="/keys/hostkeys/${HOSTKEY:?HOSTKEY names the server in ./keys/hostkeys}"
  cp "/etc/spelaion/$1" /etc/ssh/sshd_config
  for type in ed25519 ecdsa rsa; do
    key="$dir/ssh_host_${type}_key"
    [ -f "$key" ] || continue
    install -m 600 "$key" "/etc/ssh/ssh_host_${type}_key"
    install -m 644 "$key.pub" "/etc/ssh/ssh_host_${type}_key.pub"
    [ "$type" = ed25519 ] || echo "HostKey /etc/ssh/ssh_host_${type}_key" >> /etc/ssh/sshd_config
    # A host certificate beside the key (target's): shown only to a client that asks for one.
    if [ -f "$key-cert.pub" ]; then
      install -m 644 "$key-cert.pub" "/etc/ssh/ssh_host_${type}_key-cert.pub"
      echo "HostCertificate /etc/ssh/ssh_host_${type}_key-cert.pub" >> /etc/ssh/sshd_config
    fi
  done
}

# Two more sshd listeners shaped like an old server (SpelaionDB's SDB-562 and ADR-097), with no
# AEAD cipher, so a MAC must be agreed: 2200 offers only hmac-sha1 and hmac-md5 (a client that
# still has hmac-sha1 reaches it), 2201 only hmac-md5 (refused, naming both sides' MACs).
old_mac_listeners() {
  /usr/sbin/sshd -p 2200 -o PidFile=/run/sshd-2200.pid \
    -o Ciphers=aes128-ctr,aes192-ctr,aes256-ctr -o MACs=hmac-sha1,hmac-md5
  /usr/sbin/sshd -p 2201 -o PidFile=/run/sshd-2201.pid \
    -o Ciphers=aes128-ctr,aes192-ctr,aes256-ctr -o MACs=hmac-md5
}

case "${ROLE:-}" in
  bastion)
    ssh_server sshd_bastion.conf
    if [ "${OLD_MACS:-}" = 1 ]; then old_mac_listeners; fi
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
