# turmoil

The full-stack entry point for the turmoil family. Bundles a runtime, a
simulated network, and a simulated filesystem behind a single `Builder` — start
here if you want a complete simulation harness. Reach for `turmoil-net` or
`turmoil-fs` directly if you're assembling your own runtime.

Each host's TCP and UDP sockets run on [`turmoil-net`](../turmoil-net).

Filesystem simulation uses [`turmoil-fs`](../turmoil-fs) behind the
`unstable-fs` feature. Use the filesystem shims under `turmoil::fs::shim`
to access each host's simulated filesystem.

```toml
[dev-dependencies]
turmoil = "0.7"
```

## Barriers (unstable)

*Requires the `unstable-barriers` feature.*

Barriers let tests observe and control specific points in the code under
test. A `trigger(event)` call in production code (conditionally compiled)
blocks until the test resolves it, giving you deterministic scheduling of
arbitrary events without threading them through the network. See the
`barriers` module for details.
