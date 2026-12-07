use super::*;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_test::task;

/// A file in the scratch directory that holds `text`.
async fn make_file(t: &Transcript, name: &str, text: &str) -> PathBuf {
    let path = t.path(name);
    fs::write(&path, text).await.unwrap();
    path
}

/// A directory in the scratch directory.
async fn make_dir(t: &Transcript, name: &str) -> PathBuf {
    let path = t.path(name);
    fs::create_dir(&path).await.unwrap();
    path
}

/// A link in the scratch directory that leads to `target`.
async fn make_link(t: &Transcript, name: &str, target: impl AsRef<Path>) -> PathBuf {
    let path = t.path(name);
    fs::symlink(target, &path).await.unwrap();
    path
}

/// What metadata tells that no machine has a say in: what it is of, the
/// permissions, and how many names a file or a link has. A file has its
/// length too. That of a link is how long its target is written, which is
/// for a case with a relative target to note.
fn told(meta: Metadata) -> String {
    let mode = meta.permissions().mode() & 0o7777;
    let names = meta.nlink();
    match (meta.is_dir(), meta.is_symlink()) {
        (true, _) => format!("dir {mode:o}"),
        (_, true) => format!("link {mode:o} x{names}"),
        _ => format!("file {mode:o} x{names} of {} bytes", meta.len()),
    }
}

/// What `metadata` tells of what `path` leads to.
async fn stat(path: impl AsRef<Path>) -> io::Result<String> {
    fs::metadata(path).await.map(told)
}

/// What `symlink_metadata` tells of what `path` names.
async fn lstat(path: impl AsRef<Path>) -> io::Result<String> {
    fs::symlink_metadata(path).await.map(told)
}

/// What the file that `path` leads to holds.
async fn read(path: impl AsRef<Path>) -> io::Result<Bytes<Vec<u8>>> {
    fs::read(path).await.map(Bytes)
}

/// Sets the permissions of what `path` leads to.
async fn chmod(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode)).await
}

/// The inode `path` names: that of the link, if it names one.
async fn inode(path: &Path) -> u64 {
    fs::symlink_metadata(path).await.unwrap().ino()
}

/// How many names the file at `path` has.
async fn count(path: &Path) -> io::Result<u64> {
    let meta = fs::metadata(path).await;
    meta.map(|meta| meta.nlink())
}

/// When what `path` names was last modified: the link, if it names one.
async fn modified(path: &Path) -> SystemTime {
    let meta = fs::symlink_metadata(path).await.unwrap();
    meta.modified().unwrap()
}

/// `read_link` tells the target as the link was made with it, letter for
/// letter: nothing is resolved, tidied or looked for. Only a link has one,
/// so a file and a directory are invalid arguments.
async fn read_link_tells_the_target_as_it_was_written(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let dir = make_dir(t, "dir").await;
    let relative = make_link(t, "relative", "file").await;
    let absolute = make_link(t, "absolute", &file).await;
    let untidy = make_link(t, "untidy", "./nowhere/..//file/").await;
    t.note("a relative target", fs::read_link(&relative).await);
    t.note("an absolute target", fs::read_link(&absolute).await);
    t.note("an untidy target", fs::read_link(&untidy).await);
    t.note("of a file", fs::read_link(&file).await);
    t.note("of a directory", fs::read_link(&dir).await);
    t.note("of nothing", fs::read_link(t.path("nothing")).await);
    let below = file.join("below");
    t.note("of a name below a file", fs::read_link(&below).await);
}

/// `metadata` is of what a link leads to and `symlink_metadata` is of the
/// link: a file of its own, as long as its target is written, with every
/// permission whatever the umask.
async fn metadata_follows_a_link_and_symlink_metadata_does_not(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let link = make_link(t, "link", "file").await;
    t.note("metadata", stat(&link).await);
    t.note("symlink_metadata", lstat(&link).await);
    t.note("symlink_metadata of a file", lstat(&file).await);
    let own = fs::symlink_metadata(&link).await;
    t.note("the length of the link", own.map(|own| own.len()));
    let (of_file, of_link) = (inode(&file).await, inode(&link).await);
    let followed = fs::metadata(&link).await.unwrap().ino();
    t.note("metadata finds the inode of the file", followed == of_file);
    t.note("the link has one of its own", of_link != of_file);
}

/// A link may lead nowhere. It is there all the same, to `symlink_metadata`,
/// `read_link` and a listing, and whatever follows it finds nothing.
async fn a_link_to_nothing_is_there_and_leads_nowhere(t: &mut Transcript) {
    let link = t.path("link");
    t.note("symlink", fs::symlink("nowhere", &link).await);
    t.note("symlink_metadata", lstat(&link).await);
    t.note("read_link", fs::read_link(&link).await);
    t.note("the names in the directory", names(t.root()).await);
    t.note("metadata", stat(&link).await);
    t.note("try_exists", fs::try_exists(&link).await);
    t.note("canonicalize", fs::canonicalize(&link).await);
    t.note("open", fs::File::open(&link).await.map(drop));
    t.note("read", read(&link).await);
    t.note("metadata below it", stat(link.join("below")).await);
}

/// Creating a file by the name of a link that leads nowhere creates what
/// the link leads to, where that can be a file: not below a directory that
/// is missing, nor by a name with a slash after it. What has to make the
/// name itself finds it taken.
async fn creating_through_a_link_to_nothing(t: &mut Transcript) {
    let link = make_link(t, "link", "target").await;
    t.note("create_new", fs::File::create_new(&link).await.map(drop));
    t.note("create_dir", fs::create_dir(&link).await);
    t.note("write", fs::write(&link, "hello").await);
    t.note("the target", read(t.path("target")).await);
    let far = make_link(t, "far", "missing/target").await;
    let written = fs::write(&far, "hello").await;
    t.note("write to a target below nothing", written);
    let slashed = make_link(t, "slashed", "other/").await;
    let written = fs::write(&slashed, "hello").await;
    t.note("write to a target with a slash after it", written);
    t.note("what is left", tree(t.root()).await);
}

/// `symlink` makes a name and takes none that is there, not even that of a
/// link that leads nowhere. Of the target it asks only that there is one.
async fn where_a_link_cannot_be_made(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    make_dir(t, "dir").await;
    make_link(t, "link", "nowhere").await;
    let places = [
        ("onto a file", "file"),
        ("onto a directory", "dir"),
        ("onto a link to nothing", "link"),
        ("in a directory that is missing", "missing/new"),
        ("below a file", "file/new"),
        ("by a name with a slash after it", "new/"),
    ];
    for (label, place) in places {
        t.note(label, fs::symlink("target", t.path(place)).await);
    }
    t.note("to no target", fs::symlink("", t.path("new")).await);
    t.note("what is left", tree(t.root()).await);
}

/// A link that leads to itself is a link like any other until it is
/// followed. That fails as a loop, also for a name below it.
async fn a_link_that_leads_to_itself(t: &mut Transcript) {
    let link = make_link(t, "link", "link").await;
    t.note("symlink_metadata", lstat(&link).await);
    t.note("read_link", fs::read_link(&link).await);
    t.note("metadata", stat(&link).await);
    t.note("try_exists", fs::try_exists(&link).await);
    t.note("canonicalize", fs::canonicalize(&link).await);
    t.note("open", fs::File::open(&link).await.map(drop));
    t.note("write", fs::write(&link, "hello").await);
    t.note("symlink_metadata below it", lstat(link.join("below")).await);
    let there = make_link(t, "there", "back").await;
    make_link(t, "back", "there").await;
    t.note("metadata of a loop of two links", stat(&there).await);
    t.note("remove_file", fs::remove_file(&link).await);
    t.note("what is left", tree(t.root()).await);
}

/// A link may lead to a link. `read_link` tells one step of the way, what
/// follows goes to the end, and nothing is there once a link on the way is
/// gone.
async fn a_chain_of_links_is_followed_to_its_end(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    let last = make_link(t, "last", "file").await;
    make_link(t, "middle", "last").await;
    let first = make_link(t, "first", "middle").await;
    t.note("read_link", fs::read_link(&first).await);
    t.note("canonicalize", fs::canonicalize(&first).await);
    t.note("metadata", stat(&first).await);
    t.note("read", read(&first).await);
    t.note("remove the last link", fs::remove_file(&last).await);
    t.note("try_exists then", fs::try_exists(&first).await);
    t.note("canonicalize then", fs::canonicalize(&first).await);
    t.note("symlink_metadata then", lstat(&first).await);
}

/// Linux follows forty links along a path and fails at one more, wherever
/// on the path they are. A walk that it has to start over keeps its count,
/// and any walk may be, so only twenty are sure to be followed.
/// `canonicalize` takes a link at a time, and counts to forty itself.
async fn forty_links_are_followed_and_no_more(t: &mut Transcript) {
    let dir = make_dir(t, "0").await;
    fs::write(dir.join("file"), "hello").await.unwrap();
    for hop in 1..=41 {
        make_link(t, &hop.to_string(), (hop - 1).to_string()).await;
    }
    let (twenty, forty, over) = (t.path("20"), t.path("40"), t.path("41"));
    t.note("metadata through 20", stat(&twenty).await);
    t.note("read below 20", read(twenty.join("file")).await);
    t.note("canonicalize through 40", fs::canonicalize(&forty).await);
    t.note("canonicalize through 41", fs::canonicalize(&over).await);
    t.note("metadata through 41", stat(&over).await);
    t.note("try_exists through 41", fs::try_exists(&over).await);
    t.note("read below 41", read(over.join("file")).await);
    t.note("symlink_metadata of the 41st", lstat(&over).await);
}

/// A link to a directory stands for it in a path: what is listed, read,
/// made, renamed and removed below the link is below the directory.
async fn a_link_to_a_directory_stands_for_it(t: &mut Transcript) {
    let dir = make_dir(t, "dir").await;
    fs::write(dir.join("file"), "hello").await.unwrap();
    let link = make_link(t, "link", "dir").await;
    let (file, new, sub) = (link.join("file"), link.join("new"), link.join("sub"));
    t.note("metadata", stat(&link).await);
    t.note("symlink_metadata", lstat(&link).await);
    t.note("the names in it", names(&link).await);
    t.note("read below it", read(&file).await);
    t.note("write below it", fs::write(&new, "new").await);
    t.note("create_dir below it", fs::create_dir(&sub).await);
    t.note("rename below it", fs::rename(&file, link.join("old")).await);
    t.note("remove_file below it", fs::remove_file(&new).await);
    t.note("what is left", tree(t.root()).await);
}

/// A relative target starts at the directory the link is in, so a link
/// that moves to another leads elsewhere.
async fn a_relative_target_starts_where_the_link_is(t: &mut Transcript) {
    make_file(t, "file", "outer").await;
    let dir = make_dir(t, "dir").await;
    fs::write(dir.join("file"), "inner").await.unwrap();
    let (beside, above) = (dir.join("beside"), dir.join("above"));
    t.note("a link to file", fs::symlink("file", &beside).await);
    t.note("a link to ../file", fs::symlink("../file", &above).await);
    t.note("read by the one", read(&beside).await);
    t.note("read by the other", read(&above).await);
    let moved = t.path("moved");
    t.note("move the one up", fs::rename(&beside, &moved).await);
    t.note("read_link there", fs::read_link(&moved).await);
    t.note("read by it there", read(&moved).await);
}

/// A slash after a link follows it, even for what takes a link as it is,
/// and what it leads to has to be a directory. A removal follows nothing.
async fn a_slash_after_a_link_follows_it(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    make_dir(t, "dir").await;
    make_link(t, "to_file", "file").await;
    make_link(t, "to_dir", "dir").await;
    let (to_file, to_dir, new) = (t.path("to_file/"), t.path("to_dir/"), t.path("new"));
    t.note("symlink_metadata to a directory", lstat(&to_dir).await);
    t.note("symlink_metadata to a file", lstat(&to_file).await);
    t.note("read_link to a directory", fs::read_link(&to_dir).await);
    t.note("read_link to a file", fs::read_link(&to_file).await);
    let linked = fs::hard_link(&to_dir, &new).await;
    t.note("hard_link to a directory", linked);
    t.note("hard_link to a file", fs::hard_link(&to_file, &new).await);
    let removed = fs::remove_file(&to_dir).await;
    t.note("remove_file to a directory", removed);
    t.note("remove_dir to a directory", fs::remove_dir(&to_dir).await);
    t.note("what is left", tree(t.root()).await);
}

/// `canonicalize` gives the path that has no link, no dot and no slash to
/// spare in it, for whatever path leads to the same.
async fn canonicalize_resolves_links_and_dots(t: &mut Transcript) {
    let dir = t.path("above/dir");
    fs::create_dir_all(&dir).await.unwrap();
    fs::write(dir.join("file"), "hello").await.unwrap();
    make_link(t, "relative", "above/dir").await;
    make_link(t, "absolute", &dir).await;
    make_link(t, "to_file", "relative/file").await;
    let paths = [
        ("a file", "above/dir/file"),
        ("a link", "relative"),
        ("below a link", "relative/file"),
        ("below a link with an absolute target", "absolute/file"),
        ("a link that leads through a link", "to_file"),
        ("dots and slashes to spare", "above/./dir//../dir/file"),
        ("two dots after a link", "relative/.."),
        ("a dot after a link", "relative/."),
        ("a slash after a directory", "above/dir/"),
    ];
    for (label, path) in paths {
        t.note(label, fs::canonicalize(t.path(path)).await);
    }
}

/// `canonicalize` is for what is there. It fails where a path leads to
/// nothing, and takes no step through a file, not even back out of it.
async fn canonicalize_refuses_what_is_not_there(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    make_link(t, "to_file", "file").await;
    make_link(t, "to_nothing", "nothing").await;
    let paths = [
        ("nothing", "nothing"),
        ("a link to nothing", "to_nothing"),
        ("two dots after nothing", "nothing/.."),
        ("a slash after a file", "file/"),
        ("a dot after a file", "file/."),
        ("two dots after a file", "file/.."),
        ("a slash after a link to a file", "to_file/"),
        ("a name below a link to a file", "to_file/below"),
    ];
    for (label, path) in paths {
        t.note(label, fs::canonicalize(t.path(path)).await);
    }
}

/// `canonicalize` follows a path itself, a name at a time, and asks the
/// system about each path it comes to. Where links lead to a directory
/// whose own path is too long to ask about, it fails, though the short path
/// through the links is found.
async fn canonicalize_gives_no_path_longer_than_the_system_takes(t: &mut Transcript) {
    // Four names of 200 bytes are a target that every filesystem holds.
    // Six links, each to that much below the one before, lead to a
    // directory whose own path is 4824 bytes below the scratch directory.
    let name = "a".repeat(200);
    let mut deeper = format!("{name}/{name}/{name}/{name}");
    for hop in 1..=6 {
        fs::create_dir_all(t.path(&deeper)).await.unwrap();
        make_link(t, &hop.to_string(), &deeper).await;
        deeper = format!("{hop}/{name}/{name}/{name}/{name}");
    }
    let deep = t.path("6");
    t.note("metadata", stat(&deep).await);
    t.note("try_exists", fs::try_exists(&deep).await);
    t.note("canonicalize", fs::canonicalize(&deep).await.map(drop));
}

/// `try_exists` follows links: it is true of what a path leads to, false
/// where it leads to nothing, and an error where it cannot be followed.
async fn try_exists_follows_links(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    let dir = make_dir(t, "dir").await;
    fs::write(dir.join("file"), "hello").await.unwrap();
    make_link(t, "to_file", "file").await;
    make_link(t, "to_dir", "dir").await;
    make_link(t, "to_nothing", "nothing").await;
    let paths = [
        ("a link to a file", "to_file"),
        ("a link to a directory", "to_dir"),
        ("a file below a link to a directory", "to_dir/file"),
        ("a link to nothing", "to_nothing"),
        ("a name below a link to nothing", "to_nothing/below"),
        ("a name below a link to a file", "to_file/below"),
        ("a slash after a link to a file", "to_file/"),
    ];
    for (label, path) in paths {
        t.note(label, fs::try_exists(t.path(path)).await);
    }
}

/// A hard link is one more name for the file, and no name is the first:
/// what is written or permitted by one is read and found by the other.
async fn a_hard_link_is_one_more_name_for_the_file(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let twin = t.path("twin");
    t.note("hard_link", fs::hard_link(&file, &twin).await);
    t.note("symlink_metadata of the new name", lstat(&twin).await);
    let (old, new) = (inode(&file).await, inode(&twin).await);
    t.note("both name one inode", old == new);
    t.note("write by the new name", fs::write(&twin, "changed").await);
    t.note("read by the old one", read(&file).await);
    t.note("set_permissions by the old one", chmod(&file, 0o600).await);
    t.note("what is left", tree(t.root()).await);
}

/// The link count of a file is how many names it has. A hard link adds
/// one and a removal takes one. A symbolic link is no name of the file, and
/// a rename changes a name for another.
async fn the_link_count_of_a_file_is_the_names_it_has(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let (second, third) = (t.path("second"), t.path("third"));
    t.note("a new file", count(&file).await);
    make_link(t, "link", "file").await;
    t.note("with a symbolic link to it", count(&file).await);
    fs::hard_link(&file, &second).await.unwrap();
    t.note("with a hard link", count(&file).await);
    fs::hard_link(&second, &third).await.unwrap();
    t.note("with a third name, made of the second", count(&file).await);
    fs::rename(&third, t.path("moved")).await.unwrap();
    t.note("with the third renamed", count(&file).await);
    fs::remove_file(&file).await.unwrap();
    t.note("with the first name removed", count(&second).await);
}

/// Removing one name of two removes the name: the file is there by the
/// other, and the name is free for another file.
async fn removing_one_name_of_two_leaves_the_file(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let twin = t.path("twin");
    fs::hard_link(&file, &twin).await.unwrap();
    t.note("remove_file", fs::remove_file(&file).await);
    t.note("metadata by the name removed", stat(&file).await);
    t.note("metadata by the other", stat(&twin).await);
    t.note("read by the other", read(&twin).await);
    t.note("write by the name removed", fs::write(&file, "new").await);
    t.note("what is left", tree(t.root()).await);
}

/// `hard_link` takes a file that is there and a name that is not. A
/// directory has the one name it was made with. The name is looked at
/// first: a directory onto a name that is taken fails for the name.
async fn where_a_hard_link_cannot_be_made(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    make_file(t, "other", "other").await;
    make_dir(t, "dir").await;
    make_link(t, "link", "nowhere").await;
    let links = [
        ("of a directory", "dir", "new"),
        ("of nothing", "nothing", "new"),
        ("of a file with a slash after it", "file/", "new"),
        ("onto a file", "file", "other"),
        ("onto itself", "file", "file"),
        ("onto a directory", "file", "dir"),
        ("onto a link to nothing", "file", "link"),
        ("of a directory onto a file", "dir", "file"),
        ("in a directory that is missing", "file", "missing/new"),
        ("below a file", "file", "other/new"),
        ("by a name with a slash after it", "file", "new/"),
    ];
    for (label, original, link) in links {
        t.note(label, fs::hard_link(t.path(original), t.path(link)).await);
    }
    t.note("what is left", tree(t.root()).await);
}

/// A hard link to a symbolic link is that link by another name, not what
/// it leads to. So a link that leads nowhere links as well as any, and a
/// relative target starts at the directory of each name.
async fn a_hard_link_to_a_link_is_the_link_again(t: &mut Transcript) {
    make_file(t, "file", "outer").await;
    let dir = make_dir(t, "dir").await;
    fs::write(dir.join("file"), "inner").await.unwrap();
    let link = make_link(t, "dir/link", "file").await;
    let twin = t.path("twin");
    t.note("hard_link", fs::hard_link(&link, &twin).await);
    t.note("symlink_metadata", lstat(&twin).await);
    let (old, new) = (inode(&link).await, inode(&twin).await);
    t.note("both name one inode", old == new);
    t.note("read_link", fs::read_link(&twin).await);
    t.note("read by the link", read(&link).await);
    t.note("read by its other name", read(&twin).await);
    let lost = make_link(t, "lost", "nothing").await;
    let linked = fs::hard_link(&lost, t.path("lost_too")).await;
    t.note("hard_link to a link to nothing", linked);
    t.note("what is left", tree(t.root()).await);
}

/// A rename onto another name of the same file does nothing, and both
/// names stay. Another file renamed there takes the name and no more: the
/// first file is one name short.
async fn a_rename_onto_another_name_of_the_file_does_nothing(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let twin = t.path("twin");
    fs::hard_link(&file, &twin).await.unwrap();
    t.note("rename onto its twin", fs::rename(&file, &twin).await);
    t.note("what is left", tree(t.root()).await);
    let other = make_file(t, "other", "other").await;
    t.note("rename another onto it", fs::rename(&other, &twin).await);
    t.note("what is left then", tree(t.root()).await);
}

/// A file opens through a link as it does by its name: the handle is on
/// the file, to read, to write and to cut short, and the link stays a link.
async fn a_file_opens_through_a_link(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let link = make_link(t, "link", "file").await;
    let mut options = fs::File::options();
    let mut handle = options.read(true).write(true).open(&link).await.unwrap();
    t.note("metadata of the handle", handle.metadata().await.map(told));
    let mut held = Vec::new();
    let read_to_end = handle.read_to_end(&mut held).await;
    t.note("read", read_to_end.map(|_| Bytes(&held)));
    t.note("write", handle.write_all(b", world").await);
    t.note("flush", handle.flush().await);
    t.note("the file", read(&file).await);
    t.note("create", fs::File::create(&link).await.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// A write through a link is a write to its target. The link is not
/// modified: it reads as it did, and has the time it had.
async fn a_write_through_a_link_leaves_the_link_as_it_was(t: &mut Transcript) {
    let file = make_file(t, "file", "old").await;
    let link = make_link(t, "link", "file").await;
    let (file_was, link_was) = (modified(&file).await, modified(&link).await);
    settle().await;
    t.note("write", fs::write(&link, "new").await);
    t.note("read by the link", read(&link).await);
    t.note("the file is modified", modified(&file).await > file_was);
    t.note("the link is not", modified(&link).await == link_was);
    t.note("what is left", tree(t.root()).await);
}

/// Removing a link removes the link and leaves what it leads to. `remove_file`
/// does it, whatever the link leads to, and so does `remove_dir_all`.
/// `remove_dir` does not: a link to a directory is no directory.
async fn removing_a_link_leaves_what_it_leads_to(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    let dir = make_dir(t, "dir").await;
    fs::write(dir.join("inside"), "inside").await.unwrap();
    let to_file = make_link(t, "to_file", "file").await;
    let to_dir = make_link(t, "to_dir", "dir").await;
    let too = make_link(t, "to_dir_too", "dir").await;
    let removed = fs::remove_dir(&to_dir).await;
    t.note("remove_dir of a link to a directory", removed);
    t.note("remove_file of it", fs::remove_file(&to_dir).await);
    t.note("remove_dir_all of another", fs::remove_dir_all(&too).await);
    let removed = fs::remove_file(&to_file).await;
    t.note("remove_file of a link to a file", removed);
    t.note("what is left", tree(t.root()).await);
}

/// `remove_dir_all` of a link with a slash after it goes through the link.
/// It empties the directory the link leads to, and then fails to remove a
/// link as a directory: both are left.
async fn remove_dir_all_with_a_slash_after_a_link(t: &mut Transcript) {
    fs::create_dir_all(t.path("dir/sub")).await.unwrap();
    fs::write(t.path("dir/sub/file"), "hello").await.unwrap();
    make_link(t, "link", "dir").await;
    t.note("remove_dir_all", fs::remove_dir_all(t.path("link/")).await);
    t.note("what is left", tree(t.root()).await);
}

/// A rename takes a link as it is: it moves the link and not what the link
/// leads to, and a file renamed onto a link takes the place of the link. A
/// link to a directory is no directory to it, with a slash after it or not.
async fn a_rename_takes_a_link_as_it_is(t: &mut Transcript) {
    make_file(t, "file", "hello").await;
    let other = make_file(t, "other", "other").await;
    let (link, moved) = (make_link(t, "link", "file").await, t.path("moved"));
    t.note("rename a link", fs::rename(&link, &moved).await);
    t.note("read_link by the new name", fs::read_link(&moved).await);
    t.note("rename a file onto it", fs::rename(&other, &moved).await);
    make_dir(t, "dir").await;
    make_dir(t, "empty").await;
    make_link(t, "to_dir", "dir").await;
    let renames = [
        ("a directory onto a link to one", "empty", "to_dir"),
        ("that link onto a directory", "to_dir", "empty"),
        ("that link with a slash after it", "to_dir/", "new"),
        ("a directory onto it with a slash", "empty", "to_dir/"),
    ];
    for (label, from, to) in renames {
        t.note(label, fs::rename(t.path(from), t.path(to)).await);
    }
    t.note("what is left", tree(t.root()).await);
}

/// `set_permissions` goes through a link to the file. A link has no
/// permissions to set: it keeps every one, and one that leads nowhere has
/// nothing to set them on.
async fn set_permissions_goes_through_a_link(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let link = make_link(t, "link", "file").await;
    t.note("set_permissions", chmod(&link, 0o600).await);
    t.note("the file", lstat(&file).await);
    t.note("the link", lstat(&link).await);
    let lost = make_link(t, "lost", "nothing").await;
    t.note("through a link to nothing", chmod(&lost, 0o600).await);
    t.note("that link", lstat(&lost).await);
}

/// A link has every permission and grants none. What it leads to is
/// reached only as that allows, and as the directories on the way to it do.
async fn a_link_grants_nothing_that_its_target_denies(t: &mut Transcript) {
    let dir = make_dir(t, "dir").await;
    let file = dir.join("file");
    fs::write(&file, "hello").await.unwrap();
    let link = make_link(t, "link", "dir/file").await;
    chmod(&file, 0o000).await.unwrap();
    t.note("the link", lstat(&link).await);
    t.note("read, the file at 000", read(&link).await);
    chmod(&file, 0o644).await.unwrap();
    chmod(&dir, 0o600).await.unwrap();
    t.note("read, its directory at 600", read(&link).await);
    t.note("metadata", stat(&link).await);
    t.note("try_exists", fs::try_exists(&link).await);
    t.note("canonicalize", fs::canonicalize(&link).await);
    t.note("symlink_metadata", lstat(&link).await);
    t.note("read_link", fs::read_link(&link).await);
    chmod(&dir, 0o755).await.unwrap();
}

/// A link is a name in a directory, and is made only where the directory
/// takes writes. The directory of the file that a hard link names is not
/// written.
async fn a_link_is_made_only_in_a_directory_that_takes_writes(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let closed = make_dir(t, "closed").await;
    let (inside, out) = (closed.join("inside"), t.path("out"));
    fs::write(&inside, "inside").await.unwrap();
    chmod(&closed, 0o555).await.unwrap();
    let (link, twin) = (closed.join("link"), closed.join("twin"));
    t.note("symlink in it", fs::symlink("target", &link).await);
    t.note("hard_link into it", fs::hard_link(&file, &twin).await);
    t.note("hard_link out of it", fs::hard_link(&inside, &out).await);
    chmod(&closed, 0o755).await.unwrap();
    t.note("what is left", tree(t.root()).await);
}

/// Tokio hands the making of a link to a thread. A link asked for while
/// the thread is busy is not there yet, and it is made once the thread is
/// free, with nothing waiting for it.
async fn a_link_is_made_by_the_thread(t: &mut Transcript) {
    let file = make_file(t, "file", "hello").await;
    let (soft, hard) = (t.path("soft"), t.path("hard"));
    let held = Held::thread();
    let mut symlink = task::spawn(fs::symlink("file", &soft));
    let mut hard_link = task::spawn(fs::hard_link(&file, &hard));
    t.note("symlink, polled once", symlink.poll());
    t.note("hard_link, polled once", hard_link.poll());
    t.note("the symbolic link is there", std_fs::exists(&soft));
    t.note("the hard link is there", std_fs::exists(&hard));
    drop((symlink, hard_link));
    held.release().await;
    t.note("what is left", tree(t.root()).await);
}

cases!(
    read_link_tells_the_target_as_it_was_written,
    metadata_follows_a_link_and_symlink_metadata_does_not,
    a_link_to_nothing_is_there_and_leads_nowhere,
    creating_through_a_link_to_nothing,
    where_a_link_cannot_be_made,
    a_link_that_leads_to_itself,
    a_chain_of_links_is_followed_to_its_end,
    forty_links_are_followed_and_no_more,
    a_link_to_a_directory_stands_for_it,
    a_relative_target_starts_where_the_link_is,
    a_slash_after_a_link_follows_it,
    canonicalize_resolves_links_and_dots,
    canonicalize_refuses_what_is_not_there,
    canonicalize_gives_no_path_longer_than_the_system_takes,
    try_exists_follows_links,
    a_hard_link_is_one_more_name_for_the_file,
    the_link_count_of_a_file_is_the_names_it_has,
    removing_one_name_of_two_leaves_the_file,
    where_a_hard_link_cannot_be_made,
    a_hard_link_to_a_link_is_the_link_again,
    a_rename_onto_another_name_of_the_file_does_nothing,
    a_file_opens_through_a_link,
    a_write_through_a_link_leaves_the_link_as_it_was,
    removing_a_link_leaves_what_it_leads_to,
    remove_dir_all_with_a_slash_after_a_link,
    a_rename_takes_a_link_as_it_is,
    set_permissions_goes_through_a_link,
    a_link_grants_nothing_that_its_target_denies,
    a_link_is_made_only_in_a_directory_that_takes_writes,
    #[one_thread]
    a_link_is_made_by_the_thread,
);
