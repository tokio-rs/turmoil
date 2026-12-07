use super::*;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::task::Poll;
use tokio_test::task;

const MIB: usize = 1 << 20;

/// Bytes that tell where in a file they belong: the pattern is as long as
/// a prime, so two blocks whose size is a power of two start alike only
/// when they are a multiple of 251 blocks apart.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// Gives the file at `path` the permission bits of `mode`.
async fn chmod(path: &Path, mode: u32) {
    let permissions = Permissions::from_mode(mode);
    fs::set_permissions(path, permissions).await.unwrap()
}

/// `write` makes the file, with the usual mode and with what it was given
/// in it, and `read` returns that. Each is done when it returns.
async fn write_makes_a_file_and_read_returns_it(t: &mut Transcript) {
    let path = t.path("file");
    t.note("write", fs::write(&path, b"hello").await);
    t.note("read", fs::read(&path).await.map(Bytes));
    t.note("read_to_string", fs::read_to_string(&path).await);
    t.note("what is left", tree(t.root()).await);
}

/// `write` over a file leaves nothing of what it held, whether that was
/// more than is written or less.
async fn write_replaces_what_the_file_held(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"0123456789").await.unwrap();
    t.note("write less", fs::write(&path, b"abc").await);
    t.note("read", fs::read(&path).await.map(Bytes));
    t.note("write more", fs::write(&path, b"abcdefghijklmnop").await);
    t.note("read then", fs::read(&path).await.map(Bytes));
}

/// `write` over a file writes that file, and makes no new one: the file
/// keeps its mode, and its other name reads what was written.
async fn write_keeps_the_file_that_is_there(t: &mut Transcript) {
    let (path, other) = (t.path("file"), t.path("other"));
    fs::write(&path, b"old").await.unwrap();
    chmod(&path, 0o600).await;
    fs::hard_link(&path, &other).await.unwrap();
    let before = fs::metadata(&path).await.unwrap();
    t.note("write", fs::write(&path, b"new").await);
    let after = fs::metadata(&path).await.unwrap();
    t.note("the same file", after.ino() == before.ino());
    t.note("what is left", tree(t.root()).await);
}

/// `write` of no bytes makes an empty file, and empties one that is there.
/// An empty file reads as no bytes, and as an empty string.
async fn a_write_of_nothing_leaves_an_empty_file(t: &mut Transcript) {
    let (new, old) = (t.path("new"), t.path("old"));
    fs::write(&old, b"hello").await.unwrap();
    t.note("write a new file", fs::write(&new, b"").await);
    t.note("write over a file", fs::write(&old, b"").await);
    t.note("read", fs::read(&new).await.map(Bytes));
    t.note("read_to_string", fs::read_to_string(&new).await);
    t.note("what is left", tree(t.root()).await);
}

/// Five mebibytes, which is more than a `File` moves in one call, are
/// written by one `write` and read by one `read`, and so is text of that
/// size by one `read_to_string`.
async fn a_big_file_is_written_and_read_whole(t: &mut Transcript) {
    let path = t.path("file");
    let data = pattern(5 * MIB);
    t.note("write", fs::write(&path, &data).await);
    let read = fs::read(&path).await;
    let same = read.as_ref().is_ok_and(|read| *read == data);
    t.note("read", read.map(Bytes));
    t.note("is what was written", same);
    let text = "héllo, wörld!\n".repeat(5 * MIB / 16);
    t.note("write text", fs::write(&path, &text).await);
    let read = fs::read_to_string(&path).await;
    t.note("read_to_string, in bytes", read.as_ref().map(String::len));
    let same = read.is_ok_and(|read| read == text);
    t.note("is the text that was written", same);
}

/// `read_to_string` returns the text of the file as it is: with its line
/// endings, and with a byte order mark and a NUL where it has them.
async fn read_to_string_returns_the_text_as_it_is(t: &mut Transcript) {
    let path = t.path("file");
    let text = "\u{feff}héllo\r\nwörld\0";
    fs::write(&path, text).await.unwrap();
    let read = fs::read_to_string(&path).await;
    t.note("read_to_string", &read);
    t.note("is what was written", read.is_ok_and(|read| read == text));
    t.note("read", fs::read(&path).await.map(Bytes));
}

/// Bytes that are not UTF-8 make no string, wherever in the file they are:
/// `read_to_string` fails with `InvalidData`, and `read` returns them.
async fn read_to_string_refuses_what_is_not_utf8(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"caf\xe9 au lait").await.unwrap();
    let read = fs::read_to_string(&path).await;
    t.note("a byte that starts no character", read);
    fs::write(&path, b"caf\xc3").await.unwrap();
    t.note("a character cut short", fs::read_to_string(&path).await);
    t.note("read", fs::read(&path).await.map(Bytes));
}

/// The error for bytes that are not UTF-8 is one that `std` keeps ready:
/// it says the same whatever the bytes were.
async fn what_the_error_says_of_text_that_is_not_utf8(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"caf\xe9 au lait").await.unwrap();
    let read = fs::read_to_string(&path).await;
    t.note("read_to_string", read.map_err(|error| error.to_string()));
}

/// `read` and `read_to_string` fail on what is no file, and tell what is
/// there instead: nothing by that name, a file where the path goes on, or a
/// directory, which has no bytes to read.
async fn a_read_of_what_is_no_file(t: &mut Transcript) {
    let (dir, missing) = (t.path("dir"), t.path("missing"));
    fs::create_dir(&dir).await.unwrap();
    fs::write(t.path("file"), b"hello").await.unwrap();
    t.note("read what is missing", fs::read(&missing).await.map(Bytes));
    t.note("read_to_string of it", fs::read_to_string(&missing).await);
    let below = fs::read(t.path("missing/file")).await;
    t.note("read in a missing directory", below.map(Bytes));
    let below = fs::read(t.path("file/below")).await;
    t.note("read below a file", below.map(Bytes));
    let slash = fs::read(t.path("file/")).await;
    t.note("read a file with a slash after it", slash.map(Bytes));
    t.note("read a directory", fs::read(&dir).await.map(Bytes));
    t.note("read_to_string of that", fs::read_to_string(&dir).await);
    t.note("what is left", tree(t.root()).await);
}

/// `write` fails where it can make no file, and leaves things as they were:
/// on a directory, on a name with a slash after it whether or not a file
/// has it, in a directory that is missing, and below a file.
async fn a_write_where_no_file_can_be(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    fs::write(t.path("file"), b"hello").await.unwrap();
    t.note("onto a directory", fs::write(&dir, b"x").await);
    let slash = fs::write(t.path("new/"), b"x").await;
    t.note("to a new name with a slash after it", slash);
    let slash = fs::write(t.path("file/"), b"x").await;
    t.note("onto a file with a slash after it", slash);
    let below = fs::write(t.path("missing/file"), b"x").await;
    t.note("into a missing directory", below);
    t.note("below a file", fs::write(t.path("file/below"), b"x").await);
    t.note("what is left", tree(t.root()).await);
}

/// `copy` makes a file of its own that holds what the source holds, and
/// returns how many bytes that is. It carries no times, so the copy was
/// modified when it was made, and the two are apart from then on.
async fn copy_makes_a_file_of_its_own(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"hello world").await.unwrap();
    settle().await;
    t.note("copy", fs::copy(&from, &to).await);
    let source = fs::metadata(&from).await.unwrap();
    let copy = fs::metadata(&to).await.unwrap();
    t.note("another file", copy.ino() != source.ino());
    let later = copy.modified().unwrap() > source.modified().unwrap();
    t.note("modified later than its source", later);
    fs::write(&from, b"changed").await.unwrap();
    t.note("what is left", tree(t.root()).await);
}

/// The copy has the mode of its source to the bit: one that lets nobody
/// write, and one that the umask would have kept from a new file.
async fn copy_carries_the_mode(t: &mut Transcript) {
    let from = t.path("from");
    fs::write(&from, b"hello").await.unwrap();
    let mut copies = Vec::new();
    for mode in [0o600, 0o444, 0o777] {
        chmod(&from, mode).await;
        let to = t.path(format!("to-{mode:o}"));
        copies.push(fs::copy(&from, to).await);
    }
    t.note("copies", copies);
    t.note("what is left", tree(t.root()).await);
}

/// `copy` onto a file writes that file, and makes no new one: nothing is
/// left of what it held, it takes the mode of the source, and its other
/// name reads the copy.
async fn copy_onto_a_file_writes_that_file(t: &mut Transcript) {
    let (from, to, other) = (t.path("from"), t.path("to"), t.path("other"));
    fs::write(&from, b"new").await.unwrap();
    chmod(&from, 0o600).await;
    fs::write(&to, b"what was there").await.unwrap();
    fs::hard_link(&to, &other).await.unwrap();
    let before = fs::metadata(&to).await.unwrap();
    t.note("copy", fs::copy(&from, &to).await);
    let after = fs::metadata(&to).await.unwrap();
    t.note("the same file", after.ino() == before.ino());
    t.note("what is left", tree(t.root()).await);
}

/// A file copied onto itself ends up empty, and no error says so: `copy`
/// empties its destination before it reads its source. Another name of the
/// file is the file as well.
async fn copy_onto_itself_empties_the_file(t: &mut Transcript) {
    let (file, other) = (t.path("file"), t.path("other"));
    fs::write(&file, b"hello").await.unwrap();
    t.note("copy onto itself", fs::copy(&file, &file).await);
    t.note("the file", fs::read(&file).await.map(Bytes));
    fs::write(&file, b"hello").await.unwrap();
    fs::hard_link(&file, &other).await.unwrap();
    t.note("copy onto its other name", fs::copy(&file, &other).await);
    t.note("the file then", fs::read(&file).await.map(Bytes));
}

/// Only a file is copied, and only onto a file. `std` refuses a directory
/// as the source itself, before it looks at the destination, and the system
/// refuses one as the destination.
async fn copy_takes_no_directory(t: &mut Transcript) {
    let (dir, file) = (t.path("dir"), t.path("file"));
    fs::create_dir(&dir).await.unwrap();
    fs::write(&file, b"hello").await.unwrap();
    t.note("from a directory", fs::copy(&dir, t.path("new")).await);
    t.note("from a directory onto a file", fs::copy(&dir, &file).await);
    t.note("onto a directory", fs::copy(&file, &dir).await);
    t.note("what is left", tree(t.root()).await);
}

/// `copy` opens its source first: with none there it fails and leaves the
/// destination alone. A destination that no directory can hold fails next,
/// and makes nothing.
async fn copy_where_something_is_missing(t: &mut Transcript) {
    let (from, to, missing) = (t.path("from"), t.path("to"), t.path("missing"));
    fs::write(&from, b"hello").await.unwrap();
    fs::write(&to, b"what was there").await.unwrap();
    let copied = fs::copy(&missing, t.path("new")).await;
    t.note("from what is missing", copied);
    let copied = fs::copy(&missing, &to).await;
    t.note("from what is missing onto a file", copied);
    let copied = fs::copy(&from, t.path("missing/to")).await;
    t.note("into a missing directory", copied);
    t.note("below a file", fs::copy(&from, t.path("to/below")).await);
    t.note("what is left", tree(t.root()).await);
}

/// `copy` returns how many bytes it copied: none of an empty file, whose
/// copy is an empty file, and every one of a big file.
async fn copy_returns_how_much_it_copied(t: &mut Transcript) {
    let (empty, big, copy) = (t.path("empty"), t.path("big"), t.path("big-copy"));
    fs::write(&empty, b"").await.unwrap();
    let data = pattern(3 * MIB + 1);
    fs::write(&big, &data).await.unwrap();
    let copied = fs::copy(&empty, t.path("empty-copy")).await;
    t.note("an empty file", copied);
    t.note("a big file", fs::copy(&big, &copy).await);
    let same = fs::read(&copy).await.is_ok_and(|read| read == data);
    t.note("its copy is what was written", same);
    t.note("what is left", tree(t.root()).await);
}

/// A symlink stands for the file it points to. `read` reads that file,
/// `write` and `copy` write it and leave the link a link, and what is
/// copied from a link is the file.
async fn a_symlink_stands_for_its_file(t: &mut Transcript) {
    let (link, other) = (t.path("link"), t.path("other"));
    fs::write(t.path("file"), b"hello").await.unwrap();
    fs::write(&other, b"copied").await.unwrap();
    fs::symlink("file", &link).await.unwrap();
    t.note("read", fs::read(&link).await.map(Bytes));
    t.note("read_to_string", fs::read_to_string(&link).await);
    t.note("write", fs::write(&link, b"written").await);
    t.note("copy from the link", fs::copy(&link, t.path("copy")).await);
    t.note("copy onto the link", fs::copy(&other, &link).await);
    t.note("what is left", tree(t.root()).await);
}

/// A symlink to nothing reads as a file that is missing. `write` and `copy`
/// onto one make the file it points to, and leave the link a link.
async fn a_symlink_to_nothing(t: &mut Transcript) {
    let (first, second) = (t.path("first"), t.path("second"));
    fs::symlink("written", &first).await.unwrap();
    fs::symlink("copied", &second).await.unwrap();
    t.note("read", fs::read(&first).await.map(Bytes));
    t.note("copy from it", fs::copy(&first, t.path("new")).await);
    t.note("write", fs::write(&first, b"hello").await);
    t.note("copy onto another", fs::copy(&first, &second).await);
    t.note("what is left", tree(t.root()).await);
}

/// A file whose mode gives its owner no leave to read is not read: not by
/// `read`, not by `read_to_string`, and not by a `copy` from it, which
/// makes nothing. It is written all the same.
async fn a_file_that_may_not_be_read(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    chmod(&path, 0o200).await;
    t.note("read", fs::read(&path).await.map(Bytes));
    t.note("read_to_string", fs::read_to_string(&path).await);
    t.note("copy from it", fs::copy(&path, t.path("copy")).await);
    t.note("write", fs::write(&path, b"written").await);
    chmod(&path, 0o644).await;
    t.note("what is left", tree(t.root()).await);
}

/// A file whose mode gives its owner no leave to write is not written: not
/// by `write`, and not by a `copy` onto it. It is copied from all the same,
/// and its copy takes no writes either.
async fn a_file_that_may_not_be_written(t: &mut Transcript) {
    let (path, other, copy) = (t.path("file"), t.path("other"), t.path("copy"));
    fs::write(&path, b"hello").await.unwrap();
    fs::write(&other, b"other").await.unwrap();
    chmod(&path, 0o444).await;
    t.note("write", fs::write(&path, b"written").await);
    t.note("copy onto it", fs::copy(&other, &path).await);
    t.note("copy from it", fs::copy(&path, &copy).await);
    t.note("copy onto its copy", fs::copy(&other, &copy).await);
    t.note("what is left", tree(t.root()).await);
}

/// A file loses its set-user-ID bit when it is written, unless root writes
/// it. So a `copy` does not carry the bit, and `write` clears it on the
/// file that it writes.
async fn a_written_file_loses_its_setuid_bit(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"hello").await.unwrap();
    chmod(&from, 0o4755).await;
    t.note("copy", fs::copy(&from, &to).await);
    t.note("the two files", tree(t.root()).await);
    t.note("write", fs::write(&from, b"written").await);
    t.note("the two files then", tree(t.root()).await);
}

/// The thread makes the write, not the call. A write that waits for the
/// thread has made no file yet, and it is made once the thread is free,
/// with nothing waiting for it.
async fn a_write_is_made_by_the_thread(t: &mut Transcript) {
    let path = t.path("file");
    let held = Held::thread();
    let mut write = task::spawn(fs::write(&path, b"hello"));
    t.note("write, polled once", write.poll());
    t.note("the file is there", std_fs::exists(&path));
    drop(write);
    held.release().await;
    let read = fs::read(&path).await;
    t.note("read once the thread is free", read.map(Bytes));
}

/// The thread makes the read as well, when it gets to it: a read that waits
/// for the thread returns what is written to the file meanwhile.
async fn a_read_is_made_by_the_thread(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"before").await.unwrap();
    let held = Held::thread();
    let mut read = task::spawn(fs::read(&path));
    let polled = read.poll();
    t.note("write while the read waits", std_fs::write(&path, b"after"));
    held.release().await;
    let read = match polled {
        Poll::Ready(read) => read,
        Poll::Pending => read.await,
    };
    t.note("read", read.map(Bytes));
}

/// A task that goes on working on files gives way to the others all the
/// same: a call waits for the thread, and Tokio charges one that does not
/// have to wait to the budget of its task. So one poll does not get through
/// a thousand reads.
async fn a_task_that_only_works_on_files_has_to_yield(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let mut reads = task::spawn(async {
        for _ in 0..1000 {
            fs::read(&path).await?;
        }
        io::Result::Ok(())
    });
    let once = reads.poll();
    t.note("a thousand reads, polled once", &once);
    let read = match once {
        Poll::Ready(read) => read,
        Poll::Pending => reads.await,
    };
    t.note("the reads, in the end", read);
}

cases!(
    write_makes_a_file_and_read_returns_it,
    write_replaces_what_the_file_held,
    write_keeps_the_file_that_is_there,
    a_write_of_nothing_leaves_an_empty_file,
    a_big_file_is_written_and_read_whole,
    read_to_string_returns_the_text_as_it_is,
    read_to_string_refuses_what_is_not_utf8,
    what_the_error_says_of_text_that_is_not_utf8,
    a_read_of_what_is_no_file,
    a_write_where_no_file_can_be,
    copy_makes_a_file_of_its_own,
    copy_carries_the_mode,
    copy_onto_a_file_writes_that_file,
    copy_onto_itself_empties_the_file,
    copy_takes_no_directory,
    copy_where_something_is_missing,
    copy_returns_how_much_it_copied,
    a_symlink_stands_for_its_file,
    a_symlink_to_nothing,
    a_file_that_may_not_be_read,
    a_file_that_may_not_be_written,
    a_written_file_loses_its_setuid_bit,
    #[one_thread]
    a_write_is_made_by_the_thread,
    #[one_thread]
    a_read_is_made_by_the_thread,
    a_task_that_only_works_on_files_has_to_yield,
);
