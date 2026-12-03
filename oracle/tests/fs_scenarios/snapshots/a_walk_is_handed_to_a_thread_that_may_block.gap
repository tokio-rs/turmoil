# no-fs-on-other-threads: std::fs works on whichever thread calls it, so a walk handed to spawn_blocking reads the directories there; the shim finds the simulated filesystem in a thread-local that only the thread running the simulation has entered, so its first call on the blocking thread panics with "no Fs is current" (crates/turmoil-fs/src/lib.rs:1383)
- the walk: Ok(Ok(["bin", "bin/run", "data", "data/empty", "data/table", "latest", "private", "private/key", "readme", "shortcut"]))
+ the walk: Err("the thread panicked")
