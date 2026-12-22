#!/bin/sh
# Every check, against an sshd in this same container. See README.md.
set -u
N=30
SSH="ssh -q -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ControlPath=/tmp/cm-%r"
SFTP="sftp -q -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ControlPath=/tmp/cm-%r"
start() { # LogLevel
  [ -f /tmp/sshd.pid ] && kill "$(cat /tmp/sshd.pid)" 2>/dev/null; sleep 0.3
  : > /tmp/sshd.log
  /usr/sbin/sshd -f /etc/ssh/spike.conf -o PidFile=/tmp/sshd.pid -o LogLevel="$1" -E /tmp/sshd.log
  sleep 0.3
}
up() { $SSH -o ControlMaster=yes -fN "$1@127.0.0.1"; sleep 0.3; }
down() { $SSH -O exit "$1@127.0.0.1" 2>/dev/null; sleep 0.2; }
ms() { echo $(( $(date +%s%N) / 1000000 )); }
batch() { # samples
  i=0; while [ $i -lt "$1" ]; do
    echo "get /proc/stat /tmp/stat"; echo "get /proc/meminfo /tmp/meminfo"; echo "df /"; i=$((i+1)); done; }

echo "## 1. What an ordinary login reads over SFTP, by login shell"
start INFO
for u in ash bash fish; do
  up $u; rm -f /tmp/stat /tmp/meminfo
  batch 1 | $SFTP -b - $u@127.0.0.1 > /tmp/out 2>&1
  echo "$u: exit $?; $(head -n 1 /tmp/stat | cut -c1-30)...; $(grep -c . /tmp/stat) lines, $(wc -c < /tmp/stat) bytes; $(grep MemAvailable /tmp/meminfo)"
  [ $u = ash ] && tail -n 2 /tmp/out
  down $u
done

echo "## 2. Where it cannot be read"
rm -f /tmp/forced.log
for u in forced chroot; do
  up $u; rm -f /tmp/stat
  batch 1 | timeout 10 $SFTP -b - $u@127.0.0.1 > /tmp/out 2>&1
  echo "$u: exit $?; read: $([ -s /tmp/stat ] && echo yes || echo no); said: $(tail -n 1 /tmp/out)"
  down $u
done
echo "forced command started by one SFTP channel: $(grep -c started /tmp/forced.log)"
: > /tmp/forced.log; up forced
for i in 1 2 3 4 5; do $SSH forced@127.0.0.1 'cat /proc/stat' > /tmp/out 2>&1; done
echo "forced command started by five exec requests: $(grep -c started /tmp/forced.log); the answer was: $(cat /tmp/out)"
down forced

echo "## 3. A server that allows one session"
start INFO; up one; (sleep 2; echo still-here) | $SSH one@127.0.0.1 'cat' > /tmp/first & sleep 0.5
# `ProxyCommand=false`: when the shared connection refuses, ssh cannot open one of its own.
echo "df /" | $SFTP -o ControlMaster=no -o ProxyCommand=false -b - one@127.0.0.1 > /tmp/out 2>&1
echo "the SFTP channel: exit $?; the server said: $(grep -ic 'no more sessions' /tmp/sshd.log) time(s) no more sessions"
wait %1 2>/dev/null; wait; echo "the first session afterwards: $(cat /tmp/first)"; down one

for level in INFO VERBOSE; do
  echo "## 4. $N readings at LogLevel $level"
  start $level; up bash
  a=$(wc -l < /tmp/sshd.log); t=$(ms)
  batch $N | $SFTP -b - bash@127.0.0.1 > /dev/null 2>&1
  b=$(wc -l < /tmp/sshd.log)
  echo "one SFTP channel held open: $((b-a)) log lines, $(( ($(ms)-t) / N )) ms a reading"
  t=$(ms); i=0
  while [ $i -lt $N ]; do
    $SSH bash@127.0.0.1 'cat /proc/stat /proc/meminfo; df -P -k /' > /dev/null; i=$((i+1)); done
  c=$(wc -l < /tmp/sshd.log)
  echo "one command a reading:      $((c-b)) log lines, $(( ($(ms)-t) / N )) ms a reading"
  [ $level = INFO ] && sed -n "$((a+1)),${b}p" /tmp/sshd.log
  down bash
done

echo "## 5. What the held channel costs the server"
start INFO; up bash
(batch 200; sleep 2) | $SFTP -b - bash@127.0.0.1 > /dev/null 2>&1 & sleep 1.8
for p in $(pgrep -f /usr/lib/ssh/sftp-server); do
  echo "$(tr '\0' ' ' < /proc/$p/cmdline): $(grep VmRSS /proc/$p/status), $(awk '{print $14+$15}' /proc/$p/stat) CPU ticks ($(getconf CLK_TCK) a second) for 200 readings"
done
wait; down bash

echo "## 6. The two files held open and read again, on a server that logs every SFTP operation"
start INFO; up bash
# Started as a command: sshd drops what a subsystem writes to its error output, the log here.
LOGGED='/usr/lib/ssh/sftp-server -e -l INFO'
python3 /held.py $SSH bash@127.0.0.1 "$LOGGED"
echo "lines sftp-server -l INFO logged for it: $(wc -l < /tmp/held.err)"; sed 's/^/  /' /tmp/held.err
echo "the same 10 readings opening the files each time: $(batch 10 | $SFTP -s "$LOGGED" -b - bash@127.0.0.1 2>&1 >/dev/null | grep -cE '^(session|open|close|statvfs) ') lines"
down bash
ssh -V 2>&1; echo "$(nproc) CPUs, Linux $(uname -r)"
