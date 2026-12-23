"""SFTP v3 by hand over `ssh -s … sftp`: the two /proc files opened once and read again and
again from offset 0, as the core's RawSftpSession could, and the disk asked with statvfs."""
import struct, subprocess, sys, time

READINGS = 10
ssh = sys.argv[1:]
p = subprocess.Popen(ssh, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open("/tmp/held.err", "wb"))
number = 0
sent = received = 0


def text(value):
    value = value.encode()
    return struct.pack(">I", len(value)) + value


def packet(kind, body):
    global sent
    data = struct.pack(">IB", len(body) + 1, kind) + body
    sent += len(data)
    p.stdin.write(data)
    p.stdin.flush()


def answer():
    global received
    size = struct.unpack(">I", p.stdout.read(4))[0]
    received += size + 4
    data = p.stdout.read(size)
    return data[0], data[1:]


def ask(kind, body):
    global number
    number += 1
    packet(kind, struct.pack(">I", number) + body)
    kind, data = answer()
    return kind, data[4:]


packet(1, struct.pack(">I", 3))
_, hello = answer()
print("statvfs@openssh.com offered:", b"statvfs@openssh.com" in hello)


def open_file(path):
    kind, data = ask(3, text(path) + struct.pack(">II", 1, 0))
    assert kind == 102, (path, kind, data)
    return data[4 : 4 + struct.unpack(">I", data[:4])[0]]


def read(handle):
    kind, data = ask(5, struct.pack(">I", len(handle)) + handle + struct.pack(">QI", 0, 4096))
    assert kind == 103, (kind, data)
    return data[4:].decode()


stat, memory = open_file("/proc/stat"), open_file("/proc/meminfo")
before, changes, start = None, 0, (sent, received)
for _ in range(READINGS):
    cpu = [int(n) for n in read(stat).split("\n")[0].split()[1:9]]
    mem = dict(line.split(":") for line in read(memory).split("\n")[:3])
    if before:
        spent = sum(cpu) - sum(before)
        idle = cpu[3] + cpu[4] - before[3] - before[4]
        changes += spent > 0
        last = f"CPU {100 * (spent - idle) / spent:.0f} %" if spent else "CPU unchanged"
    before = cpu
    time.sleep(0.2)
kind, data = ask(200, text("statvfs@openssh.com") + text("/"))
bsize, frsize, blocks, free, avail = struct.unpack(">5Q", data[:40])
total, available = (int(mem[k].split()[0]) for k in ("MemTotal", "MemAvailable"))
print(f"{READINGS} readings through the same two handles: {changes} of {READINGS - 1} differ from the one before")
print(f"{last}, memory {100 * (total - available) / total:.0f} %, disk {100 * (blocks - free) / (blocks - free + avail):.0f} %")
print(f"a reading of CPU and memory: {(sent - start[0]) // READINGS} bytes sent, {(received - start[1]) // READINGS} received (SFTP's own)")
p.stdin.close()
p.wait()
