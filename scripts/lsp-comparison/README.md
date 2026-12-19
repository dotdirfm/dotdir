# LSP transport comparison (#389)

**Keep dotdir-lsp-client.** On the real server, the p95 completion times
differed by four microseconds. The alternative added roughly 160 KB to
the stripped probe, increased clean build time and still needs integration
work for bounded input, cancellation and extension services.

This is an isolated Cargo workspace. Its dependencies and lockfile stay out
of desktop packaging. Run from this directory on macOS with Python 3 and
clangd installed. Use fresh target directories for a clean build measurement.

```sh
cargo fetch --locked
for mode in current candidate; do
  CARGO_TARGET_DIR="../../target/comparison-$mode" /usr/bin/time -p \
    cargo build --release --locked --offline --features "$mode"
done
python3 compare.py
python3 compare.py clangd
```

## Results

Apple Silicon, Rust 1.100.0, Apple clangd 21.0.0. The Python peer checks
ordering and makes a reverse request before returning 32 items per completion.
The clangd workload checks that the result contains a member from the unsaved
buffer. Each process runs initialize, didOpen, 500 full changes each followed by
a completion, then shutdown and exit. Startup ends at the initialize response.
Completion timings include change delivery, request, response and validation.
These are desktop protocol operations measured outside the GPUI renderer.

Medians of five alternating process pairs. Each latency column is the median
of the corresponding per-process statistic. Peak RSS is the maximum reported
by macOS `time -l` for the invocation including its child. It is dominated by
the server and cannot establish client-only memory savings.

| Peer | Client | Startup ms | p50 µs | p95 µs | Peak RSS bytes |
| --- | --- | ---: | ---: | ---: | ---: |
| Python | Current | 20.944 | 40 | 55 | 14,057,472 |
| Python | async-lsp | 22.213 | 78 | 93 | 13,991,936 |
| clangd | Current | 17.700 | 2,937 | 3,610 | 118,472,704 |
| clangd | async-lsp | 19.435 | 2,853 | 3,606 | 117,833,728 |

| Standalone probe | Stripped bytes | Clean build wall seconds | Driver lines |
| --- | ---: | ---: | ---: |
| Current | 668,720 | 12.36 | 47 |
| async-lsp | 828,592 | 17.71 | 85 |

Build times are single runs with dependencies cached and separate empty
target directories. Driver counts exclude the common workload. The release
probes include only the referenced portions of their crates. The desktop
already shares some of those dependencies, so these deltas cannot predict
installer size or total application build time.

## Compatibility findings

- The isolated lock resolves async-lsp 0.2.4 against lsp-types 0.95.1.
  DotDir uses 0.97.0. The prototype uses JSON values and local request types
  to avoid crossing incompatible Rust types. Porting the typed API would
  require conversions or coordinated dependency changes.
- Both clients handled a custom server request with a numeric ID during
  document traffic. The candidate uses a Router and futures-lite with
  async-process. No Tokio runtime was required. A production integration
  would still need DotDir's authenticated adapter routing, virtual documents,
  command dispatch and per-session policy.
- DotDir rejects inbound frames over 64 MiB before allocating the body.
  In the tested candidate, the frame reader allocates the announced length
  directly. A bounded reader or upstream change is required for parity.
  Introducing lsp-server for framing would duplicate the shared codec already
  used by native providers without replacing the session layer.
- DotDir tracks deadlines and explicitly cancels expired and closed-document
  requests by ID. The candidate's socket assigns outgoing IDs internally.
  Dropping its reply future does not send a cancellation notification.
  Incoming cancellation middleware alone would leave this gap.
- Both probes checked successful child exit. DotDir also has a bounded wait
  and kill/reap fallback. The prototype uses kill-on-drop and the runner's
  timeout. Equivalent stuck-child and late-response tests would be necessary
  before migration. These cancellation and framing findings come from source
  review, separate from the timed happy path.
- The candidate declares MIT OR Apache-2.0. The probe ships no application
  artifacts. Adoption would require regenerating and reviewing dependency
  notices for the chosen runtime and transitive dependencies.

The existing client has 1,023 lines including tests, initialization and the
request table. Only part of that would disappear. Revisit if the dependency
versions converge and the candidate offers bounded framing and explicit
outgoing cancellation with less application glue.

## Experimental SSH language server (#652)

The [stdio bridge](ssh_bridge.py) runs a fixed `clangd --background-index=false`
command over OpenSSH. It needs a POSIX client, a verified SSH alias, a key that
works without prompts, remote command execution and clangd on the remote PATH.
A shell-less SFTP account can still browse and search files but cannot run this
prototype. Nothing is installed remotely. The desktop does not enable it.

Launch from a trusted LSP client with an explicit grant for one project.

```sh
python3 scripts/lsp-comparison/ssh_bridge.py sftp://lab/home/me/project --trust sftp://lab/home/me/project
```

The alias and DotDir connection name must agree, with the mount rooted at
`/`. The grant must match the exact SFTP root. Keep it outside project settings.
Granting access lets clangd read the remote project, its build configuration and
dependencies as the SSH user. URI filtering cannot sandbox a remote process or
resolve server-side symlinks. Do not opt in for an untrusted project.

The bridge translates document URIs, locations and workspace edit keys. It
returns proposed edits to the client for review. It rejects out-of-tree URIs,
server-initiated requests, malformed frames and messages above 16 MiB. Server
stderr is discarded. Only versioned diagnostics for open documents are relayed.
A document change invalidates outstanding requests across the project. Cancellation
is relayed and late results are discarded. Disconnect ends the session. Start a
new bridge, initialize and reopen the current buffers to reconnect.

### Reproduction and observations

With AsyncSSH 2.24.2, OpenSSH and clangd available, run
`python3 scripts/lsp-comparison/test_ssh_bridge.py`. A disposable SSH server
runs a fixed clangd command against two temporary files. The test compares the
same requests on direct and SSH transports. It covers a server exit during
initialization, a fresh connection, hover, completion, definition, diagnostics
after a revision change and a proposed two-file rename. Separate checks cover
grant mismatch, URI boundaries, cancellation, stale replies and framing.

Five runs on macOS arm64 with Apple clangd 21 produced the following medians.
Each hover sample uses ten requests after one warm-up request.

| Transport | Initialization | Median warm hover |
| --- | ---: | ---: |
| Direct stdio | 16.46 ms | 0.333 ms |
| SSH loopback | 27.18 ms | 0.569 ms |

Loopback omits real network round-trip latency. Measure on representative remote
hosts before considering automatic integration, especially for completion.
