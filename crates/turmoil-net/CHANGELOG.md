# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/tokio-rs/turmoil/compare/turmoil-net-v0.1.0...turmoil-net-v0.2.0) - 2026-12-07

### Added

- *(net)* [**breaking**] fragment UDP datagrams and bound reassembly ([#300](https://github.com/tokio-rs/turmoil/pull/300))
- *(net)* [**breaking**] support custom harnesses and preserve socket lifecycles ([#299](https://github.com/tokio-rs/turmoil/pull/299))
- *(net)* add TCP try_read_vectored

### Fixed

- *(net)* don't hardcode the Linux errno for a failed multicast leave ([#315](https://github.com/tokio-rs/turmoil/pull/315))
- *(net)* take listener wakers without reallocating

### Other

- add Tokio readiness APIs and fix TCP retries ([#298](https://github.com/tokio-rs/turmoil/pull/298))
- store interfaces in named fields ([#304](https://github.com/tokio-rs/turmoil/pull/304))
- add UDP broadcast and multicast ([#297](https://github.com/tokio-rs/turmoil/pull/297))
- tighten turmoil-net and turmoil-fs READMEs
# 0.1.0 (May 4, 2026)

Initial release. `turmoil-net` is a deterministic simulated socket
stack: production code imports `tokio::net`, tests swap the import for
`turmoil_net::shim::tokio::net` and run against the simulated fabric.

### Added

- `shim::tokio::net` — drop-in replacements for `TcpStream`,
  `TcpListener`, `UdpSocket`, and `ToSocketAddrs`, matching `tokio::net`
  type-for-type and error-kind-for-error-kind.
- `Net` / `EnterGuard` — primitives for building custom test
  harnesses: `add_host`, `enter`, and the `egress_all` / `evaluate` /
  `deliver` trio for driving the fabric.
- `fixture::lo` and `fixture::ClientServer` — batteries-included
  fixtures for single-host and N-server/1-client topologies.
- `Rule` / `Verdict` / `rule()` — packet-level fault injection with
  `Pass` / `Deliver(delay)` / `Drop` verdicts. `Latency::fixed` ships
  as a built-in rule.
- `KernelConfig` — builder for per-host MTU, buffer caps, backlog, and
  retransmit thresholds.
- `Netstat` — Linux-style socket snapshot for inspecting connection
  state during a test failure.
- TCP with retransmit: count-based go-back-N for data segments and SYN
  handshake retries, surfacing `TimedOut` on exhaustion.
- UDP with MTU-bounded datagrams (`EMSGSIZE` on oversize).
