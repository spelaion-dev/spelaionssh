#!/bin/sh
# Test keys (not real secrets; ./keys is ignored by git):
#   id_ed25519        without a passphrase
#   id_ed25519_pass   with the passphrase "spelaion-test"
#   id_rsa            RSA 3072 without a passphrase (the rsa-sha2 path)
#   id_agent          never read by the spike from disk: it is only loaded into an agent
#   authorized/spike  what the three servers accept for the user "spike"
set -eu
cd /keys
mkdir -p authorized
[ -f id_ed25519 ] || ssh-keygen -q -t ed25519 -N "" -C "spike-plain" -f id_ed25519
[ -f id_ed25519_pass ] || ssh-keygen -q -t ed25519 -N "spelaion-test" -C "spike-passphrase" -f id_ed25519_pass
[ -f id_rsa ] || ssh-keygen -q -t rsa -b 3072 -N "" -C "spike-rsa" -f id_rsa
[ -f id_agent ] || ssh-keygen -q -t ed25519 -N "" -C "spike-agent" -f id_agent
cat id_ed25519.pub id_ed25519_pass.pub id_rsa.pub id_agent.pub > authorized/spike
chmod 644 authorized/spike
echo "keys ready in ./keys"
