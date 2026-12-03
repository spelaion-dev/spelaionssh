#!/bin/sh
# Starts the host that has kubectl (SSH-104): each account's kubeconfig, then sshd.
set -eu

# The host key from ./keys, copied: sshd refuses the mount's permissions on Windows.
dir=/keys/hostkeys/kubehost
install -m 600 "$dir/ssh_host_ed25519_key" /etc/ssh/ssh_host_ed25519_key
install -m 644 "$dir/ssh_host_ed25519_key.pub" /etc/ssh/ssh_host_ed25519_key.pub

# The cluster as the compose network names it, with the static tokens of kube/tokens.csv.
kubeconfig() { # user, token
  home=$(getent passwd "$1" | cut -d: -f6)
  mkdir -p "$home/.kube"
  cat > "$home/.kube/config" <<CONFIG
apiVersion: v1
kind: Config
clusters:
- name: test
  cluster:
    server: https://k3s:6443
    insecure-skip-tls-verify: true
users:
- name: $1
  user:
    token: $2
contexts:
- name: test
  context:
    cluster: test
    user: $1
current-context: test
CONFIG
  chown -R "$1:$1" "$home/.kube"
  chmod 600 "$home/.kube/config"
}
kubeconfig spelaion spelaion-admin-token
kubeconfig spelaion-reader spelaion-reader-token
kubeconfig spelaion-nokubectl spelaion-admin-token

exec /usr/sbin/sshd -D -e
