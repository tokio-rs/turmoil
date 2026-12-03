# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.8.0](https://github.com/tokio-rs/turmoil/compare/turmoil-v0.7.2...turmoil-v0.8.0) - 2026-12-03

### Added

- *(fs)* [**breaking**] rebuild the filesystem on an inode tree ([#309](https://github.com/tokio-rs/turmoil/pull/309))
- *(turmoil)* add Sim::step_by ([#306](https://github.com/tokio-rs/turmoil/pull/306))
- *(turmoil)* add Builder::build_with_rng ([#303](https://github.com/tokio-rs/turmoil/pull/303))
- *(net)* [**breaking**] align TCP readiness and peek signatures with Tokio ([#289](https://github.com/tokio-rs/turmoil/pull/289))
- *(net)* add TcpStream::ready and poll_ready
- *(net)* add TCP try_read_vectored
- extract turmoil-fs and turmoil-io_uring as standalone crates ([#283](https://github.com/tokio-rs/turmoil/pull/283))
- *(turmoil)* add simulated io_uring behind unstable-io_uring
- *(fs)* add short_read_probability fault injection

### Fixed

- *(io-uring)* publish queued SQEs on sync and drop ([#310](https://github.com/tokio-rs/turmoil/pull/310))
- *(turmoil)* avoid allocating in in_simulation, sim_elapsed, since_epoch ([#294](https://github.com/tokio-rs/turmoil/pull/294))
- *(fs)* refuse to open a directory for writing or creation ([#308](https://github.com/tokio-rs/turmoil/pull/308))
- *(fs)* fail create_dir_all when a file is in the way ([#307](https://github.com/tokio-rs/turmoil/pull/307))
- *(fs)* move directory contents when renaming a directory ([#305](https://github.com/tokio-rs/turmoil/pull/305))
- *(fs)* report renamed directories as directories ([#302](https://github.com/tokio-rs/turmoil/pull/302))
- *(fs)* also short-read O_DIRECT files
- fix path for README doctest:x

### Other

- *(fs)* [**breaking**] simplify setup — Fs is now a handle, enter takes no context ([#284](https://github.com/tokio-rs/turmoil/pull/284))
- restructure READMEs for multi-crate workspace
- automate releases with release-plz ([#276](https://github.com/tokio-rs/turmoil/pull/276))
- move README.md back to root:x
- Convert to workspace and scaffold turmoil-net ([#273](https://github.com/tokio-rs/turmoil/pull/273))
# Unreleased

### Breaking

- `turmoil::net::tcp::OwnedReadHalf::poll_peek` now takes `&mut self`
  instead of `Pin<&mut Self>`, matching Tokio. Update explicit calls from
  `OwnedReadHalf::poll_peek(Pin::new(&mut half), cx, buf)` to
  `OwnedReadHalf::poll_peek(&mut half, cx, buf)`, or use
  `half.poll_peek(cx, buf)`. This requires a breaking release.

### Added

- Add `Builder::build_with_rng` to supply random numbers from a callback,
  allowing callers to change the random draws during a simulation ([#303]).

[#303]: https://github.com/tokio-rs/turmoil/pull/303

### Changed

- The `unstable-fs` and `unstable-io_uring` features now re-export from
  the standalone [`turmoil-fs`](https://crates.io/crates/turmoil-fs) and
  [`turmoil-io-uring`](https://crates.io/crates/turmoil-io-uring) crates.
  Public API surface is unchanged: code using
  `turmoil::fs::shim::std::fs::*` and `turmoil::io_uring::*` continues to
  compile.
- `turmoil-fs` is no longer a scaffold; it is published as `0.1.0`.
- `turmoil-io-uring` is published as `0.1.0`.

# 0.7.2 (April 24, 2026)

### Added

- Add end-to-end flow control for TCP streams ([#265])

[#265]: https://github.com/tokio-rs/turmoil/pull/265

### Changed

- Send RST when a TcpStream is dropped with unread data ([#269])
- Enforce O_DIRECT buffer alignment in simulated filesystem ([#266])
- Drop parking_lot from tokio feature list ([#267])
- Remove experimental disclaimer from README ([#268])
- Fix rng warning and flakey example test ([#263])

[#263]: https://github.com/tokio-rs/turmoil/pull/263
[#266]: https://github.com/tokio-rs/turmoil/pull/266
[#267]: https://github.com/tokio-rs/turmoil/pull/267
[#268]: https://github.com/tokio-rs/turmoil/pull/268
[#269]: https://github.com/tokio-rs/turmoil/pull/269

# 0.7.1 (January 29, 2026)

### Added

- Add simulated filesystem and barriers for deterministic testing ([#250], [#254])
  - `unstable-fs` feature: Drop-in replacements for std::fs and tokio::fs with durability simulation
  - `unstable-barriers` feature: Inject hooks at specific code points for deterministic test control
- Add `turmoil::net::lookup_host` ([#257])
- Add API to check whether we are inside a simulation ([#258])
- Add `UdpSocket::try_recv` ([#255])
- Add `crate::since_epoch()` API to return logical time elapsed since epoch ([#249])
- Add ci to check external types ([#250])
- Update to rand 0.9 ([#215])

[#215]: https://github.com/tokio-rs/turmoil/pull/215
[#249]: https://github.com/tokio-rs/turmoil/pull/249
[#250]: https://github.com/tokio-rs/turmoil/pull/250
[#254]: https://github.com/tokio-rs/turmoil/pull/254
[#255]: https://github.com/tokio-rs/turmoil/pull/255
[#257]: https://github.com/tokio-rs/turmoil/pull/257
[#258]: https://github.com/tokio-rs/turmoil/pull/258

### Changed

- Let network faults affect in-flight messages ([#252])
- Provide clearer panic message when link is missing ([#261])

[#252]: https://github.com/tokio-rs/turmoil/pull/252
[#261]: https://github.com/tokio-rs/turmoil/pull/261

# 0.7.0 (November 3, 2025)

### Added

- Add a basic cluster simulation example ([#233])
- Seed tokio with the world rng ([#245])
- Update deps ([#236], [#237], [#239], [#241])
- Add bind drop test ([#235])

[#233]: https://github.com/tokio-rs/turmoil/pull/233
[#235]: https://github.com/tokio-rs/turmoil/pull/235
[#236]: https://github.com/tokio-rs/turmoil/pull/236
[#237]: https://github.com/tokio-rs/turmoil/pull/237
[#239]: https://github.com/tokio-rs/turmoil/pull/239
[#241]: https://github.com/tokio-rs/turmoil/pull/241
[#245]: https://github.com/tokio-rs/turmoil/pull/245

### Fixed

- Fix clippy lint violations ([#242], [#244])
- Remove prost from build-dependencies ([#238])

[#238]: https://github.com/tokio-rs/turmoil/pull/238
[#242]: https://github.com/tokio-rs/turmoil/pull/242
[#244]: https://github.com/tokio-rs/turmoil/pull/244

### Breaking

- Change `Builder` to accept an rng seed ([#246])

[#246]: https://github.com/tokio-rs/turmoil/pull/246

# 0.6.6 (March 10, 2025)

### Added

- Add UDP multicast, broadcast simulation ([#224], [#226])
- Improve host ports exhausted panic message ([#218])
- Add explicit tracing output when runtime shuts down due to no clients ([#213])
- Update Axum example to `0.8` ([#221])


[#226]: https://github.com/tokio-rs/turmoil/pull/226
[#224]: https://github.com/tokio-rs/turmoil/pull/224
[#221]: https://github.com/tokio-rs/turmoil/pull/221
[#218]: https://github.com/tokio-rs/turmoil/pull/218
[#213]: https://github.com/tokio-rs/turmoil/pull/213

### Fixed

- TcpListener: fix a race condition where a peer going away causes the next connection to hang ([#224])
- `sim_elapsed()`: Synchronize host clock against global clock following restart ([#216])
- Small typo fixes ([#214])

[#224]: https://github.com/tokio-rs/turmoil/pull/224
[#216]: https://github.com/tokio-rs/turmoil/pull/216
[#214]: https://github.com/tokio-rs/turmoil/pull/214

# 0.6.5 (January 28, 2025)

### Added

- Add peek to TcpStream ([#206])

### Fixed

- Various clippy and dependency chores

[#206]: https://github.com/tokio-rs/turmoil/pull/206

# 0.6.4 (October 9, 2024)

### Added

- Add established_tcp_stream_count{,_on} ([#188])
- Allow one way partitionings ([#187])
- Implement Debug for UdpSocket ([#179])

[#179]: https://github.com/tokio-rs/turmoil/pull/179
[#187]: https://github.com/tokio-rs/turmoil/pull/187
[#188]: https://github.com/tokio-rs/turmoil/pull/188

# 0.6.3 (July 15, 2024)

### Added

- Add try_write to TcpStream ([#176])
- Add ability to run hosts in random order ([#173])
- Add API parity stubs for UDP sockets/TCP streams ([#174])

[#173]: https://github.com/tokio-rs/turmoil/pull/173
[#174]: https://github.com/tokio-rs/turmoil/pull/174
[#176]: https://github.com/tokio-rs/turmoil/pull/176

# 0.6.2 (April 3, 2024)

### Added

- Enable tokio io driver ([#171])

### Fixed

- Make sim_elapsed function safe to call outside of simulation ([#170])

[#170]: https://github.com/tokio-rs/turmoil/pull/170
[#171]: https://github.com/tokio-rs/turmoil/pull/171 

# 0.6.1 (January 10, 2024)

### Added

- Documentation on using tracing with Turmoil ([#155] [#164])
- Add a check for port exhaustion ([#157])
- Add `turmoil::sim_elapsed`` for retrieving total simulation virtual time ([#164])
- Update Axum example to use axum 0.7 and hyper 1 ([#154])

[#154]: https://github.com/tokio-rs/turmoil/pull/154
[#155]: https://github.com/tokio-rs/turmoil/pull/155
[#157]: https://github.com/tokio-rs/turmoil/pull/157
[#164]: https://github.com/tokio-rs/turmoil/pull/164

# 0.6.0 (November 17, 2023)

### Added 

- Documentation to the sim builder ([#152])

### Fixed

- Avoid trying to spawn on teardown when rt is gone ([#153])
- Deliver loopback packets in the next step ([#153])

### Breaking

- Remove `rng` from sim builder as it wasn't applied when building.
    This is technically a bug fix, but will break consumers.
    Use `build_with_rng` instead ([#150])

[#150]: https://github.com/tokio-rs/turmoil/pull/150
[#152]: https://github.com/tokio-rs/turmoil/pull/152
[#153]: https://github.com/tokio-rs/turmoil/pull/153

# 0.5.8 (November 6, 2023)

### Fixed

- Fix subtraction overflow bug with latency ([#147]) 
- Fix ephemeral port leak upon tcp stream shutdown ([#145]) 

[#147]: https://github.com/tokio-rs/turmoil/pull/147
[#145]: https://github.com/tokio-rs/turmoil/pull/145

# 0.5.7 (October 20, 2023)

### Added

- Add reverse DNS resolution capabilities ([#141])

### Fixed

- Fix duplicate FIN in the drop glue ([#142])
- Extend loopback workaround ([#140])

[#142]: https://github.com/tokio-rs/turmoil/pull/142
[#141]: https://github.com/tokio-rs/turmoil/pull/141
[#140]: https://github.com/tokio-rs/turmoil/pull/140

# 0.5.6 (July 24, 2023)

### Added

- Return io::Error instead of panicking ([#130])
- Add network manipulation capabilities to Sim ([#129])
- Tracing improvments ([#124])

[#124]: https://github.com/tokio-rs/turmoil/pull/124
[#129]: https://github.com/tokio-rs/turmoil/pull/129
[#130]: https://github.com/tokio-rs/turmoil/pull/130

# 0.5.5 (June 6, 2023)

### Added

- Make socket buffer capacity configurable ([#121])

### Fixed

- Fix reverse dns lookups on static binds ([#120])

[#120]: https://github.com/tokio-rs/turmoil/pull/120
[#121]: https://github.com/tokio-rs/turmoil/pull/121

# 0.5.4 (May 23, 2023)

### Added

- Support ephemeral port assignments on bind ([#110])
- Add support for Ipv6 network/binds ([#113])
- Add support for loopback ([#118]) 

### Fixed

- Filter out equal IpAddrs for regex matching ([#116]) 
- Remove inconsistent address resolution ([#114])
- Fix bug in binding an in use port ([#117]) 

[#110]: https://github.com/tokio-rs/turmoil/pull/110
[#113]: https://github.com/tokio-rs/turmoil/pull/113
[#114]: https://github.com/tokio-rs/turmoil/pull/114
[#116]: https://github.com/tokio-rs/turmoil/pull/116
[#117]: https://github.com/tokio-rs/turmoil/pull/117
[#118]: https://github.com/tokio-rs/turmoil/pull/118

# 0.5.3 (Mar 22, 2023)

### Added

- Expose whether a host has software running ([#108])
- DNS improvements ([#109])

### Fixed

- Fix AsyncRead impl for TcpStream ([#107])

[#107]: https://github.com/tokio-rs/turmoil/pull/107
[#108]: https://github.com/tokio-rs/turmoil/pull/108
[#109]: https://github.com/tokio-rs/turmoil/pull/109

# 0.5.2 (Mar 13, 2023)

### Added

- Add more support for UDP([#100], [#101], [#102])

[#100]: https://github.com/tokio-rs/turmoil/pull/100
[#101]: https://github.com/tokio-rs/turmoil/pull/101
[#102]: https://github.com/tokio-rs/turmoil/pull/102

# 0.5.1 (Mar 1, 2023)

### Added

- gRPC example ([#81])
- axum example ([#91])

### Fixed

- Handle task cancellation due to crashing a host ([#85])
- Remove runtime after host crashes ([#89])

[#81]: https://github.com/tokio-rs/turmoil/pull/81
[#85]: https://github.com/tokio-rs/turmoil/pull/85
[#89]: https://github.com/tokio-rs/turmoil/pull/89
[#91]: https://github.com/tokio-rs/turmoil/pull/91

# 0.5 (Feb 8, 2023)

### Added

- Expose a mechanism to manually drive the Sim ([#76])
- Add option to query hosts via regex ([#77])
- Add network topology introspection ([#78])

[#76]: https://github.com/tokio-rs/turmoil/pull/76
[#77]: https://github.com/tokio-rs/turmoil/pull/77
[#78]: https://github.com/tokio-rs/turmoil/pull/78

### Changed

- The following methods use a new trait (`ToIpAddrs`) for host lookup which
  includes the same implementations as `ToIpAddr`.
  - `Sim#bounce`
  - `Sim#crash`
  - `Sim#set_link_fail_rate`
  - `Sim#set_max_message_latency`
  - `repair`
  - `partition`
  - `release`
  - `hold`

# 0.4 (Jan 10, 2023)

### Added

- Add more type conversions for ToSocketAddrs ([#71])
- Add host error support ([#67])

### Changed

- Make tokio unstable opt in ([#73])
- Rename ToSocketAddr to ToSocketAddrs ([#60])

[#73]: https://github.com/tokio-rs/turmoil/pull/73
[#71]: https://github.com/tokio-rs/turmoil/pull/71
[#67]: https://github.com/tokio-rs/turmoil/pull/67
[#60]: https://github.com/tokio-rs/turmoil/pull/60

# 0.3.3 (Dec 7, 2022)

### Fixed

- Fix host elapsed time across software restarts ([#65])

[#65]: https://github.com/tokio-rs/turmoil/pull/65

# 0.3.2 (Nov 14, 2022)

### Added

- Expose the sim's epoch and elapsed duration ([#54])

[#54]: https://github.com/tokio-rs/turmoil/pull/54

# 0.3.1 (Nov 9, 2022)

### Added

- Add local/peer addrs to tcp types
- Expose host elapsed time

### Changed

- Use tracing levels for different network events ([#53])

[#53]: https://github.com/tokio-rs/turmoil/pull/53

### Fixed

- Fix host crash behavior ([#52])

[#52]: https://github.com/tokio-rs/turmoil/pull/52

# 0.3.0 (Oct 28, 2022)

### Added

- Bind to multiple ports per host
- Simulated networking (UDP and TCP) that mirror tokio::net
- Client host error handling

### Changed

- Logging uses `tracing` for writing events

# 0.2.0 (Aug 11, 2022)

- Initial release
