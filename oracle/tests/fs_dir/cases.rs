use super::*;
use std::ffi::OsString;
use std::future::poll_fn;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::task::{Context, Poll, Waker};
use tokio_test::task;

/// What a file is, going by its type.
fn kind(file_type: FileType) -> &'static str {
    match file_type {
        dir if dir.is_dir() => "directory",
        file if file.is_file() => "file",
        link if link.is_symlink() => "link",
        _ => "something else",
    }
}

/// What metadata tell that is not up to the machine: the mode, with the
/// type of file in it, and the length of what is no directory.
fn told(meta: Metadata) -> (Octal, Option<u64>) {
    let len = (!meta.is_dir()).then_some(meta.len());
    (Octal(meta.permissions().mode()), len)
}

/// The entries of a directory, in the order of their names: a directory
/// lists them in an order of its own.
async fn entries(dir: impl AsRef<Path>) -> Vec<fs::DirEntry> {
    let mut listing = fs::read_dir(dir).await.unwrap();
    let mut entries = Vec::new();
    while let Some(entry) = listing.next_entry().await.unwrap() {
        entries.push(entry);
    }
    entries.sort_by_key(fs::DirEntry::file_name);
    entries
}

/// Makes a link to `target` at `path`, below the scratch directory.
async fn link(t: &Transcript, target: &str, path: &str) {
    fs::symlink(target, t.path(path)).await.unwrap()
}

/// Sets the permission bits of the directory at `path`.
async fn chmod(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode)).await
}

/// The name of an entry, for a label.
fn label(entry: &fs::DirEntry) -> String {
    entry.file_name().to_string_lossy().into_owned()
}

/// The name of the entry a listing came to, if it came to one.
fn named(entry: Option<fs::DirEntry>) -> Option<OsString> {
    entry.map(|entry| entry.file_name())
}

/// `create_dir` makes one empty directory, with the mode that the umask
/// leaves of 777. A slash after the name asks for the same.
async fn create_dir_makes_one_directory(t: &mut Transcript) {
    let dir = t.path("dir");
    t.note("create_dir", fs::create_dir(&dir).await);
    let meta = fs::metadata(&dir).await;
    let mode = meta.map(|meta| Octal(meta.permissions().mode()));
    t.note("its mode", mode);
    t.note("what it holds", names(&dir).await);
    t.note("one in it", fs::create_dir(dir.join("below")).await);
    let slash = fs::create_dir(t.path("other/")).await;
    t.note("with a slash after the name", slash);
    t.note("what is left", tree(t.root()).await);
}

/// `create_dir` makes one new name, in a directory that is there. A name
/// that is taken is refused, whatever has it, and so are the dots of a
/// directory. Nothing on the way to the name is made.
async fn create_dir_refuses_what_is_not_one_new_name(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"kept").await.unwrap();
    link(t, "dir", "link").await;
    link(t, "nowhere", "stray").await;
    let refused = [
        ("the name of a directory", "dir"),
        ("the name of a file", "dir/file"),
        ("the file, with a slash", "dir/file/"),
        ("the name of a link to a directory", "link"),
        ("the name of a link to nothing", "stray"),
        ("the link to nothing, with a slash", "stray/"),
        ("the dot of a directory", "dir/."),
        ("the two dots of a directory", "dir/.."),
        ("a name in a missing directory", "missing/new"),
        ("a name in a file", "dir/file/new"),
        ("a name through a link to nothing", "stray/new"),
        ("the dot of a missing directory", "missing/."),
    ];
    for (what, path) in refused {
        t.note(what, fs::create_dir(t.path(path)).await);
    }
    t.note("no path at all", fs::create_dir("").await);
    t.note("what is left", tree(t.root()).await);
}

/// `create_dir_all` makes the directory and every one that is missing on
/// the way to it, each as `create_dir` would. Two dots lead through a
/// directory, so that one is made as well.
async fn create_dir_all_makes_the_way(t: &mut Transcript) {
    fs::create_dir(t.path("a")).await.unwrap();
    let below = fs::create_dir_all(t.path("a/b/c/d")).await;
    t.note("three below one that is there", below);
    let dots = fs::create_dir_all(t.path("e/f/../g")).await;
    t.note("through the two dots of a missing one", dots);
    let slash = fs::create_dir_all(t.path("h/i/")).await;
    t.note("with a slash after the last name", slash);
    t.note("what is left", tree(t.root()).await);
}

/// A directory that is there is what `create_dir_all` was asked for: it
/// succeeds and changes nothing. A link to a directory is one, at the end
/// of the path and on the way to a directory that is still to be made,
/// and so is no path at all.
async fn create_dir_all_takes_a_directory_that_is_there(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"kept").await.unwrap();
    link(t, "dir", "link").await;
    let there = [
        ("a directory", "dir"),
        ("the directory, with a slash", "dir/"),
        ("the directory, by its dot", "dir/."),
        ("a link to a directory", "link"),
        ("a new one through the link", "link/new"),
    ];
    for (what, path) in there {
        t.note(what, fs::create_dir_all(t.path(path)).await);
    }
    t.note("the scratch directory", fs::create_dir_all(t.root()).await);
    t.note("no path at all", fs::create_dir_all("").await);
    t.note("what is left", tree(t.root()).await);
}

/// What is not a directory is in the way of `create_dir_all`, at the end
/// of the path or on the way there. A link to nothing is in the way too:
/// what it leads to is not made.
async fn create_dir_all_refuses_what_is_not_a_directory(t: &mut Transcript) {
    fs::write(t.path("file"), b"kept").await.unwrap();
    link(t, "file", "link").await;
    link(t, "nowhere", "stray").await;
    let ways = [
        ("a file", "file"),
        ("the file, with a slash", "file/"),
        ("below a file", "file/a/b"),
        ("a link to a file", "link"),
        ("below a link to a file", "link/a/b"),
        ("a link to nothing", "stray"),
        ("below a link to nothing", "stray/a/b"),
    ];
    for (what, path) in ways {
        t.note(what, fs::create_dir_all(t.path(path)).await);
    }
    t.note("what is left", tree(t.root()).await);
}

/// `create_dir_all` makes the directories from the top down, and those it
/// made before one failed stay. A dot at the end of the path is in no
/// parent of it, so the directory that the dot is of is never made.
async fn create_dir_all_leaves_what_it_made_before_it_failed(t: &mut Transcript) {
    let long = t.path("a/b").join("n".repeat(256));
    t.note("a name too long at the end", fs::create_dir_all(long).await);
    let dot = fs::create_dir_all(t.path("c/d/.")).await;
    t.note("the dot of a missing directory", dot);
    t.note("what is left", tree(t.root()).await);
}

/// A `DirBuilder` does what `create_dir` does until it is told to be
/// recursive, and what `create_dir_all` does from then on.
async fn dir_builder_is_recursive_only_when_asked(t: &mut Transcript) {
    let mut builder = fs::DirBuilder::new();
    t.note("a directory", builder.create(t.path("a")).await);
    t.note("the same again", builder.create(t.path("a")).await);
    t.note("below a missing one", builder.create(t.path("b/c")).await);
    builder.recursive(true);
    let again = builder.create(t.path("a")).await;
    t.note("recursive, the same again", again);
    let below = builder.create(t.path("b/c")).await;
    t.note("recursive, below a missing one", below);
    builder.recursive(false);
    t.note("no longer recursive", builder.create(t.path("d/e")).await);
    t.note("what is left", tree(t.root()).await);
}

/// The mode of a `DirBuilder` goes through the umask to every directory it
/// makes, and to none that was there. Of the bits above the permissions, a
/// directory takes the sticky one only.
async fn dir_builder_sets_the_mode_of_what_it_makes(t: &mut Transcript) {
    fs::create_dir(t.path("there")).await.unwrap();
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    let below = builder.create(t.path("there/a/b")).await;
    t.note("mode 700, two below one that is there", below);
    for mode in [0o777, 0o570, 0o1777, 0o6755] {
        let path = t.path(format!("{mode:o}"));
        let made = builder.mode(mode).create(path).await;
        t.note(&format!("mode {mode:o}"), made);
    }
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir` removes an empty directory, and only once. A slash after
/// the name asks for the same.
async fn remove_dir_removes_an_empty_directory(t: &mut Transcript) {
    fs::create_dir_all(t.path("a/b")).await.unwrap();
    fs::create_dir(t.path("c")).await.unwrap();
    fs::create_dir(t.path("kept")).await.unwrap();
    t.note("remove_dir", fs::remove_dir(t.path("a/b")).await);
    t.note("again", fs::remove_dir(t.path("a/b")).await);
    let parent = fs::remove_dir(t.path("a")).await;
    t.note("the directory it was in, empty now", parent);
    let slash = fs::remove_dir(t.path("c/")).await;
    t.note("with a slash after the name", slash);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir` removes nothing but an empty directory, by its name: not
/// one that holds anything, not a file, not a link to a directory, and no
/// directory by its dot.
async fn remove_dir_refuses_what_is_not_an_empty_directory(t: &mut Transcript) {
    fs::create_dir_all(t.path("outer/empty")).await.unwrap();
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"kept").await.unwrap();
    link(t, "outer/empty", "link").await;
    let refused = [
        ("a directory that holds a file", "dir"),
        ("a directory that holds a directory", "outer"),
        ("a file", "dir/file"),
        ("the file, with a slash", "dir/file/"),
        ("a link to an empty directory", "link"),
        ("the link, with a slash", "link/"),
        ("an empty directory by its dot", "outer/empty/."),
        ("a missing name", "missing"),
        ("below a file", "dir/file/below"),
    ];
    for (what, path) in refused {
        t.note(what, fs::remove_dir(t.path(path)).await);
    }
    t.note("no path at all", fs::remove_dir("").await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir_all` removes a directory with all it holds, and only once.
/// A link in it goes as a link and a file as a name: where the link leads
/// stays, and so does the file under the name it has elsewhere.
async fn remove_dir_all_removes_a_tree(t: &mut Transcript) {
    let (file, twin) = (t.path("beside/file"), t.path("top/a/twin"));
    fs::create_dir_all(t.path("top/a/b")).await.unwrap();
    fs::write(t.path("top/a/b/file"), b"gone").await.unwrap();
    fs::write(t.path("top/file"), b"gone").await.unwrap();
    fs::create_dir(t.path("beside")).await.unwrap();
    fs::write(&file, b"kept").await.unwrap();
    fs::hard_link(&file, &twin).await.unwrap();
    link(t, "../../beside", "top/a/out").await;
    link(t, "../beside/file", "top/link").await;
    t.note("what there is", tree(t.root()).await);
    t.note("remove_dir_all", fs::remove_dir_all(t.path("top")).await);
    t.note("again", fs::remove_dir_all(t.path("top")).await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir_all` takes a link for a link and removes it, wherever it
/// leads. A file it refuses, and what is missing is an error.
async fn remove_dir_all_of_what_is_not_a_directory(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"kept").await.unwrap();
    link(t, "dir", "to a directory").await;
    link(t, "dir/file", "to a file").await;
    link(t, "nowhere", "to nothing").await;
    let given = [
        ("a link to a directory", "to a directory"),
        ("a link to a file", "to a file"),
        ("a link to nothing", "to nothing"),
        ("a file", "dir/file"),
        ("the file, with a slash", "dir/file/"),
        ("below a file", "dir/file/below"),
        ("a missing name", "missing"),
    ];
    for (what, path) in given {
        t.note(what, fs::remove_dir_all(t.path(path)).await);
    }
    t.note("no path at all", fs::remove_dir_all("").await);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir_all` empties the directory its path leads to and then
/// removes it by that path, as `remove_dir` would: a path that `remove_dir`
/// refuses fails with the directory emptied, and one that leads nowhere by
/// then counts as done.
async fn remove_dir_all_empties_what_it_cannot_remove(t: &mut Transcript) {
    for dir in ["by its dot", "by a link", "by two dots"] {
        let dir = t.path(dir);
        fs::create_dir_all(dir.join("sub/below")).await.unwrap();
        fs::write(dir.join("file"), b"gone").await.unwrap();
    }
    link(t, "by a link", "link").await;
    let by_dot = fs::remove_dir_all(t.path("by its dot/.")).await;
    t.note("a directory by its dot", by_dot);
    let by_link = fs::remove_dir_all(t.path("link/")).await;
    t.note("a link to a directory, with a slash", by_link);
    let by_dots = fs::remove_dir_all(t.path("by two dots/sub/..")).await;
    t.note("a directory by the two dots of one in it", by_dots);
    t.note("what is left", tree(t.root()).await);
}

/// A listing has an entry for each name in the directory, and none for the
/// directory itself or the one it is in. The type and the metadata of an
/// entry are those of what has the name: of a link, and not of where it
/// leads, which is what the metadata of its path tell of.
async fn read_dir_lists_what_a_directory_holds(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir_all(dir.join("sub/below")).await.unwrap();
    fs::write(dir.join("file"), b"hello").await.unwrap();
    link(t, "file", "dir/to a file").await;
    link(t, "sub", "dir/to a directory").await;
    link(t, "nowhere", "dir/to nothing").await;
    let listed = entries(&dir).await;
    let found: Vec<OsString> = listed.iter().map(fs::DirEntry::file_name).collect();
    t.note("the names", found);
    for entry in &listed {
        let file_type = entry.file_type().await.map(kind);
        let own = entry.metadata().await.map(told);
        let led = fs::metadata(entry.path()).await.map(told);
        t.note(&label(entry), (file_type, own, led));
    }
}

/// A listing has each entry once and then none, however often it is asked
/// for another: that of an empty directory, and that of a directory with
/// more entries than a listing reads at a time. `poll_next_entry` is what
/// `next_entry` waits for.
async fn a_listing_has_each_entry_once_and_then_none(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    let mut empty = fs::read_dir(&dir).await.unwrap();
    t.note("the first of none", empty.next_entry().await.map(named));
    t.note("again", empty.next_entry().await.map(named));
    let made: Vec<_> = (0..100).map(|i| format!("{i:02}")).collect();
    for name in &made {
        fs::create_dir(dir.join(name)).await.unwrap();
    }
    let mut listing = fs::read_dir(&dir).await.unwrap();
    let mut listed = Vec::new();
    while let Some(entry) = poll_fn(|cx| listing.poll_next_entry(cx)).await.unwrap() {
        listed.push(label(&entry));
    }
    listed.sort();
    t.note("entries of a hundred", listed.len());
    t.note("the first and the last", (listed.first(), listed.last()));
    t.note("each name once", listed == made);
    t.note("after the last", listing.next_entry().await.map(named));
    t.note("again", listing.next_entry().await.map(named));
    let polled = poll_fn(|cx| listing.poll_next_entry(cx)).await;
    t.note("and by poll_next_entry", polled.map(named));
}

/// Only a directory is listed: a file is not one, and neither is what is
/// missing. A link is followed to what it leads to.
async fn read_dir_of_what_is_not_a_directory(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"").await.unwrap();
    link(t, "dir", "to a directory").await;
    link(t, "dir/file", "to a file").await;
    link(t, "nowhere", "to nothing").await;
    let asked = [
        ("a file", "dir/file"),
        ("the file, with a slash", "dir/file/"),
        ("below a file", "dir/file/below"),
        ("a missing name", "missing"),
        ("below a missing name", "missing/below"),
        ("a link to a file", "to a file"),
        ("a link to nothing", "to nothing"),
        ("a link to a directory", "to a directory"),
    ];
    for (what, path) in asked {
        t.note(what, names(t.path(path)).await);
    }
    t.note("no path at all", names("").await);
}

/// The path of an entry is the path the directory was listed by, as it was
/// given, and the name of the entry: a link, dots and a slash in that path
/// stay as they are.
async fn the_path_of_an_entry_is_the_path_listed_and_its_name(t: &mut Transcript) {
    fs::create_dir_all(t.path("dir/sub")).await.unwrap();
    fs::write(t.path("dir/file"), b"").await.unwrap();
    link(t, "dir", "link").await;
    for by in ["dir", "dir/", "dir/.", "dir/sub/..", "dir//sub/../", "link"] {
        let listed = entries(t.path(by)).await;
        let paths: Vec<PathBuf> = listed.iter().map(fs::DirEntry::path).collect();
        t.note(by, paths);
    }
}

/// The number of an entry is the inode number of what has the name, which
/// its metadata tells as well. The names of one file share it, and a link
/// has its own.
async fn the_ino_of_an_entry_is_that_of_what_has_the_name(t: &mut Transcript) {
    let dir = t.path("dir");
    let (file, twin) = (dir.join("file"), dir.join("twin"));
    fs::create_dir_all(dir.join("sub")).await.unwrap();
    fs::write(&file, b"").await.unwrap();
    fs::hard_link(&file, &twin).await.unwrap();
    link(t, "file", "dir/link").await;
    let listed = entries(&dir).await;
    for entry in &listed {
        let (ino, path) = (entry.ino(), entry.path());
        let own = entry.metadata().await.unwrap().ino();
        let by_path = fs::symlink_metadata(&path).await.unwrap().ino();
        let led = fs::metadata(&path).await.unwrap().ino();
        t.note(&label(entry), (ino == own, ino == by_path, ino == led));
    }
    let inos: Vec<u64> = listed.iter().map(fs::DirEntry::ino).collect();
    let [of_file, of_link, of_sub, of_twin] = inos[..] else {
        panic!("four entries, and not {}", inos.len());
    };
    t.note("the two names of the file share one", of_file == of_twin);
    t.note("the link shares that of the file", of_link == of_file);
    t.note("the directory shares that of the file", of_sub == of_file);
}

/// Tokio reads a listing of a few entries whole when it is asked for. What
/// is added to the directory, removed from it or renamed in it afterwards
/// makes no difference to it.
async fn a_listing_is_as_the_directory_was_when_asked(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    for name in ["removed", "renamed", "stays"] {
        fs::write(dir.join(name), b"").await.unwrap();
    }
    let mut listing = fs::read_dir(&dir).await.unwrap();
    fs::remove_file(dir.join("removed")).await.unwrap();
    let renamed = fs::rename(dir.join("renamed"), dir.join("named anew")).await;
    renamed.unwrap();
    fs::create_dir(dir.join("added")).await.unwrap();
    let mut listed = Vec::new();
    while let Some(entry) = listing.next_entry().await.unwrap() {
        listed.push(label(&entry));
    }
    listed.sort();
    t.note("the listing from before", listed);
    t.note("a listing from after", names(&dir).await);
}

/// Tokio reads a listing on its thread, thirty-two entries at a time, and
/// the first of them when the listing is asked for: the entries after
/// those wait for the thread.
async fn a_listing_waits_for_the_thread_after_thirty_two_entries(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    for i in 0..40 {
        fs::create_dir(dir.join(format!("{i:02}"))).await.unwrap();
    }
    let mut listing = fs::read_dir(&dir).await.unwrap();
    let held = Held::thread();
    let mut cx = Context::from_waker(Waker::noop());
    let mut ready = 0;
    while let Poll::Ready(Some(_)) = listing.poll_next_entry(&mut cx).map(Result::unwrap) {
        ready += 1;
    }
    t.note("entries of forty with the thread busy", ready);
    held.release().await;
    let mut rest = 0;
    while listing.next_entry().await.unwrap().is_some() {
        rest += 1;
    }
    t.note("entries once it is free", rest);
}

/// An entry tells the type that its name had when the directory was
/// listed, whatever has become of the name since. Its metadata are looked
/// up when they are asked for.
async fn an_entry_keeps_the_type_it_was_listed_with(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    fs::write(dir.join("removed"), b"").await.unwrap();
    fs::write(dir.join("replaced"), b"").await.unwrap();
    let listed = entries(&dir).await;
    fs::remove_file(dir.join("removed")).await.unwrap();
    fs::remove_file(dir.join("replaced")).await.unwrap();
    fs::create_dir(dir.join("replaced")).await.unwrap();
    for entry in &listed {
        let file_type = entry.file_type().await.map(kind);
        let meta = entry.metadata().await;
        let now = meta.map(|meta| kind(meta.file_type()));
        t.note(&label(entry), (file_type, now));
    }
}

/// An entry belongs to the directory that was listed, not to the path it
/// was listed by: once the directory is renamed its metadata are still
/// those of its file, wherever its path leads by then. That is `std` on
/// glibc, which looks the name up in the directory it holds open. On musl
/// it looks up the path, which is all that its documentation speaks of.
async fn an_entry_goes_with_its_directory(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    fs::write(dir.join("file"), b"hello").await.unwrap();
    let listed = entries(&dir).await;
    let entry = &listed[0];
    fs::rename(&dir, t.path("moved")).await.unwrap();
    t.note("the path of the entry", entry.path());
    let by_path = fs::symlink_metadata(entry.path()).await;
    t.note("the length by that path", by_path.map(|meta| meta.len()));
    let own = entry.metadata().await;
    t.note("the length by the entry", own.map(|meta| meta.len()));
    fs::create_dir(&dir).await.unwrap();
    fs::write(dir.join("file"), b"another one").await.unwrap();
    let by_path = fs::symlink_metadata(entry.path()).await;
    let by_path = by_path.map(|meta| meta.len());
    t.note("with another file there, by that path", by_path);
    let own = entry.metadata().await;
    t.note("and by the entry", own.map(|meta| meta.len()));
}

/// Tokio hands a call to its thread at the first poll. Nothing is done
/// until the thread gets to it, and then it is done whether or not the call
/// is still awaited. A call that is never polled does nothing.
async fn a_call_is_carried_out_when_the_thread_gets_to_it(t: &mut Transcript) {
    fs::create_dir_all(t.path("old/sub")).await.unwrap();
    let held = Held::thread();
    let mut making = task::spawn(fs::create_dir_all(t.path("new/sub")));
    let mut removing = task::spawn(fs::remove_dir_all(t.path("old")));
    let polled = (making.poll(), removing.poll());
    t.note("to make one and to remove one, polled once", polled);
    drop((making, removing));
    drop(fs::create_dir(t.path("never polled")));
    t.note("the one to make is there", std_fs::exists(t.path("new")));
    t.note("the one to remove is there", std_fs::exists(t.path("old")));
    held.release().await;
    t.note("what is left", tree(t.root()).await);
}

/// A directory made in one that has the set-group-ID bit takes the bit
/// from it, whatever mode it is made with. A file made there does not.
async fn a_setgid_directory_hands_the_bit_to_those_made_in_it(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    t.note("chmod 2755", chmod(&dir, 0o2755).await);
    t.note("create_dir in it", fs::create_dir(dir.join("a")).await);
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    let deep = builder.create(dir.join("b/c")).await;
    t.note("with mode 700, two deep", deep);
    fs::write(dir.join("file"), b"").await.unwrap();
    t.note("what is left", tree(t.root()).await);
}

/// The mode of a directory holds for its owner. One without write
/// permission takes no entry and gives none up: `remove_dir_all` stops
/// there, and a `DirBuilder` gets no further than the first it makes so.
/// One without read permission is not listed, and takes an entry.
async fn a_directory_denies_what_its_mode_denies(t: &mut Transcript) {
    let (unwritable, unreadable) = (t.path("unwritable"), t.path("unreadable"));
    fs::create_dir_all(unwritable.join("sub")).await.unwrap();
    fs::create_dir_all(unreadable.join("sub")).await.unwrap();
    chmod(&unwritable, 0o555).await.unwrap();
    let made = fs::create_dir(unwritable.join("new")).await;
    t.note("create_dir in one without write", made);
    let removed = fs::remove_dir(unwritable.join("sub")).await;
    t.note("remove_dir in it", removed);
    let removed = fs::remove_dir_all(&unwritable).await;
    t.note("remove_dir_all of it", removed);
    t.note("its listing", names(&unwritable).await);
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o500);
    let deep = builder.create(t.path("made/deep")).await;
    t.note("two deep, with a mode without write", deep);
    chmod(&unreadable, 0o311).await.unwrap();
    t.note("read_dir of one without read", names(&unreadable).await);
    let made = fs::create_dir(unreadable.join("new")).await;
    t.note("create_dir in it", made);
    // What is left is listed by the user that these modes deny.
    for dir in [&unwritable, &unreadable] {
        let _ = chmod(dir, 0o755).await;
    }
    t.note("what is left", tree(t.root()).await);
}

cases!(
    create_dir_makes_one_directory,
    create_dir_refuses_what_is_not_one_new_name,
    create_dir_all_makes_the_way,
    create_dir_all_takes_a_directory_that_is_there,
    create_dir_all_refuses_what_is_not_a_directory,
    create_dir_all_leaves_what_it_made_before_it_failed,
    dir_builder_is_recursive_only_when_asked,
    dir_builder_sets_the_mode_of_what_it_makes,
    remove_dir_removes_an_empty_directory,
    remove_dir_refuses_what_is_not_an_empty_directory,
    remove_dir_all_removes_a_tree,
    remove_dir_all_of_what_is_not_a_directory,
    remove_dir_all_empties_what_it_cannot_remove,
    read_dir_lists_what_a_directory_holds,
    a_listing_has_each_entry_once_and_then_none,
    read_dir_of_what_is_not_a_directory,
    the_path_of_an_entry_is_the_path_listed_and_its_name,
    the_ino_of_an_entry_is_that_of_what_has_the_name,
    a_listing_is_as_the_directory_was_when_asked,
    #[one_thread]
    a_listing_waits_for_the_thread_after_thirty_two_entries,
    an_entry_keeps_the_type_it_was_listed_with,
    an_entry_goes_with_its_directory,
    #[one_thread]
    a_call_is_carried_out_when_the_thread_gets_to_it,
    a_setgid_directory_hands_the_bit_to_those_made_in_it,
    a_directory_denies_what_its_mode_denies,
);
