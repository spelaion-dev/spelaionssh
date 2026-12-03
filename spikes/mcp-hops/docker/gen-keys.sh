#!/bin/sh
# Test keys (not real secrets; ./keys is ignored by git):
#   id_agent          only ever loaded into an agent (Pageant or the Windows OpenSSH agent);
#                     the server reads only id_agent.pub, to know which key to ask for
#   authorized/spike  what the four servers accept for the user "spike"
set -eu
cd /keys
mkdir -p authorized
[ -f id_agent ] || ssh-keygen -q -t ed25519 -N "" -C "spike-mcp-agent" -f id_agent
cat id_agent.pub > authorized/spike
chmod 644 authorized/spike
echo "keys ready in ./keys"
