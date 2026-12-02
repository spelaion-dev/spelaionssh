#!/bin/sh
# Generates the test keys into ./keys. Run by the `keys` service of compose.yaml on every `up`
# (inside the container, where this folder is /work); it makes only what is missing.
#
# Test values, not secrets: ./keys is ignored by git, and no private key is ever committed.
#   id_ed25519          the client's key, without a passphrase
#   id_ed25519_pass     with the passphrase "spelaion-test"
#   id_rsa              RSA 3072 without a passphrase (the rsa-sha2 path)
#   id_agent            for tests that load it into an agent and never read it from disk
#   authorized_keys     what every SSH server accepts for the user "spelaion": the four above
#   hostkeys/<server>/  each SSH server's ed25519 host key, kept across containers
#   known_hosts         those host keys under the names and ports a test uses to reach them
set -eu
cd /work
mkdir -p keys/hostkeys
cd keys

client_key() { # file, passphrase, comment, [type args...]
  file=$1 pass=$2 comment=$3
  shift 3
  [ -f "$file" ] || ssh-keygen -q "$@" -N "$pass" -C "$comment" -f "$file"
}
client_key id_ed25519 "" spelaion-test -t ed25519
client_key id_ed25519_pass spelaion-test spelaion-test-pass -t ed25519
client_key id_rsa "" spelaion-test-rsa -t rsa -b 3072
client_key id_agent "" spelaion-test-agent -t ed25519
cat id_ed25519.pub id_ed25519_pass.pub id_rsa.pub id_agent.pub > authorized_keys

: > known_hosts.new
host_key() { # server, names it is reached by...
  server=$1
  shift
  mkdir -p "hostkeys/$server"
  key="hostkeys/$server/ssh_host_ed25519_key"
  [ -f "$key" ] || ssh-keygen -q -t ed25519 -N "" -C "$server" -f "$key"
  for name in "$@"; do
    echo "$name $(cut -d' ' -f1,2 "$key.pub")" >> known_hosts.new
  done
}
host_key bastion1 "[127.0.0.1]:24221"
host_key bastion2 bastion2
host_key target target "[127.0.0.1]:24222"
host_key target-nosftp target-nosftp "[127.0.0.1]:24223"
mv known_hosts.new known_hosts

# The files belong to whoever owns this folder, not to the container's root, so the tests can
# read them; private keys are then readable only by that owner, as OpenSSH's client wants.
# When the folder seems to be root's (Docker Desktop's mounts of Windows folders, which WSL then
# sees as root's), every file stays readable by everyone instead: these are test keys.
owner=$(stat -c %u:%g /work)
chown -R "$owner" /work/keys
if [ "$owner" = "0:0" ]; then mode=644; else mode=600; fi
find . -type f ! -name '*.pub' ! -name authorized_keys ! -name known_hosts -exec chmod "$mode" {} +
echo "test keys ready in testing/docker/keys"
