//! How an observation is written into a transcript.
//!
//! Only what [`Observe`] is implemented for can be noted, and each
//! implementation writes the same text in both arms for the same behaviour:
//! an error by its kind and the name of its number, an address without the
//! port the system picked, a path without the scratch directory. What says
//! more about the machine than about the behaviour, like the `Debug` of a
//! `Metadata`, is left out on purpose. Note the parts of it that matter.

use std::ffi::{OsStr, OsString};
use std::fmt::{Debug, Write};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::task::Poll;
use tokio::io::Ready;
use tokio::time::error::Elapsed;

/// Which errors a transcript tells the number of.
#[derive(Clone, Copy)]
pub(crate) enum Numbers {
    /// Every error that has one: the suite holds the simulation to the
    /// numbers of the system.
    // The suites that do are behind features.
    #[allow(dead_code)]
    All,
    /// Only the errors whose kind says nothing, where the number is all
    /// there is to tell them apart by: the suite holds the simulation to
    /// the kinds.
    Uncategorized,
}

/// What stands in for the values that differ between the two arms without
/// a difference in behaviour.
pub struct Redaction {
    /// The ports seen so far. A port is written as its place in here.
    ports: Vec<u16>,
    /// The scratch directory of the case.
    root: Option<PathBuf>,
    numbers: Numbers,
}

impl Redaction {
    pub(crate) fn new(root: Option<PathBuf>, numbers: Numbers) -> Self {
        let ports = Vec::new();
        Self {
            ports,
            root,
            numbers,
        }
    }

    pub(crate) fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Writes a port: `0` as it is, and any other as `<pN>`, numbered by
    /// when the transcript first saw it. The same port is the same symbol.
    fn port(&mut self, port: u16, out: &mut String) {
        if port == 0 {
            return out.push('0');
        }
        let seen = self.ports.iter().position(|seen| *seen == port);
        let index = seen.unwrap_or_else(|| {
            self.ports.push(port);
            self.ports.len() - 1
        });
        write!(out, "<p{}>", index + 1).unwrap();
    }

    /// Writes a path, with `<root>` for the scratch directory it is in.
    fn path(&self, path: &Path, out: &mut String) {
        let below = self.root().and_then(|root| path.strip_prefix(root).ok());
        let shown = match below {
            // Joining nothing would leave a slash behind.
            Some(below) if below.as_os_str().is_empty() => "<root>".into(),
            Some(below) => Path::new("<root>").join(below),
            None => path.to_owned(),
        };
        // A name that is no text is written by its bytes: two of them
        // then differ, which as text they may not.
        match shown.to_str() {
            Some(text) => write!(out, "{text:?}").unwrap(),
            None => write!(out, "\"{}\"", shown.as_os_str().as_bytes().escape_ascii()).unwrap(),
        }
    }
}

/// A value that a transcript can hold.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be noted",
    note = "note the parts of it that both arms have in common: a count, a flag, a kind of error",
    note = "wrap bytes in `Bytes`, a mode in `Octal`, a port in `Port`, and plain data in `Dbg`"
)]
pub trait Observe {
    fn observe(&self, redaction: &mut Redaction, out: &mut String);
}

impl<T: Observe + ?Sized> Observe for &T {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        (**self).observe(redaction, out)
    }
}

impl<T: Observe + ?Sized> Observe for &mut T {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        (**self).observe(redaction, out)
    }
}

macro_rules! displayed {
    ($($type:ty)*) => {
        $(impl Observe for $type {
            fn observe(&self, _: &mut Redaction, out: &mut String) {
                write!(out, "{self}").unwrap()
            }
        })*
    };
}

macro_rules! debugged {
    ($($type:ty)*) => {
        $(impl Observe for $type {
            fn observe(&self, _: &mut Redaction, out: &mut String) {
                write!(out, "{self:?}").unwrap()
            }
        })*
    };
}

// No `u16`: that is what a port is, and a port is noted as a `Port`.
displayed!(bool u8 u32 u64 u128 usize i8 i16 i32 i64 i128 isize);
displayed!(IpAddr Ipv4Addr Ipv6Addr);
debugged!(() char str String io::ErrorKind std::cmp::Ordering);

impl Observe for io::Error {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        let kind = format!("{:?}", self.kind());
        // The kind that `std` gives a number it has no kind for. It has no
        // name to match it by.
        let telling = kind != "Uncategorized";
        out.push_str(&kind);
        match (self.raw_os_error(), redaction.numbers) {
            (Some(_), Numbers::Uncategorized) if telling => {}
            (Some(errno), _) => write!(out, "/{}", Errno(errno)).unwrap(),
            (None, _) => {}
        }
    }
}

impl Observe for Elapsed {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        out.push_str("Elapsed")
    }
}

impl<T: Observe, E: Observe> Observe for Result<T, E> {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        let (name, inner): (_, &dyn Observe) = match self {
            Ok(value) => ("Ok", value),
            Err(error) => ("Err", error),
        };
        wrapped(name, inner, redaction, out)
    }
}

/// Whether a future had come to something when the case stopped waiting.
impl<T: Observe> Observe for Poll<T> {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        match self {
            Poll::Ready(value) => wrapped("Ready", value, redaction, out),
            Poll::Pending => out.push_str("Pending"),
        }
    }
}

impl<T: Observe> Observe for Option<T> {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        match self {
            Some(value) => wrapped("Some", value, redaction, out),
            None => out.push_str("None"),
        }
    }
}

fn wrapped(name: &str, inner: &dyn Observe, redaction: &mut Redaction, out: &mut String) {
    out.push_str(name);
    out.push('(');
    inner.observe(redaction, out);
    out.push(')');
}

fn listed<'a>(
    (open, close): (char, char),
    items: impl IntoIterator<Item = &'a dyn Observe>,
    redaction: &mut Redaction,
    out: &mut String,
) {
    out.push(open);
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        item.observe(redaction, out);
    }
    out.push(close);
}

impl<T: Observe> Observe for [T] {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        let items = self.iter().map(|item| item as &dyn Observe);
        listed(('[', ']'), items, redaction, out)
    }
}

impl<T: Observe, const N: usize> Observe for [T; N] {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        self.as_slice().observe(redaction, out)
    }
}

impl<T: Observe> Observe for Vec<T> {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        self.as_slice().observe(redaction, out)
    }
}

macro_rules! tuples {
    ($(($($name:ident)*))*) => {
        $(impl<$($name: Observe),*> Observe for ($($name,)*) {
            #[allow(non_snake_case)]
            fn observe(&self, redaction: &mut Redaction, out: &mut String) {
                let ($($name,)*) = self;
                listed(('(', ')'), [$($name as &dyn Observe),*], redaction, out)
            }
        })*
    };
}

tuples!((A) (A B) (A B C) (A B C D) (A B C D E) (A B C D E F));

impl Observe for SocketAddr {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        match self {
            SocketAddr::V4(addr) => addr.observe(redaction, out),
            SocketAddr::V6(addr) => addr.observe(redaction, out),
        }
    }
}

/// A port, on its own: the same symbol that it is in an address.
pub struct Port(pub u16);

impl Observe for Port {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        redaction.port(self.0, out)
    }
}

impl Observe for SocketAddrV4 {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        write!(out, "{}:", self.ip()).unwrap();
        redaction.port(self.port(), out)
    }
}

impl Observe for SocketAddrV6 {
    fn observe(&self, redaction: &mut Redaction, out: &mut String) {
        // The scope tells apart the same address on two links.
        let scope = match self.scope_id() {
            0 => String::new(),
            scope => format!("%{scope}"),
        };
        write!(out, "[{}{scope}]:", self.ip()).unwrap();
        redaction.port(self.port(), out)
    }
}

macro_rules! paths {
    ($($type:ty)*) => {
        $(impl Observe for $type {
            fn observe(&self, redaction: &mut Redaction, out: &mut String) {
                redaction.path(Path::new(self), out)
            }
        })*
    };
}

paths!(Path PathBuf OsStr OsString);

/// Which kinds of readiness are set, by name.
impl Observe for Ready {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        let flags = [
            (self.is_readable(), "READABLE"),
            (self.is_writable(), "WRITABLE"),
            (self.is_read_closed(), "READ_CLOSED"),
            (self.is_write_closed(), "WRITE_CLOSED"),
            (self.is_error(), "ERROR"),
        ];
        let set: Vec<_> = flags.iter().filter(|(set, _)| *set).collect();
        let names: Vec<_> = set.iter().map(|(_, name)| *name).collect();
        match names.is_empty() {
            true => out.push_str("EMPTY"),
            false => out.push_str(&names.join(" | ")),
        }
    }
}

/// Bytes that were read or written: as text when there are few of them,
/// and as their number and a hash of them when there are many.
pub struct Bytes<T>(pub T);

impl<T: AsRef<[u8]>> Observe for Bytes<T> {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        out.push_str(&bytes(self.0.as_ref()))
    }
}

/// Bytes, as a transcript shows them.
pub(crate) fn bytes(bytes: &[u8]) -> String {
    const SHOWN: usize = 64;
    match bytes.len() > SHOWN {
        true => format!("<{} bytes, fnv {:016x}>", bytes.len(), fnv(bytes)),
        false => format!("b\"{}\"", bytes.escape_ascii()),
    }
}

/// The 64-bit FNV-1a hash.
pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    let step = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, step)
}

/// A number that reads best in octal, like the mode of a file.
pub struct Octal(pub u32);

impl Observe for Octal {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        write!(out, "{:o}", self.0).unwrap()
    }
}

/// What a system call came to, as a completion of io_uring carries it: a
/// count, or an error number, negated. The error is written by its name.
pub struct Ret(pub i32);

impl Observe for Ret {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        match self.0 {
            count @ 0.. => write!(out, "{count}").unwrap(),
            errno => write!(out, "-{}", Errno(-errno)).unwrap(),
        }
    }
}

/// A value as its `Debug` writes it. That is the same in both arms for
/// plain data only, so this is for a case to ask for, one value at a time.
pub struct Dbg<T>(pub T);

impl<T: Debug> Observe for Dbg<T> {
    fn observe(&self, _: &mut Redaction, out: &mut String) {
        write!(out, "{:?}", self.0).unwrap()
    }
}

/// An error number, shown by the name it has on every platform rather
/// than by its value, which is one platform's.
struct Errno(i32);

macro_rules! errnos {
    ($($name:ident)*) => {
        const ERRNOS: &[(i32, &str)] = &[$((libc::$name, stringify!($name))),*];
    };
}

errnos!(
    EPERM ENOENT ESRCH EINTR EIO ENXIO E2BIG ENOEXEC EBADF ECHILD EAGAIN ENOMEM EACCES EFAULT
    EBUSY EEXIST EXDEV ENODEV ENOTDIR EISDIR EINVAL ENFILE EMFILE ENOTTY ETXTBSY EFBIG ENOSPC
    ESPIPE EROFS EMLINK EPIPE EDOM ERANGE EDEADLK ENAMETOOLONG ENOLCK ENOSYS ENOTEMPTY ELOOP
    ENOMSG EOVERFLOW ENOTSOCK EDESTADDRREQ EMSGSIZE EPROTOTYPE ENOPROTOOPT EPROTONOSUPPORT
    ESOCKTNOSUPPORT EOPNOTSUPP EAFNOSUPPORT EADDRINUSE EADDRNOTAVAIL ENETDOWN ENETUNREACH
    ENETRESET ECONNABORTED ECONNRESET ENOBUFS EISCONN ENOTCONN ESHUTDOWN ETIMEDOUT ECONNREFUSED
    EHOSTDOWN EHOSTUNREACH EALREADY EINPROGRESS ESTALE EDQUOT ECANCELED ETIME EPROTO ENODATA
    EBADMSG EILSEQ
);

impl std::fmt::Display for Errno {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match ERRNOS.iter().find(|(errno, _)| *errno == self.0) {
            Some((_, name)) => f.write_str(name),
            None => write!(f, "errno {}", self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(value: impl Observe, numbers: Numbers) -> String {
        let mut redaction = Redaction::new(Some("/scratch".into()), numbers);
        let mut out = String::new();
        value.observe(&mut redaction, &mut out);
        out
    }

    fn shown(value: impl Observe) -> String {
        written(value, Numbers::All)
    }

    #[test]
    fn an_error_is_its_kind_and_the_name_of_its_number() {
        let missing = io::Error::from_raw_os_error(libc::ENOENT);
        assert_eq!(shown(Err::<(), _>(missing)), "Err(NotFound/ENOENT)");
        let made = io::Error::new(io::ErrorKind::InvalidInput, "text that is left out");
        assert_eq!(shown(Err::<(), _>(made)), "Err(InvalidInput)");
    }

    #[test]
    fn a_suite_of_kinds_tells_the_number_where_the_kind_says_nothing() {
        let kinds = |errno| written(io::Error::from_raw_os_error(errno), Numbers::Uncategorized);
        assert_eq!(kinds(libc::ECONNREFUSED), "ConnectionRefused");
        assert_eq!(kinds(libc::EDESTADDRREQ), "Uncategorized/EDESTADDRREQ");
    }

    #[test]
    fn a_port_is_numbered_by_when_it_was_first_seen() {
        let addrs: [SocketAddr; 4] = [
            "127.0.0.1:4000".parse().unwrap(),
            "[::1]:5000".parse().unwrap(),
            "127.0.0.1:4000".parse().unwrap(),
            "0.0.0.0:0".parse().unwrap(),
        ];
        let expected = "[127.0.0.1:<p1>, [::1]:<p2>, 127.0.0.1:<p1>, 0.0.0.0:0]";
        assert_eq!(shown(addrs), expected);
        let scoped = SocketAddrV6::new("fe80::1".parse().unwrap(), 0, 0, 2);
        assert_eq!(shown(scoped), "[fe80::1%2]:0");
    }

    #[test]
    fn a_path_loses_the_scratch_directory() {
        assert_eq!(shown(Path::new("/scratch/a/b")), "\"<root>/a/b\"");
        assert_eq!(shown(Path::new("/scratch")), "\"<root>\"");
        assert_eq!(shown(Path::new("/scratched/a")), "\"/scratched/a\"");
        assert_eq!(shown(Path::new("relative")), "\"relative\"");
        let no_text = OsStr::from_bytes(b"/scratch/caf\xe9");
        assert_eq!(shown(no_text), "\"<root>/caf\\xe9\"");
    }

    #[test]
    fn bytes_are_text_until_there_are_many() {
        assert_eq!(shown(Bytes(b"a\n\0\xff")), "b\"a\\n\\x00\\xff\"");
        assert_eq!(shown(Bytes([7; 65])), "<65 bytes, fnv f0f8b3f6bbeb0c86>");
    }

    #[test]
    fn values_nest() {
        let found = Ok::<_, io::Error>(vec!["a", "b"]);
        let value = (Some(3u8), found, Octal(0o644), Ret(-2));
        assert_eq!(shown(value), "(Some(3), Ok([\"a\", \"b\"]), 644, -ENOENT)");
        let polled = [Poll::Ready(Port(0)), Poll::Pending];
        assert_eq!(shown(polled), "[Ready(0), Pending]");
    }
}
