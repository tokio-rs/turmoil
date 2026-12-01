use super::io_uring::squeue::{Entry, Flags};
use super::io_uring::{opcode, types, IoUring};
use super::*;
use std::io::{Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The offset that stands for the position of the file.
const AT_POSITION: u64 = u64::MAX;

/// An fsync of what `file` has open.
fn fsync(file: &impl AsRawFd) -> Entry {
    opcode::Fsync::new(types::Fd(file.as_raw_fd())).build()
}

/// A write of `bytes` through `file`, at `offset`.
fn write(file: &impl AsRawFd, bytes: &'static [u8], offset: u64) -> Entry {
    let fd = types::Fd(file.as_raw_fd());
    let write = opcode::Write::new(fd, bytes.as_ptr(), bytes.len() as u32);
    write.offset(offset).build()
}

/// A read of the first bytes of `file`, into `buf`.
fn read(file: &impl AsRawFd, buf: &mut [u8; 8]) -> Entry {
    let fd = types::Fd(file.as_raw_fd());
    opcode::Read::new(fd, buf.as_mut_ptr(), 8).offset(0).build()
}

/// Puts `entry` on the submission queue of `ring`.
fn push(ring: &mut IoUring, entry: &Entry) {
    // SAFETY: the entries of these cases have no buffer, or a static one.
    unsafe { ring.submission().push(entry).unwrap() }
}

/// Submits `entries` together, and waits for what each comes to.
async fn together<const N: usize>(ring: &mut IoUring, entries: [Entry; N]) -> Vec<Ret> {
    let tagged = (1..).zip(entries).map(|(tag, entry)| entry.user_data(tag));
    results(ring, &tagged.collect::<Vec<_>>()).await
}

/// Submits `entry` alone, and waits for what it comes to.
async fn alone(ring: &mut IoUring, entry: Entry) -> Ret {
    together(ring, [entry]).await.remove(0)
}

/// A file that holds `hello`, open to read and to write.
fn hello(path: &Path) -> std_fs::File {
    std_fs::write(path, b"hello").unwrap();
    let mut options = std_fs::OpenOptions::new();
    options.read(true).write(true).open(path).unwrap()
}

/// The names in `dir`, in order: a directory lists them in an order of
/// its own.
fn names(dir: &Path) -> Vec<String> {
    let entries = std_fs::read_dir(dir).unwrap();
    let name = |entry: std_fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
    let mut names: Vec<_> = entries.map(|entry| name(entry.unwrap())).collect();
    names.sort();
    names
}

/// An fsync completes with 0. Its completion carries the user_data of
/// the entry, and no flags.
async fn an_fsync_completes_with_zero(t: &mut Transcript) {
    let file = hello(&t.path("file"));
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &fsync(&file).user_data(7));
    t.note("submit", ring.submit());
    let completion = reap(&mut ring, 1).await.remove(0);
    t.note("user_data", completion.user_data());
    t.note("result", Ret(completion.result()));
    t.note("flags", completion.flags());
}

/// Fsync asks for no access to write: a descriptor that is open to read,
/// which a write fails on, syncs the file.
async fn an_fsync_through_a_descriptor_open_to_read(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"hello").unwrap();
    let file = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("write", alone(&mut ring, write(&file, b"HELLO", 0)).await);
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// Nor does fsync ask for access to read: a descriptor that is open to
/// write, which a read fails on, syncs what it wrote.
async fn an_fsync_through_a_descriptor_open_to_write(t: &mut Transcript) {
    let path = t.path("file");
    let file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 8];
    t.note("read", alone(&mut ring, read(&file, &mut buf)).await);
    t.note("write", alone(&mut ring, write(&file, b"hello", 0)).await);
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A directory opens to read, and an fsync of it completes with 0. What
/// is in it stays as it was.
async fn an_fsync_of_a_directory(t: &mut Transcript) {
    let dir = t.path("dir");
    std_fs::create_dir(&dir).unwrap();
    std_fs::write(dir.join("file"), b"hello").unwrap();
    let opened = std_fs::File::open(&dir).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&opened)).await);
    t.note("the names in it", names(&dir));
    t.note("the file in it", std_fs::read(dir.join("file")).map(Bytes));
}

/// A directory that was removed lives on behind its descriptor, and an
/// fsync of it completes with 0. The name stays gone.
async fn an_fsync_of_a_directory_that_was_removed(t: &mut Transcript) {
    let dir = t.path("dir");
    std_fs::create_dir(&dir).unwrap();
    let opened = std_fs::File::open(&dir).unwrap();
    std_fs::remove_dir(&dir).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&opened)).await);
    t.note("the names beside it", names(t.root()));
}

/// A file that was removed lives on behind its descriptor too: an fsync
/// of it completes with 0, and it still reads. The name stays gone.
async fn an_fsync_of_a_file_that_was_removed(t: &mut Transcript) {
    let path = t.path("file");
    let file = hello(&path);
    std_fs::remove_file(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    let meta = std_fs::metadata(&path);
    t.note("the length by its name", meta.map(|meta| meta.len()));
    let mut buf = [0; 8];
    t.note("read", alone(&mut ring, read(&file, &mut buf)).await);
    t.note("what was read", Bytes(&buf[..5]));
}

/// A clone of a descriptor is the same open file: an fsync through it
/// completes with 0, also once the one it was cloned from is closed.
async fn an_fsync_through_a_clone_of_the_descriptor(t: &mut Transcript) {
    let file = hello(&t.path("file"));
    let clone = file.try_clone().unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&clone)).await);
    drop(file);
    let again = alone(&mut ring, fsync(&clone)).await;
    t.note("fsync once the other is closed", again);
}

/// A number that no descriptor has fails the fsync with EBADF. The ring
/// takes the entry all the same: it is the completion that fails.
async fn an_fsync_of_a_descriptor_that_is_not_open(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let none = opcode::Fsync::new(types::Fd(-1)).build();
    push(&mut ring, &none.user_data(1));
    t.note("submit", ring.submit());
    let completion = reap(&mut ring, 1).await.remove(0);
    t.note("fsync of -1", Ret(completion.result()));
    let largest = opcode::Fsync::new(types::Fd(i32::MAX)).build();
    t.note("fsync of i32::MAX", alone(&mut ring, largest).await);
}

/// An entry holds the number of a descriptor, which the ring looks up
/// when it takes the entry: one that was closed by then fails with EBADF.
async fn an_fsync_of_a_descriptor_closed_before_the_submit(t: &mut Transcript) {
    // The ring comes first: opened later, it would get the number that
    // the close frees.
    let mut ring = IoUring::new(4).unwrap();
    let file = std_fs::File::create(t.path("file")).unwrap();
    push(&mut ring, &fsync(&file).user_data(1));
    drop(file);
    t.note("submit", ring.submit());
    let completion = reap(&mut ring, 1).await.remove(0);
    t.note("fsync", Ret(completion.result()));
}

/// From the submit on the ring has the file, not the number: closing the
/// descriptor before the completion is reaped does not fail the fsync.
async fn an_fsync_of_a_descriptor_closed_after_the_submit(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let file = std_fs::File::create(t.path("file")).unwrap();
    push(&mut ring, &fsync(&file).user_data(1));
    // The close follows the submit at once, with no call in between: the
    // kernel runs an fsync on a thread of its own, and one that looked the
    // number up there would find the descriptor closed.
    let submitted = ring.submit();
    drop(file);
    t.note("submit", submitted);
    let completion = reap(&mut ring, 1).await.remove(0);
    t.note("fsync", Ret(completion.result()));
}

/// An fsync that is done stays done: closing its descriptor before the
/// completion is reaped changes nothing about what it came to.
async fn an_fsync_of_a_descriptor_closed_once_it_is_done(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let file = std_fs::File::create(t.path("file")).unwrap();
    push(&mut ring, &fsync(&file).user_data(1));
    t.note("submit and wait for it", ring.submit_and_wait(1));
    drop(file);
    let completion = reap(&mut ring, 1).await.remove(0);
    t.note("fsync", Ret(completion.result()));
}

/// A descriptor that is closed leaves its number to the next one opened.
/// An entry holds the number alone: an fsync made for one goes to the next.
async fn an_fsync_of_a_number_that_was_closed_and_opened_again(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let first = std_fs::File::create(t.path("first")).unwrap();
    let (number, entry) = (first.as_raw_fd(), fsync(&first));
    drop(first);
    let second = std_fs::File::create(t.path("second")).unwrap();
    t.note("the second has the number", second.as_raw_fd() == number);
    t.note("fsync", alone(&mut ring, entry).await);
}

/// A descriptor opened with O_PATH names a file without opening it, and
/// an fsync through it fails with EBADF.
async fn an_fsync_through_a_descriptor_opened_as_a_path(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"hello").unwrap();
    let mut options = std_fs::OpenOptions::new();
    let named = options.read(true).custom_flags(libc::O_PATH).open(&path);
    let named = named.unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&named)).await);
}

/// The ring is a descriptor too, and not one of a file: an fsync of it
/// fails with EINVAL, as fsync(2) does on what cannot be synced.
async fn an_fsync_of_the_ring_itself(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let itself = fsync(&ring);
    t.note("fsync", alone(&mut ring, itself).await);
}

/// A write is in the file once its completion is reaped. The fsync after
/// it completes with 0, and changes nothing that can be read.
async fn a_write_then_an_fsync(t: &mut Transcript) {
    let path = t.path("file");
    let file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("write", alone(&mut ring, write(&file, b"hello", 0)).await);
    t.note("the file after the write", std_fs::read(&path).map(Bytes));
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    t.note("the file after the fsync", std_fs::read(&path).map(Bytes));
    let meta = std_fs::metadata(&path);
    t.note("its length", meta.map(|meta| meta.len()));
}

/// A write and an fsync in one submission both complete, whichever the
/// ring starts first, and the file has the bytes once both are reaped.
async fn a_write_and_an_fsync_in_one_submission(t: &mut Transcript) {
    let path = t.path("file");
    let file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let entries = [write(&file, b"hello", 0), fsync(&file)];
    t.note("write and fsync", together(&mut ring, entries).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// Completions leave the ring in the order they were posted: what was
/// done before the next entry was submitted is reaped before it.
async fn writes_and_a_later_fsync_are_reaped_in_order(t: &mut Transcript) {
    let file = std_fs::File::create(t.path("file")).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let (hello, world) = (write(&file, b"hello", 0), write(&file, b"world", 5));
    for (tag, entry) in (1..).zip([hello, world, fsync(&file)]) {
        push(&mut ring, &entry.user_data(tag));
        // A ring of the kernel waits here until the entry is done. A
        // simulated one waits in no call, and has it done after the settle.
        ring.submit_and_wait(tag as usize).unwrap();
        settle().await;
    }
    let reaped = reap(&mut ring, 3).await;
    let order: Vec<_> = reaped.iter().map(|done| done.user_data()).collect();
    t.note("the completions, in order", order);
}

/// A write linked to an fsync is how one submission has them in order:
/// the fsync starts once the write is done, and both complete.
async fn a_write_linked_to_an_fsync(t: &mut Transcript) {
    let path = t.path("file");
    let file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let linked = write(&file, b"hello", 0).flags(Flags::IO_LINK);
    let chain = together(&mut ring, [linked, fsync(&file)]).await;
    t.note("write and fsync", chain);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// An fsync linked to a write that fails does not run: it is cancelled,
/// so nothing claims to have synced what was never written.
async fn an_fsync_linked_to_a_write_that_fails(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"hello").unwrap();
    let file = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let linked = write(&file, b"HELLO", 0).flags(Flags::IO_LINK);
    let chain = together(&mut ring, [linked, fsync(&file)]).await;
    t.note("write and fsync", chain);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// An fsync flagged to drain the ring starts once everything submitted
/// before it has completed, and completes with 0 itself.
async fn an_fsync_that_drains_the_ring(t: &mut Transcript) {
    let path = t.path("file");
    let file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let (hello, world) = (write(&file, b"hello", 0), write(&file, b"world", 5));
    let drain = fsync(&file).flags(Flags::IO_DRAIN);
    let drained = together(&mut ring, [hello, world, drain]).await;
    t.note("two writes and the fsync", drained);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// One submission takes fsyncs of several descriptors, and the one that
/// fails does so alone.
async fn fsyncs_of_several_descriptors_in_one_submission(t: &mut Transcript) {
    let path = t.path("file");
    let file = hello(&path);
    let reader = std_fs::File::open(&path).unwrap();
    let dir = std_fs::File::open(t.root()).unwrap();
    let none = opcode::Fsync::new(types::Fd(-1)).build();
    let mut ring = IoUring::new(4).unwrap();
    let entries = [fsync(&file), fsync(&reader), fsync(&dir), none];
    let synced = together(&mut ring, entries).await;
    t.note("a file, a reader of it, a directory, none", synced);
}

/// An fsync leaves the position of the file where the write before it
/// left it: the next write at the position goes on from there.
async fn an_fsync_leaves_the_position_alone(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = std_fs::File::create(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let hello = write(&file, b"hello", AT_POSITION);
    t.note("write at the position", alone(&mut ring, hello).await);
    t.note("the position", file.stream_position());
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    t.note("the position after the fsync", file.stream_position());
    let world = write(&file, b", world", AT_POSITION);
    t.note("the next write there", alone(&mut ring, world).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// An fsync is no change to the file: its length and the time it was
/// modified are what they were.
async fn an_fsync_is_no_change_to_the_file(t: &mut Transcript) {
    let path = t.path("file");
    let file = hello(&path);
    let before = std_fs::metadata(&path).unwrap();
    settle().await;
    let mut ring = IoUring::new(4).unwrap();
    t.note("fsync", alone(&mut ring, fsync(&file)).await);
    let after = std_fs::metadata(&path).unwrap();
    t.note("the length", after.len());
    let modified = after.modified().unwrap() == before.modified().unwrap();
    t.note("modified when it was", modified);
}

/// A file is replaced for good by a new one that is synced and renamed
/// over it, and a sync of the directory: both fsyncs complete with 0.
async fn a_file_is_replaced_and_synced(t: &mut Transcript) {
    let (old, new) = (t.path("file"), t.path("file.new"));
    std_fs::write(&old, b"old").unwrap();
    let mut file = std_fs::File::create(&new).unwrap();
    file.write_all(b"new").unwrap();
    let dir = std_fs::File::open(t.root()).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let synced = alone(&mut ring, fsync(&file)).await;
    t.note("fsync of the new file", synced);
    t.note("rename", std_fs::rename(&new, &old));
    let synced = alone(&mut ring, fsync(&dir)).await;
    t.note("fsync of the directory", synced);
    t.note("the names", names(t.root()));
    t.note("the file", std_fs::read(&old).map(Bytes));
}

cases!(
    an_fsync_completes_with_zero,
    an_fsync_through_a_descriptor_open_to_read,
    an_fsync_through_a_descriptor_open_to_write,
    an_fsync_of_a_directory,
    an_fsync_of_a_directory_that_was_removed,
    an_fsync_of_a_file_that_was_removed,
    an_fsync_through_a_clone_of_the_descriptor,
    an_fsync_of_a_descriptor_that_is_not_open,
    an_fsync_of_a_descriptor_closed_before_the_submit,
    an_fsync_of_a_descriptor_closed_after_the_submit,
    an_fsync_of_a_descriptor_closed_once_it_is_done,
    an_fsync_of_a_number_that_was_closed_and_opened_again,
    an_fsync_through_a_descriptor_opened_as_a_path,
    an_fsync_of_the_ring_itself,
    a_write_then_an_fsync,
    a_write_and_an_fsync_in_one_submission,
    writes_and_a_later_fsync_are_reaped_in_order,
    a_write_linked_to_an_fsync,
    an_fsync_linked_to_a_write_that_fails,
    an_fsync_that_drains_the_ring,
    fsyncs_of_several_descriptors_in_one_submission,
    an_fsync_leaves_the_position_alone,
    an_fsync_is_no_change_to_the_file,
    a_file_is_replaced_and_synced,
);
