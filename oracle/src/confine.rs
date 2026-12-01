//! What only Linux can do for a real run. The real arm is one of Linux:
//! elsewhere this file is another, which does nothing.

use crate::job::Setup;
use std::path::Path;
use std::process::Command;
use std::{fs, io, mem, process};

/// Readies this thread, and those it starts, for a real run: a network
/// that is up, a user with no privilege over it, and one CPU if the run
/// keeps to one.
pub(crate) fn confine(setup: &Setup) {
    if setup.netns {
        loopback();
        unprivileged();
    }
    if setup.pinned {
        pin();
    }
}

/// Brings up the loopback of a new network namespace, and sets what a
/// namespace takes from the machine back to what Linux starts with.
fn loopback() {
    let mut up = Command::new("ip");
    let status = up.args(["link", "set", "lo", "up"]).status();
    let ran = status.as_ref().is_ok_and(|status| status.success());
    assert!(ran, "{up:?}: {status:?}");
    let settings = [
        ("ipv4/ip_default_ttl", "64"),
        ("ipv4/igmp_max_memberships", "20"),
        ("ipv4/tcp_rmem", "4096 131072 6291456"),
        ("ipv4/tcp_wmem", "4096 16384 4194304"),
        ("ipv6/bindv6only", "0"),
    ];
    for (setting, value) in settings {
        let path = Path::new("/proc/sys/net").join(setting);
        fs::write(&path, value).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    }
}

/// Has a run that aborts leave no core behind. Whatever the machine has
/// to collect cores may take longer over one than a run is waited for,
/// and an abort would then pass for a hang.
pub(crate) fn coreless() {
    // SAFETY: the call takes numbers and changes a flag of this process.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
}

/// Gives up what the root of a namespace may do. The run is that of a
/// user, who is denied what a user is: a port below 1024, for one.
fn unprivileged() {
    // The third version of the call, for this thread.
    let header: [u32; 2] = [0x2008_0522, 0];
    // What is effective, permitted and inheritable, in two words each.
    let none = [0u32; 6];
    // SAFETY: both are plain data, of the size this version reads.
    let dropped = unsafe { libc::syscall(libc::SYS_capset, header.as_ptr(), none.as_ptr()) };
    assert_eq!(dropped, 0, "capset: {}", io::Error::last_os_error());
}

/// Keeps this thread to one CPU, out of those it may run on: its threads
/// then run in turns.
fn pin() {
    let size = mem::size_of::<libc::cpu_set_t>();
    // SAFETY: the sets are plain data, and the affinity is this thread's
    // to ask for and to set.
    unsafe {
        let mut allowed: libc::cpu_set_t = mem::zeroed();
        // A machine that lets no thread ask, or choose, runs the case
        // anyway.
        if libc::sched_getaffinity(0, size, &mut allowed) != 0 {
            return;
        }
        let cpus = 0..libc::CPU_SETSIZE as usize;
        let allowed: Vec<_> = cpus.filter(|cpu| libc::CPU_ISSET(*cpu, &allowed)).collect();
        let Some(cpu) = allowed.get(process::id() as usize % allowed.len().max(1)) else {
            return;
        };
        let mut one: libc::cpu_set_t = mem::zeroed();
        libc::CPU_SET(*cpu, &mut one);
        libc::sched_setaffinity(0, size, &one);
    }
}
