use super::*;
use libc::{EEXIST, ENOTEMPTY};
use std::future::Future;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::task::Poll;
use tokio_test::task;

/// Makes a directory at `path` that holds one file, `name`, which holds its
/// own name.
async fn dir_holding(path: &Path, name: &str) {
    fs::create_dir(path).await.unwrap();
    fs::write(path.join(name), name).await.unwrap();
}

/// Sets the mode of what is at `path`.
async fn chmod(path: impl AsRef<Path>, mode: u32) {
    let set = fs::set_permissions(path, Permissions::from_mode(mode)).await;
    set.unwrap()
}

/// What a rename came to, with the error for a directory that holds
/// something, and so cannot be replaced, told one way. Linux leaves its
/// number to the filesystem: ENOTEMPTY to most and EEXIST to xfs, which is
/// noted as the first.
fn told_one_way(renamed: io::Result<()>) -> io::Result<()> {
    renamed.map_err(|error| match error.raw_os_error() {
        Some(EEXIST) => io::Error::from_raw_os_error(ENOTEMPTY),
        _ => error,
    })
}

/// Runs two tasks side by side, as the two futures of a `join!`, and
/// returns what each came to. The thread is held until each has asked for
/// its first operation: left to itself, it is at times done with the first
/// before the other task has asked.
async fn side_by_side<A: Future, B: Future>(one: A, other: B) -> (A::Output, B::Output) {
    let held = Held::thread();
    let mut both = task::spawn(async { tokio::join!(one, other) });
    let polled = both.poll();
    held.release().await;
    match polled {
        Poll::Ready(both) => both,
        Poll::Pending => both.await,
    }
}

/// A rename gives a file a new name and takes the old one away. It stays
/// the file it was: the same inode, with its mode and what it holds.
async fn a_rename_gives_a_file_a_new_name(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"hello").await.unwrap();
    chmod(&from, 0o600).await;
    let before = fs::metadata(&from).await.unwrap();
    t.note("rename", fs::rename(&from, &to).await);
    t.note("by the old name", fs::read(&from).await.map(Bytes));
    let after = fs::metadata(&to).await;
    let same = after.map(|after| after.ino() == before.ino());
    t.note("the same inode", same);
    t.note("what is left", tree(t.root()).await);
}

/// A rename onto a file replaces it: the name is the source's from then
/// on, and nothing is left of the file that had it.
async fn a_rename_over_a_file_replaces_it(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"new").await.unwrap();
    fs::write(&to, b"old, and longer").await.unwrap();
    chmod(&from, 0o600).await;
    t.note("rename", fs::rename(&from, &to).await);
    t.note("by the old name", fs::read(&from).await.map(Bytes));
    t.note("what is left", tree(t.root()).await);
}

/// A file does not replace a directory, whether or not that is empty.
async fn a_file_does_not_replace_a_directory(t: &mut Transcript) {
    let (file, empty, full) = (t.path("file"), t.path("empty"), t.path("full"));
    fs::write(&file, b"hello").await.unwrap();
    fs::create_dir(&empty).await.unwrap();
    dir_holding(&full, "inner").await;
    t.note("onto an empty directory", fs::rename(&file, &empty).await);
    t.note("onto one that holds a file", fs::rename(&file, &full).await);
    t.note("what is left", tree(t.root()).await);
}

/// A directory does not replace a file, whether or not it is empty.
async fn a_directory_does_not_replace_a_file(t: &mut Transcript) {
    let (empty, full, file) = (t.path("empty"), t.path("full"), t.path("file"));
    fs::create_dir(&empty).await.unwrap();
    dir_holding(&full, "inner").await;
    fs::write(&file, b"hello").await.unwrap();
    t.note("an empty directory", fs::rename(&empty, &file).await);
    t.note("one that holds a file", fs::rename(&full, &file).await);
    t.note("what is left", tree(t.root()).await);
}

/// A directory replaces an empty directory, and takes along its mode and
/// everything in it.
async fn a_directory_replaces_an_empty_directory(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    dir_holding(&from, "file").await;
    dir_holding(&from.join("sub"), "deep").await;
    chmod(&from, 0o700).await;
    fs::create_dir(&to).await.unwrap();
    t.note("rename", fs::rename(&from, &to).await);
    t.note("what is left", tree(t.root()).await);
}

/// A directory does not replace one that holds something, whether or not
/// it is empty itself. Linux leaves the number of that error to the
/// filesystem, ENOTEMPTY or EEXIST, so it is noted as the first either way.
async fn a_directory_does_not_replace_one_that_holds_something(t: &mut Transcript) {
    let (empty, from, to) = (t.path("empty"), t.path("from"), t.path("to"));
    fs::create_dir(&empty).await.unwrap();
    dir_holding(&from, "mine").await;
    dir_holding(&to, "theirs").await;
    let renamed = fs::rename(&empty, &to).await;
    t.note("an empty directory", told_one_way(renamed));
    let renamed = fs::rename(&from, &to).await;
    t.note("one that holds a file", told_one_way(renamed));
    t.note("what is left", tree(t.root()).await);
}

/// A directory does not move into itself: not to a new name in it, not
/// deeper, and not onto what it holds. Linux says so of a file in it too,
/// before it says that a directory replaces no file.
async fn a_directory_does_not_move_into_itself(t: &mut Transcript) {
    let dir = t.path("dir");
    let (new, deeper) = (dir.join("new"), dir.join("sub/new"));
    let (sub, file) = (dir.join("sub"), dir.join("file"));
    dir_holding(&dir, "file").await;
    fs::create_dir(&sub).await.unwrap();
    t.note("to a name in it", fs::rename(&dir, &new).await);
    t.note("to a name deeper in it", fs::rename(&dir, &deeper).await);
    t.note("onto a directory in it", fs::rename(&dir, &sub).await);
    t.note("onto a file in it", fs::rename(&dir, &file).await);
    t.note("what is left", tree(t.root()).await);
}

/// Nothing replaces a directory that it is in, however deep. Linux calls
/// that directory not empty, for a file as well, where a file onto any
/// other directory fails for that being one.
async fn nothing_replaces_a_directory_it_is_in(t: &mut Transcript) {
    let dir = t.path("dir");
    let (sub, file, deep) = (dir.join("sub"), dir.join("file"), dir.join("sub/deep"));
    dir_holding(&dir, "file").await;
    dir_holding(&sub, "deep").await;
    t.note("a directory onto its parent", fs::rename(&sub, &dir).await);
    t.note("a file onto its parent", fs::rename(&file, &dir).await);
    let renamed = fs::rename(&deep, &dir).await;
    t.note("a file onto the parent of its parent", renamed);
    t.note("what is left", tree(t.root()).await);
}

/// A rename of a name onto itself succeeds and changes nothing. Onto
/// another name of the same file it does the same: both names stay, where
/// any other file would be replaced and leave one.
async fn a_rename_onto_itself_does_nothing(t: &mut Transcript) {
    let (file, twin, dir) = (t.path("file"), t.path("twin"), t.path("dir"));
    fs::write(&file, b"hello").await.unwrap();
    fs::hard_link(&file, &twin).await.unwrap();
    dir_holding(&dir, "inner").await;
    t.note("a file", fs::rename(&file, &file).await);
    t.note("a directory", fs::rename(&dir, &dir).await);
    t.note("a file onto its other name", fs::rename(&file, &twin).await);
    t.note("what is left", tree(t.root()).await);
}

/// A rename of a name that nothing has fails, and what it would have
/// replaced stays.
async fn a_rename_of_what_is_not_there(t: &mut Transcript) {
    let (missing, new, file) = (t.path("missing"), t.path("new"), t.path("file"));
    fs::write(&file, b"hello").await.unwrap();
    t.note("to a new name", fs::rename(&missing, &new).await);
    t.note("onto a file", fs::rename(&missing, &file).await);
    t.note("onto itself", fs::rename(&missing, &missing).await);
    t.note("what is left", tree(t.root()).await);
}

/// A rename makes no directory for the new name to be in. Where there is
/// none it fails, and the file keeps the name it had.
async fn a_rename_into_a_directory_that_is_not_there(t: &mut Transcript) {
    let (file, other) = (t.path("file"), t.path("other"));
    fs::write(&file, b"hello").await.unwrap();
    fs::write(&other, b"other").await.unwrap();
    let renamed = fs::rename(&file, t.path("missing/file")).await;
    t.note("into a missing directory", renamed);
    t.note("into a file", fs::rename(&file, other.join("file")).await);
    t.note("what is left", tree(t.root()).await);
}

/// A rename moves a file or a directory from one directory into another,
/// and a directory takes along what it holds.
async fn a_rename_moves_between_directories(t: &mut Transcript) {
    let (a, b) = (t.path("a"), t.path("b"));
    dir_holding(&a, "file").await;
    dir_holding(&a.join("sub"), "deep").await;
    fs::create_dir(&b).await.unwrap();
    t.note("a file", fs::rename(a.join("file"), b.join("moved")).await);
    let renamed = fs::rename(a.join("sub"), b.join("sub")).await;
    t.note("a directory", renamed);
    t.note("what is left", tree(t.root()).await);
}

/// A rename is a change to the directory that loses a name and to the one
/// that gets one. It fails where either takes no writes.
async fn a_rename_asks_both_directories(t: &mut Transcript) {
    let (open, closed) = (t.path("open"), t.path("closed"));
    dir_holding(&open, "in").await;
    dir_holding(&closed, "out").await;
    fs::write(closed.join("stay"), b"stay").await.unwrap();
    chmod(&closed, 0o555).await;
    let renamed = fs::rename(closed.join("out"), open.join("out")).await;
    t.note("out of a directory that takes no writes", renamed);
    let renamed = fs::rename(open.join("in"), closed.join("in")).await;
    t.note("into it", renamed);
    let renamed = fs::rename(closed.join("stay"), closed.join("moved")).await;
    t.note("within it", renamed);
    t.note("what is left", tree(t.root()).await);
    // The scratch directory is removed after the case, by the same rule.
    chmod(&closed, 0o755).await;
}

/// A directory that takes no writes gets a new name where it is, which
/// changes only the directory that it is in. Moving it elsewhere changes
/// its `..`, and Linux takes that for a write to it.
async fn a_directory_that_takes_no_writes_moves_only_in_place(t: &mut Transcript) {
    let (dir, renamed, other) = (t.path("dir"), t.path("renamed"), t.path("other"));
    fs::create_dir(&dir).await.unwrap();
    fs::create_dir(&other).await.unwrap();
    chmod(&dir, 0o555).await;
    t.note("to a name beside its own", fs::rename(&dir, &renamed).await);
    let moved = fs::rename(&renamed, other.join("dir")).await;
    t.note("into another directory", moved);
    t.note("what is left", tree(t.root()).await);
}

/// Tokio hands a rename to a thread. One that is dropped at its first poll,
/// with the thread busy, has moved nothing yet, and is carried out all the
/// same.
async fn a_rename_dropped_at_its_first_poll_still_happens(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"hello").await.unwrap();
    let held = Held::thread();
    let mut rename = task::spawn(fs::rename(&from, &to));
    t.note("a rename, polled once", rename.poll());
    drop(rename);
    t.note("the new name is there", std_fs::exists(&to));
    held.release().await;
    t.note("what is left", tree(t.root()).await);
}

/// Each rename is a point where its task waits and another gets its turn.
/// Of two tasks side by side, the second asks for its rename before the
/// first asks for its second, and so finds no `c` to rename.
async fn renames_in_two_tasks_take_turns(t: &mut Transcript) {
    let (a, b, c, d) = (t.path("a"), t.path("b"), t.path("c"), t.path("d"));
    fs::write(&a, b"hello").await.unwrap();
    let one = async {
        let renamed = fs::rename(&a, &b).await;
        (renamed, fs::rename(&b, &c).await)
    };
    let (one, other) = side_by_side(one, fs::rename(&c, &d)).await;
    t.note("one task, a to b and then b to c", one);
    t.note("the other, c to d", other);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_file` takes the name of a file away, and only that name.
async fn remove_file_removes_a_file(t: &mut Transcript) {
    let (file, other) = (t.path("file"), t.path("other"));
    fs::write(&file, b"hello").await.unwrap();
    fs::write(&other, b"other").await.unwrap();
    t.note("remove", fs::remove_file(&file).await);
    t.note("by its name", fs::read(&file).await.map(Bytes));
    t.note("remove again", fs::remove_file(&file).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_file` does not remove a directory, whether or not it is empty.
async fn remove_file_refuses_a_directory(t: &mut Transcript) {
    let (empty, full) = (t.path("empty"), t.path("full"));
    fs::create_dir(&empty).await.unwrap();
    dir_holding(&full, "inner").await;
    t.note("an empty directory", fs::remove_file(&empty).await);
    t.note("one that holds a file", fs::remove_file(&full).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_file` fails where nothing has the name, and where the name is
/// in no directory.
async fn remove_file_of_what_is_not_there(t: &mut Transcript) {
    let (file, missing) = (t.path("file"), t.path("missing"));
    fs::write(&file, b"hello").await.unwrap();
    t.note("a missing name", fs::remove_file(&missing).await);
    let removed = fs::remove_file(missing.join("file")).await;
    t.note("a name in a missing directory", removed);
    t.note("a name in a file", fs::remove_file(file.join("file")).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_file` removes a symlink, not what it points to: a file and a
/// directory outlive their links, and a link to nothing goes as well.
async fn remove_file_removes_a_link_not_what_it_points_to(t: &mut Transcript) {
    let (to_file, to_dir, to_nothing) = (t.path("to_file"), t.path("to_dir"), t.path("to_nothing"));
    fs::write(t.path("file"), b"hello").await.unwrap();
    dir_holding(&t.path("dir"), "inner").await;
    fs::symlink("file", &to_file).await.unwrap();
    fs::symlink("dir", &to_dir).await.unwrap();
    fs::symlink("nothing", &to_nothing).await.unwrap();
    t.note("a link to a file", fs::remove_file(&to_file).await);
    t.note("a link to a directory", fs::remove_file(&to_dir).await);
    t.note("a link to nothing", fs::remove_file(&to_nothing).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_file` removes one name of a file that has two. The file is
/// there by the other, which is then its only one.
async fn remove_file_leaves_the_other_name_of_a_file(t: &mut Transcript) {
    let (file, twin) = (t.path("file"), t.path("twin"));
    fs::write(&file, b"hello").await.unwrap();
    fs::hard_link(&file, &twin).await.unwrap();
    t.note("with two names", tree(t.root()).await);
    t.note("remove the first", fs::remove_file(&file).await);
    t.note("what is left", tree(t.root()).await);
}

/// Removing a file is a change to the directory that it is in, not to the
/// file. One that takes no writes goes, and one in a directory that takes
/// none stays.
async fn remove_file_asks_the_directory_not_the_file(t: &mut Transcript) {
    let (open, closed) = (t.path("open"), t.path("closed"));
    dir_holding(&open, "file").await;
    dir_holding(&closed, "file").await;
    chmod(open.join("file"), 0o444).await;
    chmod(&closed, 0o555).await;
    let removed = fs::remove_file(open.join("file")).await;
    t.note("a file that takes no writes", removed);
    let removed = fs::remove_file(closed.join("file")).await;
    t.note("a file in a directory that takes none", removed);
    t.note("what is left", tree(t.root()).await);
    // The scratch directory is removed after the case, by the same rule.
    chmod(&closed, 0o755).await;
}

/// Tokio hands a removal to a thread as well. One that is dropped at its
/// first poll, with the thread busy, has removed nothing yet, and is
/// carried out all the same.
async fn a_removal_dropped_at_its_first_poll_still_happens(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let held = Held::thread();
    let mut remove = task::spawn(fs::remove_file(&path));
    t.note("a removal, polled once", remove.poll());
    drop(remove);
    t.note("the name is there", std_fs::exists(&path));
    held.release().await;
    t.note("what is left", tree(t.root()).await);
}

/// Each removal is a point where its task waits and another gets its turn.
/// Of two tasks side by side, the second has removed `b` by the time the
/// first, done with `a`, asks for it.
async fn removals_in_two_tasks_take_turns(t: &mut Transcript) {
    let (a, b) = (t.path("a"), t.path("b"));
    fs::write(&a, b"a").await.unwrap();
    fs::write(&b, b"b").await.unwrap();
    let one = async {
        let removed = fs::remove_file(&a).await;
        (removed, fs::remove_file(&b).await)
    };
    let (one, other) = side_by_side(one, fs::remove_file(&b)).await;
    t.note("one task, a and then b", one);
    t.note("the other, b", other);
    t.note("what is left", tree(t.root()).await);
}

cases!(
    a_rename_gives_a_file_a_new_name,
    a_rename_over_a_file_replaces_it,
    a_file_does_not_replace_a_directory,
    a_directory_does_not_replace_a_file,
    a_directory_replaces_an_empty_directory,
    a_directory_does_not_replace_one_that_holds_something,
    a_directory_does_not_move_into_itself,
    nothing_replaces_a_directory_it_is_in,
    a_rename_onto_itself_does_nothing,
    a_rename_of_what_is_not_there,
    a_rename_into_a_directory_that_is_not_there,
    a_rename_moves_between_directories,
    a_rename_asks_both_directories,
    a_directory_that_takes_no_writes_moves_only_in_place,
    #[one_thread]
    a_rename_dropped_at_its_first_poll_still_happens,
    #[one_thread]
    renames_in_two_tasks_take_turns,
    remove_file_removes_a_file,
    remove_file_refuses_a_directory,
    remove_file_of_what_is_not_there,
    remove_file_removes_a_link_not_what_it_points_to,
    remove_file_leaves_the_other_name_of_a_file,
    remove_file_asks_the_directory_not_the_file,
    #[one_thread]
    a_removal_dropped_at_its_first_poll_still_happens,
    #[one_thread]
    removals_in_two_tasks_take_turns,
);
