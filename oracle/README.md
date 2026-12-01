# turmoil-oracle

Oracle tests for turmoil. A case is a behavioural example written once against
the real API: `tokio::net`, `tokio::fs`, or the `io-uring` crate. It is
compiled twice:

- The **real** arm runs it on real Tokio and a real kernel. What it observes
  is recorded as a snapshot. That snapshot is the oracle.
- The **sim** arm runs the same source with turmoil's types in place of the
  real ones, and has to observe the same.

| Suite | Real | Simulated |
|---|---|---|
| `net` | `tokio::net`, on the loopback of a fresh network namespace | `turmoil_net::shim::tokio::net`, under `fixture::lo` |
| `fs` | `tokio::fs`, in a scratch directory | `turmoil::fs::shim::tokio::fs`, in a `turmoil::Sim` client |
| `uring` | `io-uring` and Tokio's `AsyncFd` | `turmoil::io_uring`, in a `turmoil::Sim` client |

## Running

```sh
# The simulated arm against the snapshots. Needs nothing real.
cargo test -p turmoil-oracle --all-features --no-fail-fast

# The real arm against the snapshots: is the oracle still what was recorded?
cargo test -p turmoil-oracle --all-features --no-fail-fast -- --ignored

# The real arm writes the snapshots.
TURMOIL_ORACLE=record cargo test -p turmoil-oracle --all-features -- --ignored
```

Both arms are Linux: elsewhere the crate builds, and has no tests.

Without `--all-features` only the `net` suite builds: the `fs` and `io-uring`
features turn on the unstable features of `turmoil` that those suites need.
Add `--test <area>` to run one area, and a name to run one case.

The real arm runs as a user who is not root. Its `net` suite needs
`unshare` and `ip`, and a kernel that lets a user make namespaces. To record
the `fs` and `uring` suites, `TMPDIR` and the build have to be on two kinds of
filesystem: `TMPDIR=/dev/shm` where they are not.

## Layout

An area is a test target, in a directory of its own:

```
tests/<area>/main.rs       # turmoil_oracle::suite!(net);
tests/<area>/cases.rs      # the cases, compiled once per arm
tests/<area>/snapshots/    # <case>.snap from the real arm, <case>.gap where turmoil differs
```

`src/` holds what each arm puts in scope for the cases (`net`, `fs`,
`io_uring`, helpers) and how each arm runs one. To add an area, copy the
`main.rs` of one in the same suite.

## Writing a case

```rust
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What is written on one end is read on the other, and no more.
async fn bytes_cross_a_pair(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    t.note("write", client.write_all(b"hello").await);
    let mut buf = [0; 16];
    let read = server.read(&mut buf).await;
    t.note("read", read.map(|n| Bytes(&buf[..n])));
    t.note("a second read", soon(server.read(&mut buf)).await);
}

cases!(bytes_cross_a_pair);
```

A case notes what it observes, and the notes are its transcript. Name the
types through the module of the suite (`net::TcpStream`, `fs::File`,
`super::io_uring::opcode`), so that each arm compiles the case against its
own. A case that `cases!` does not list fails the build.

A snapshot says which cases it was recorded from. After a change to the code
of a `cases.rs`, record its area again: until then its tests fail, since an
oracle for other code is none.

An editor needs `rust-analyzer.cargo.features = "all"` to see the `fs` and
`uring` areas. It resolves a case against the simulated arm, so a name that
the editor rejects and the real API has is one the shim lacks. An area about
such an API has the real arm alone, and its snapshots wait for the shim:

```rust
turmoil_oracle::suite!(net, real_only = "the shim has no TcpSocket");
```

### What makes a case sound

The transcript has to be the same on every run and on every machine. The real
arm checks what it can. To record a case it runs it ten times
(`TURMOIL_ORACLE_RUNS`), and refuses a case whose runs differ. The runs take
turns on two filesystems, and after the first two, with and without their
threads sharing one CPU, with many threads for Tokio to work on files with.
The rest is in how a case is written.

- **Note results, not the machine.** Only an `Observe` value can be noted, and
  each is written the same in both arms: an error by its kind and the name of
  its number, an address with `<p1>`, `<p2>`… for its port, a path with
  `<root>` for the scratch directory. Wrap a payload in `Bytes`, a mode in
  `Octal`, a port in `Port`, the result of a completion in `Ret`. Inodes,
  devices, timestamps, descriptors, the size of a directory and how much a
  buffer holds are the machine: note what holds between them (`a.ino() ==
  b.ino()`, `after > before`).
- **One flow of control writes the transcript.** `note` takes `&mut
  Transcript`. What runs beside the case, in a `join!` or a task, returns its
  results to be noted afterwards, so the order of the lines is the order of the
  case and not that of a scheduler. For the same reason a `select!` is
  `biased;`, and what completes in an order of its own is sorted before it is
  noted (`names()`, `results()`).
- **Wait with `settle()` and `soon()`, not with a time of your own.**
  `settle().await` lets what is under way arrive: use it before a `try_*` call
  or `ready()`, after the peer closed, and between two changes whose
  timestamps are compared. `soon(future).await` is `Pending` when the future
  is still waiting after a while: that is how to note that something does not
  happen. Yielding is no wait: a simulation moves nothing until its time
  passes. Neither is anything that keeps a `spawn_blocking` task running
  meanwhile: the clock of a simulation stands still until it ends.
- **Poll by hand to see a future wait.** `tokio_test::task::spawn(future)`
  gives a future that a case polls itself: note `poll()` while it is
  `Pending`, `is_woken()` once the peer acted, and `poll()` again. This is for
  sockets. Whether a file operation is ready at its first poll is up to a
  thread.
- **Treat a stream as a stream.** How many bytes one `read` or `write` moves
  is up to the system: note what `read_exact`, `read_to_end` or `write_all`
  come to.
- **Flush before looking elsewhere.** Tokio writes a file on another thread:
  `flush().await` before observing it through `metadata()`, a path or another
  handle. The runs cannot always tell a flush that is missing.
- **Let nothing hang on which file operation came first.** Tokio does what is
  asked of it at once on a thread each, in either order: two operations on one
  name in a `join!` or in two tasks, or a write that was not flushed and what
  follows it. Note what holds in either order.
- **Hold the thread to show what is in flight.** `Held::thread()` keeps the
  one thread busy that the real arm then gives Tokio for files, until
  `release().await`: what a case asks meanwhile has not happened yet. Such a
  case is marked in the list, `cases!(#[one_thread] name)`, and records the
  order of that one thread, which is not an order Tokio promises.
- **Ask the filesystem of the arm.** `fs::try_exists(&path)` and
  `fs::metadata(&path)`, never `path.exists()`: what a `Path` asks is the disk
  of the machine in both arms. The lints refuse it.
- **End with nothing running.** Await the tasks a case spawned, or abort and
  await them, and reap every completion of a ring.
- **Stay below `t.root()`, by absolute paths.** Bind port 0. Cases run in
  parallel.
- **Keep a case to one behaviour.** A gap is pinned per case, and a small case
  makes a gap that says one thing.
- **Use `#[allow]`, not `#[expect]`.** A lint may fire in one arm only.

## Gaps

When turmoil differs, the simulated test fails with the difference: every line
of both transcripts, with `-` before what only the real arm has and `+` before
what only turmoil has.

```
fs_file_rw::a_write_to_a_file_open_to_read: turmoil differs from real:
- write: Ok(2)
- flush: Err(Uncategorized/EBADF)
+ write: Err(Uncategorized/EBADF)
+ flush: Ok(())
  the file: Ok(b"0123456789")
```

Fix turmoil, or fix the case if it asked for something no simulation owes it.
A difference that stays for now is put on file as a known gap:

```sh
TURMOIL_ORACLE=accept cargo test -p turmoil-oracle --all-features --test <area>
```

That writes `<case>.gap` beside the snapshot: a `#` line for the reason, then
the difference. Replace the `TODO` with the reason, starting with a short name
for the cause that the gaps of one cause share. The case fails until it has a
reason, and passes from then on for as long as the difference is exactly the
one on file. A gap that closes fails until its file is removed, and a gap that
changes on either side fails until it is accepted and explained again. So
every difference from the oracle is a failing test or a file that says why.

```sh
# Every known gap, with its reason.
grep -r '^#' oracle/tests --include='*.gap'

# The same, with what differs.
TURMOIL_ORACLE=show cargo test -p turmoil-oracle --all-features -- --nocapture
```

A run is a process of its own, so a simulation that does not get to the end of
a case is a difference like any other. The transcript then ends with how it
stopped: `!! panicked` (so does a case that notes a thousand lines),
`!! timed out` (twenty seconds of simulated time), `!! livelocked` (polled
without end while no simulated time passes), `!! hung` (never came back),
`!! aborted` or `!! crashed`. A panic or a time out in the real arm is a
broken case.

### Worlds

The `fs` and `uring` suites run each case in two worlds of the simulation:
the usual one, where the disk answers at once, and one with
`FsConfig::io_latency`, where it takes its time. Each runs under several
seeds, which have to agree: `!! unstable` is where they stop agreeing. The
second world has tests of its own (`sim::cases::latency::<case>`), and goes by
`<case>.gap` unless it differs in a way of its own, which is then in
`<case>.latency.gap`.

### What a whole suite sets aside

The `net` suite compares errors by their kind, and by their number only where
the kind is `Uncategorized`: `turmoil_net` makes its errors from a kind, so
`raw_os_error()` is `None` where the real one has a number. That is the one
difference a suite does not look at, and `SUITE` in `src/net/mod.rs` is where
to start looking.

## What the snapshots assume

A snapshot starts with where it was recorded: the kernel, the compiler and
the versions of the crates that are the oracle. The real arm on another
machine is held to the same snapshots, and a few of them hold only where the
machine is like that one:

- Linux 6.4 or later, with IPv6, and the C library of GNU. Some answers of
  the kernel are newer than their manual pages, and `canonicalize` is the
  `realpath` of the C library.
- Filesystems that stamp a file to better than the 25 ms of `settle()` and
  have `O_TMPFILE`: tmpfs, xfs, ext4 and btrfs do.
- The Tokio of the lock file. What Tokio does without saying so, like taking
  an accepted stream to be readable, changes between its releases, and a new
  one may move the oracle. Record again and read the difference.
- A Tokio without its own `io-uring` feature, which this workspace would turn
  on for file operations: the cases that hold the thread of the blocking pool
  need Tokio to work on files there.

## Scope

Both arms have one host. The real arm cannot partition a network, delay a
packet or crash a disk, so turmoil's fault injection has no oracle here, and
neither has what a timer of the kernel decides: retransmission, keepalive, a
full backlog.

`crates/turmoil/tests/fs_conformance.rs` compares `std::fs` and its shim on
the spot, path by path, with no snapshots. That is where a case about how a
path resolves belongs. The cases here are about what `tokio::fs` adds.
