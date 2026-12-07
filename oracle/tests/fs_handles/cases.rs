use super::*;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// A file that holds the ten digits.
async fn digits(t: &Transcript) -> PathBuf {
    let path = t.path("file");
    fs::write(&path, b"0123456789").await.unwrap();
    path
}

/// A directory that holds a file with the ten digits. Returns both paths.
async fn dir_with_digits(t: &Transcript) -> (PathBuf, PathBuf) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    let path = dir.join("file");
    fs::write(&path, b"0123456789").await.unwrap();
    (dir, path)
}

/// Opens the file at `path` to read and to write.
async fn open_both(path: &Path) -> fs::File {
    let mut options = fs::File::options();
    options.read(true).write(true).open(path).await.unwrap()
}

/// What `file` holds from its cursor to its end.
async fn rest(file: &mut fs::File) -> io::Result<Bytes<Vec<u8>>> {
    let mut rest = Vec::new();
    file.read_to_end(&mut rest).await?;
    Ok(Bytes(rest))
}

/// What `file` holds from its start to its end.
async fn whole(file: &mut fs::File) -> io::Result<Bytes<Vec<u8>>> {
    file.rewind().await?;
    rest(file).await
}

/// How many names the file behind `file` has.
async fn links(file: &fs::File) -> io::Result<u64> {
    Ok(file.metadata().await?.nlink())
}

/// How long the file behind `file` is.
async fn len(file: &fs::File) -> io::Result<u64> {
    Ok(file.metadata().await?.len())
}

/// The type and the mode of the file behind `file`.
async fn mode(file: &fs::File) -> io::Result<Octal> {
    Ok(Octal(file.metadata().await?.mode()))
}

/// Sets the mode of whatever is at `path`.
async fn chmod(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode)).await
}

/// When the file of `meta` was last changed in any way, and when its bytes
/// were.
fn stamps(meta: &Metadata) -> [(i64, i64); 2] {
    let changed = (meta.ctime(), meta.ctime_nsec());
    [changed, (meta.mtime(), meta.mtime_nsec())]
}

/// A file whose name is removed is still there for the handle that has it
/// open, and in no directory: the one it was in can go. The handle reads
/// what the file held, and what it writes is there to read.
async fn a_removed_file_reads_and_writes(t: &mut Transcript) {
    let (dir, path) = dir_with_digits(t).await;
    let mut file = open_both(&path).await;
    t.note("remove", fs::remove_file(&path).await);
    t.note("the path is there", fs::try_exists(&path).await);
    t.note("remove its directory", fs::remove_dir(&dir).await);
    let mut buf = [0; 4];
    let read = file.read_exact(&mut buf).await;
    t.note("read", read.map(|_| Bytes(buf)));
    t.note("write", file.write_all(b"XY").await);
    t.note("flush", file.flush().await);
    t.note("the file", whole(&mut file).await);
    t.note("what is left", tree(t.root()).await);
}

/// The handle of a removed file tells of the file it was, with no links.
/// Losing its name changed the file, and not what it holds.
async fn a_removed_file_has_no_links(t: &mut Transcript) {
    let path = digits(t).await;
    let file = fs::File::open(&path).await.unwrap();
    let before = file.metadata().await.unwrap();
    t.note("links", before.nlink());
    settle().await;
    t.note("remove", fs::remove_file(&path).await);
    let after = file.metadata().await.unwrap();
    t.note("links once removed", after.nlink());
    t.note("is a file", after.is_file());
    t.note("length", after.len());
    t.note("mode", Octal(after.mode()));
    let ([changed, modified], [was_changed, was_modified]) = (stamps(&after), stamps(&before));
    t.note("changed later", changed > was_changed);
    t.note("modified later", modified > was_modified);
    t.note("by the path", fs::metadata(&path).await.map(drop));
}

/// A handle counts the names of its file as they come and go: a hard link
/// is one more, and a name that is removed or taken by a rename is one
/// less, down to none.
async fn a_handle_counts_the_names_of_its_file(t: &mut Transcript) {
    let (path, other) = (digits(t).await, t.path("other"));
    fs::write(t.path("third"), b"third").await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("links", links(&file).await);
    t.note("hard_link", fs::hard_link(&path, &other).await);
    t.note("links with two names", links(&file).await);
    let renamed = fs::rename(t.path("third"), &path).await;
    t.note("rename over the first name", renamed);
    t.note("links with one name", links(&file).await);
    t.note("by the other name", fs::read(&other).await.map(Bytes));
    t.note("remove the other name", fs::remove_file(&other).await);
    t.note("links with no name", links(&file).await);
    t.note("read", rest(&mut file).await);
}

/// A removed file takes what any open file takes: a new length, a sync,
/// another mode, and a clone of its handle, which keeps it open alone.
async fn a_removed_file_takes_what_an_open_file_takes(t: &mut Transcript) {
    let path = digits(t).await;
    let file = open_both(&path).await;
    fs::remove_file(&path).await.unwrap();
    t.note("set_len", file.set_len(4).await);
    t.note("sync_all", file.sync_all().await);
    t.note("sync_data", file.sync_data().await);
    let set = file.set_permissions(Permissions::from_mode(0o600)).await;
    t.note("set_permissions", set);
    let cloned = file.try_clone().await;
    t.note("try_clone", cloned.as_ref().map(|_| ()));
    drop(file);
    let mut clone = cloned.unwrap();
    t.note("mode, by the clone", mode(&clone).await);
    t.note("read through the clone", rest(&mut clone).await);
}

/// A name that is used again after its file was removed names another
/// file. The handle keeps the file it opened, and neither file gets what
/// the other is given.
async fn a_name_used_again_names_another_file(t: &mut Transcript) {
    let path = digits(t).await;
    let mut old = open_both(&path).await;
    fs::remove_file(&path).await.unwrap();
    let made = fs::File::create_new(&path).await;
    t.note("create_new", made.as_ref().map(|_| ()));
    let mut new = made.unwrap();
    new.write_all(b"new").await.unwrap();
    new.flush().await.unwrap();
    let (was, is) = (old.metadata().await.unwrap(), new.metadata().await.unwrap());
    t.note("one file", was.ino() == is.ino());
    t.note("write through the old handle", old.write_all(b"old").await);
    t.note("flush", old.flush().await);
    t.note("the old file", whole(&mut old).await);
    t.note("links of the old file", links(&old).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir_all` removes a directory that is open, with an open file in
/// it. Both are left to their handles with no name, and the file reads as
/// before.
async fn remove_dir_all_leaves_what_is_open_to_its_handles(t: &mut Transcript) {
    let (dir, path) = dir_with_digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let handle = fs::File::open(&dir).await.unwrap();
    t.note("remove_dir_all", fs::remove_dir_all(&dir).await);
    t.note("links of the file", links(&file).await);
    t.note("links of the directory", links(&handle).await);
    t.note("read", rest(&mut file).await);
    t.note("what is left", tree(t.root()).await);
}

/// A handle is on the file, not on its name: after a rename it writes to
/// the file that goes by the new name, and nothing goes by the old one.
async fn a_handle_follows_its_file_to_a_new_name(t: &mut Transcript) {
    let (path, to) = (digits(t).await, t.path("renamed"));
    let mut file = open_both(&path).await;
    let before = file.metadata().await.unwrap();
    t.note("rename", fs::rename(&path, &to).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    let after = fs::metadata(&to).await.unwrap();
    t.note("one file", before.ino() == after.ino());
    t.note("links", links(&file).await);
    t.note("by the old name", fs::read(&path).await.map(Bytes));
    t.note("what is left", tree(t.root()).await);
}

/// The way to replace a file for good: sync another, rename it over the
/// first and sync the directory. A handle on the first is left with a file
/// of no name, and what it writes does not reach the one that has the name.
async fn a_file_replaced_by_a_rename_is_left_to_its_handle(t: &mut Transcript) {
    let (dir, path) = dir_with_digits(t).await;
    let mut file = open_both(&path).await;
    let handle = fs::File::open(&dir).await.unwrap();
    // What the rename replaces is on the disk, name and all.
    file.sync_all().await.unwrap();
    handle.sync_all().await.unwrap();
    let mut new = fs::File::create(dir.join("new")).await.unwrap();
    new.write_all(b"new").await.unwrap();
    t.note("sync the new file", new.sync_all().await);
    let renamed = fs::rename(dir.join("new"), &path).await;
    t.note("rename it over the open file", renamed);
    t.note("sync the directory", handle.sync_all().await);
    t.note("links", links(&file).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("through the handle", whole(&mut file).await);
    t.note("what is left", tree(t.root()).await);
}

/// Renaming the directory of an open file changes nothing for the handle:
/// what it writes is in the file, wherever the file is found now.
async fn a_handle_follows_its_file_as_its_directory_moves(t: &mut Transcript) {
    let (dir, path) = dir_with_digits(t).await;
    let mut file = open_both(&path).await;
    let renamed = fs::rename(&dir, t.path("moved")).await;
    t.note("rename the directory", renamed);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("links", links(&file).await);
    t.note("by the old path", fs::read(&path).await.map(Bytes));
    t.note("what is left", tree(t.root()).await);
}

/// A handle that was opened through a symlink is on the file that the link
/// led to then. Removing the link, or making it lead elsewhere, changes
/// nothing for the handle.
async fn a_handle_opened_through_a_symlink_holds_the_file(t: &mut Transcript) {
    let (path, link) = (digits(t).await, t.path("link"));
    fs::write(t.path("other"), b"other").await.unwrap();
    fs::symlink("file", &link).await.unwrap();
    let mut file = open_both(&link).await;
    let meta = file.metadata().await.unwrap();
    t.note("is a symlink", meta.is_symlink());
    t.note("remove the link", fs::remove_file(&link).await);
    t.note("link to another file", fs::symlink("other", &link).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    let found = fs::metadata(&path).await.unwrap();
    t.note("one file", meta.ino() == found.ino());
    t.note("what is left", tree(t.root()).await);
}

/// Two handles on one file share the file and nothing else: each reads
/// what the other wrote, once that is flushed, at a cursor of its own.
async fn two_handles_see_what_the_other_wrote(t: &mut Transcript) {
    let path = t.path("file");
    let mut first = fs::File::create_new(&path).await.unwrap();
    let mut second = open_both(&path).await;
    t.note("the first writes", first.write_all(b"hello").await);
    t.note("the first flushes", first.flush().await);
    t.note("the length, by the second", len(&second).await);
    t.note("the second reads", rest(&mut second).await);
    t.note("the second writes", second.write_all(b", world").await);
    t.note("the second flushes", second.flush().await);
    t.note("the length, by the first", len(&first).await);
    t.note("the first reads", rest(&mut first).await);
}

/// Cutting a file short under its readers moves no cursor. A reader that
/// was past the new end reads nothing there, and one that was before it
/// reads up to it.
async fn a_file_cut_short_under_its_readers(t: &mut Transcript) {
    let path = digits(t).await;
    let mut ahead = fs::File::open(&path).await.unwrap();
    let mut behind = fs::File::open(&path).await.unwrap();
    let writer = fs::File::options().write(true).open(&path).await.unwrap();
    ahead.read_exact(&mut [0; 8]).await.unwrap();
    behind.read_exact(&mut [0; 2]).await.unwrap();
    t.note("set_len", writer.set_len(6).await);
    t.note("the length, by a reader", len(&ahead).await);
    t.note("read past the new end", rest(&mut ahead).await);
    t.note("the cursor there", ahead.stream_position().await);
    t.note("read before the new end", rest(&mut behind).await);
    t.note("the cursor then", behind.stream_position().await);
}

/// Truncating a file by its path empties it under a handle that wrote it.
/// The handle's cursor stays, so its next write leaves a hole before it.
async fn a_file_truncated_under_a_writer(t: &mut Transcript) {
    let path = t.path("file");
    let mut writer = fs::File::create(&path).await.unwrap();
    writer.write_all(b"0123456789").await.unwrap();
    writer.flush().await.unwrap();
    t.note("create again", fs::File::create(&path).await.map(drop));
    t.note("the length, by the writer", len(&writer).await);
    t.note("the cursor", writer.stream_position().await);
    t.note("write", writer.write_all(b"Z").await);
    t.note("flush", writer.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `fs::write` over an open file empties and fills the file in place. It
/// is the file that the handle has, which reads the new bytes from where
/// its cursor was.
async fn a_file_written_anew_under_a_reader(t: &mut Transcript) {
    let path = digits(t).await;
    let mut reader = fs::File::open(&path).await.unwrap();
    let before = reader.metadata().await.unwrap();
    reader.read_exact(&mut [0; 4]).await.unwrap();
    t.note("write the file anew", fs::write(&path, b"abcdefgh").await);
    let after = fs::metadata(&path).await.unwrap();
    t.note("one file", before.ino() == after.ino());
    t.note("read on", rest(&mut reader).await);
    t.note("links", links(&reader).await);
}

/// A directory opens to read, and in no way that could write to it or
/// make a file of it.
async fn a_directory_opens_only_to_read(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    t.note("open", fs::File::open(&dir).await.map(drop));
    let mut options = fs::File::options();
    t.note("to write", options.write(true).open(&dir).await.map(drop));
    let both = options.read(true).open(&dir).await;
    t.note("to read and write", both.map(drop));
    let mut options = fs::File::options();
    t.note("to append", options.append(true).open(&dir).await.map(drop));
    t.note("create", fs::File::create(&dir).await.map(drop));
    t.note("create_new", fs::File::create_new(&dir).await.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// A directory has no bytes: every way of reading its handle fails with
/// what it is, and it takes no length.
async fn a_directory_handle_has_no_bytes(t: &mut Transcript) {
    let (dir, _) = dir_with_digits(t).await;
    let mut handle = fs::File::open(&dir).await.unwrap();
    t.note("read", handle.read(&mut [0; 4]).await);
    t.note("read_exact", handle.read_exact(&mut [0; 4]).await);
    t.note("read_to_end", handle.read_to_end(&mut Vec::new()).await);
    let mut text = String::new();
    t.note("read_to_string", handle.read_to_string(&mut text).await);
    t.note("set_len", handle.set_len(0).await);
}

/// A directory is synced through its handle, as a file is.
async fn a_directory_handle_syncs(t: &mut Transcript) {
    let (dir, _) = dir_with_digits(t).await;
    let handle = fs::File::open(&dir).await.unwrap();
    t.note("sync_all", handle.sync_all().await);
    t.note("sync_data", handle.sync_data().await);
    fs::write(dir.join("more"), b"more").await.unwrap();
    t.note("sync_all with a new entry", handle.sync_all().await);
}

/// A directory handle tells of the directory and sets its mode, by
/// whatever name the directory goes after a rename.
async fn a_directory_handle_tells_of_the_directory(t: &mut Transcript) {
    let (dir, to) = (t.path("dir"), t.path("moved"));
    fs::create_dir(&dir).await.unwrap();
    let handle = fs::File::open(&dir).await.unwrap();
    let meta = handle.metadata().await.unwrap();
    t.note("is a directory", meta.is_dir());
    t.note("is a file", meta.is_file());
    t.note("mode", Octal(meta.mode()));
    t.note("rename", fs::rename(&dir, &to).await);
    let found = fs::metadata(&to).await.unwrap();
    t.note("one directory", meta.ino() == found.ino());
    let set = handle.set_permissions(Permissions::from_mode(0o700)).await;
    t.note("set_permissions", set);
    t.note("mode then", mode(&handle).await);
    t.note("what is left", tree(t.root()).await);
}

/// A directory handle is open to read, so it takes no write. As with a
/// file that is open to read, the write succeeds and the flush tells.
async fn a_write_to_a_directory_handle(t: &mut Transcript) {
    let (dir, _) = dir_with_digits(t).await;
    let mut handle = fs::File::open(&dir).await.unwrap();
    t.note("write", handle.write(b"ab").await);
    t.note("flush", handle.flush().await);
    t.note("flush again", handle.flush().await);
    t.note("what is left", tree(t.root()).await);
}

/// A directory that is removed while a handle has it open is still a
/// directory to the handle, with no links. Its path leads nowhere, so
/// nothing is made below it, and its name makes another directory.
async fn a_removed_directory_is_left_to_its_handle(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    let mut handle = fs::File::open(&dir).await.unwrap();
    t.note("remove_dir", fs::remove_dir(&dir).await);
    let meta = handle.metadata().await.unwrap();
    t.note("is a directory", meta.is_dir());
    t.note("links", meta.nlink());
    t.note("sync_all", handle.sync_all().await);
    t.note("read", handle.read(&mut [0; 4]).await);
    t.note("a file in it", fs::write(dir.join("file"), b"").await);
    t.note("make the directory again", fs::create_dir(&dir).await);
    let again = fs::metadata(&dir).await.unwrap();
    t.note("one directory", meta.ino() == again.ino());
    t.note("what is left", tree(t.root()).await);
}

/// What a handle may do is settled when it is opened. A mode that forbids
/// everything, set afterwards, takes nothing from the handle.
async fn a_handle_keeps_the_access_it_was_opened_with(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("set_permissions", chmod(&path, 0).await);
    t.note("mode, by the handle", mode(&file).await);
    let mut buf = [0; 4];
    let read = file.read_exact(&mut buf).await;
    t.note("read", read.map(|_| Bytes(buf)));
    t.note("write", file.write_all(b"XY").await);
    t.note("flush", file.flush().await);
    t.note("the file", whole(&mut file).await);
}

/// The mode counts when a file is opened. Made read-only, the file opens
/// to read and no more to write, and with no mode at all it does not open.
/// The handle from before reads on.
async fn a_new_open_goes_by_the_mode_as_it_is_now(t: &mut Transcript) {
    let path = digits(t).await;
    let mut held = open_both(&path).await;
    let mut options = fs::File::options();
    options.write(true);
    chmod(&path, 0o444).await.unwrap();
    t.note("read-only, to read", fs::File::open(&path).await.map(drop));
    t.note("read-only, to write", options.open(&path).await.map(drop));
    chmod(&path, 0).await.unwrap();
    t.note("no mode, to read", fs::File::open(&path).await.map(drop));
    t.note("no mode, to write", options.open(&path).await.map(drop));
    t.note("the handle from before", rest(&mut held).await);
}

/// The mode of a file is set through any handle on it, one that is open to
/// read included, and is its mode by every way of asking.
async fn a_mode_set_through_a_handle_open_to_read(t: &mut Transcript) {
    let path = digits(t).await;
    let file = fs::File::open(&path).await.unwrap();
    let other = fs::File::open(&path).await.unwrap();
    let mut permissions = file.metadata().await.unwrap().permissions();
    permissions.set_readonly(true);
    t.note("set_permissions", file.set_permissions(permissions).await);
    t.note("mode, by the handle", mode(&file).await);
    t.note("by another handle", mode(&other).await);
    let meta = fs::metadata(&path).await.unwrap();
    t.note("by the path", Octal(meta.mode()));
    t.note("readonly", meta.permissions().readonly());
}

/// A handle needs no way to its file. With the directory closed to
/// everyone the handle reads and writes, while the path is denied.
async fn a_handle_outlives_the_way_to_its_file(t: &mut Transcript) {
    let (dir, path) = dir_with_digits(t).await;
    let mut file = open_both(&path).await;
    t.note("close the directory", chmod(&dir, 0).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("through the handle", whole(&mut file).await);
    t.note("by the path", fs::read(&path).await.map(Bytes));
    t.note("open the directory", chmod(&dir, 0o755).await);
    t.note("by the path then", fs::read(&path).await.map(Bytes));
}

/// A file loses its set-user-ID bit when one who is not root changes what
/// it holds: by a write, and by a new length, even the one it had. A read
/// leaves the bit.
async fn a_write_clears_the_setuid_bit(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("set_permissions", chmod(&path, 0o4755).await);
    t.note("read", rest(&mut file).await);
    t.note("mode once read", mode(&file).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("mode once written", mode(&file).await);
    t.note("set_permissions again", chmod(&path, 0o4755).await);
    t.note("set_len to the length it has", file.set_len(12).await);
    t.note("the length", len(&file).await);
    t.note("mode then", mode(&file).await);
}

cases!(
    a_removed_file_reads_and_writes,
    a_removed_file_has_no_links,
    a_handle_counts_the_names_of_its_file,
    a_removed_file_takes_what_an_open_file_takes,
    a_name_used_again_names_another_file,
    remove_dir_all_leaves_what_is_open_to_its_handles,
    a_handle_follows_its_file_to_a_new_name,
    a_file_replaced_by_a_rename_is_left_to_its_handle,
    a_handle_follows_its_file_as_its_directory_moves,
    a_handle_opened_through_a_symlink_holds_the_file,
    two_handles_see_what_the_other_wrote,
    a_file_cut_short_under_its_readers,
    a_file_truncated_under_a_writer,
    a_file_written_anew_under_a_reader,
    a_directory_opens_only_to_read,
    a_directory_handle_has_no_bytes,
    a_directory_handle_syncs,
    a_directory_handle_tells_of_the_directory,
    a_write_to_a_directory_handle,
    a_removed_directory_is_left_to_its_handle,
    a_handle_keeps_the_access_it_was_opened_with,
    a_new_open_goes_by_the_mode_as_it_is_now,
    a_mode_set_through_a_handle_open_to_read,
    a_handle_outlives_the_way_to_its_file,
    a_write_clears_the_setuid_bit,
);
