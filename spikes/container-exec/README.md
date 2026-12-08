# Spike: a shell in a container or a pod as a session

SSH-91, ADR-015's experiment. **Throwaway code**: it exists to produce the evidence recorded in
[ADR-015](../../docs/adr/0015-containers-and-pods.md), and nothing in the product depends on it.
It is its own Cargo workspace, outside the repository's. It depends on the product's
`spelaion-transport`, so the SSH side is measured with what the core uses.

## What is here

- `compose.yaml`:
  - `bastion1` (published on `127.0.0.1:42321`) and `bastion2`, the SSH-2 spike's bastions;
  - `dockerhost`, an SSH server whose user may run `docker`, through the machine's Docker
    socket;
  - `spelaionssh-spike-app`, the container a shell is opened in;
  - `k3s`, a one-node Kubernetes cluster on `127.0.0.1:46443`, with its own kubeconfig written
    to `./kube/`.
- `k8s/pod.yaml`: the pod `spike-pod`.
- `src/main.rs`: three ways in, each running the same checks.
  - `docker`: `docker exec -it spelaionssh-spike-app sh` on an SSH exec channel with a PTY,
    through both bastions. The command is built as ADR-022 says: a fixed program and
    options, and the name checked against Docker's allowlist and written bare.
  - `kubectl`: `kubectl exec -it spike-pod -- sh`, started here from a list of arguments in a
    local pseudo-terminal (`portable-pty` 0.9: ConPTY on Windows, `openpty` on Unix), with
    the spike's own kubeconfig. It is passed both as `--kubeconfig` and as `KUBECONFIG`.
  - `local-docker`: `docker exec -it spelaionssh-spike-app sh` the same way, for Docker on
    the person's own machine.

  The checks: `stty size`, a resize, two full-screen programs (`top` and `vi`, which writes a
  file), Ctrl+C on a `sleep`, a flood of 20 MB and the shell answering after it, and what the
  session sees when the container is killed or the pod deleted.

## Running it

```sh
docker compose up -d --build --wait
cargo run -- docker kubectl local-docker
docker compose down -v      # the cluster's image and volume are big
```

On Windows, give the programs as full paths to their `.exe` (see the findings):

```powershell
$env:SPIKE_KUBECTL = "C:\Program Files\Docker\Docker\resources\bin\kubectl.exe"
$env:SPIKE_DOCKER  = "C:\Program Files\Docker\Docker\resources\bin\docker.exe"
cargo run -- docker kubectl local-docker
```

**Never with the person's kubeconfig:** the spike only ever names `./kube/spike.yaml`.

### Linux in a container (what was run on 2026-12-03)

There was no Rust toolchain in WSL, so the Unix side was built and run in Alpine containers.
The run container shares the cluster's network, so the kubeconfig's `127.0.0.1:6443` works,
and it is given the Docker socket. The SSH side is the same code on every system and was not
run again there.

```sh
docker run --rm -v "$REPO:/repo" -v spike-exec-linux-target:/target \
  -w /repo/spikes/container-exec -e CARGO_TARGET_DIR=/target rust:alpine \
  sh -c "apk add musl-dev && cargo build"
docker run --rm --network container:spelaionssh-spike-exec-k3s-1 -v "$REPO:/repo" \
  -v spike-exec-linux-target:/target -v /var/run/docker.sock:/var/run/docker.sock \
  -e SPIKE_KUBE_PORT=6443 alpine:3.20 \
  sh -c "apk add docker-cli kubectl && /target/debug/container-exec-spike kubectl local-docker"
docker volume rm spike-exec-linux-target
```

For the owner, on a real Linux desktop and on a Mac: install Rust, Docker and `kubectl`, then
run the first block above. Those results are not here yet.

## Results (2026-12-03)

Windows 11, Docker Desktop. Every check passed on each way in:

| | docker over SSH, two hops | kubectl, ConPTY | docker, ConPTY | kubectl, Linux pty | docker, Linux pty |
|---|---|---|---|---|---|
| Prompt | 86 ms | 278 ms | 136 ms | 189 ms | 83 ms |
| Resize seen by `stty` | yes | yes | yes | yes | yes |
| `top`, `vi` | yes | yes | yes | yes | yes |
| Ctrl+C stops `sleep` | yes | yes | yes | yes | yes |
| 20 MB flood | 20 MB/s | 22 MB at 10.3 MB/s | 22 MB at 12.5 MB/s | 16.4 MB/s | 22.9 MB/s |
| The shell answers after it | 51 ms | 3 ms | 2 ms | 4 ms | 3 ms |
| End: container killed or pod deleted | exit status 137 | ends 2.2 s after the delete | ends 0.4 s after the kill | ends 2.1 s after | ends at once |

Names: the hostile names (`x; touch /tmp/pwned`, `-it`, `a b`, `$(id)`) are refused before
anything is sent; the unit test covers more.

What the findings mean for the product is in ADR-015, "Experiment (SSH-91)".
