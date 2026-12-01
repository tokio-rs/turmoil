use super::*;
use libc::{O_APPEND, O_CREAT, O_DIRECTORY, O_DSYNC, O_EXCL, O_NOFOLLOW};
use libc::{O_PATH, O_RDWR, O_SYNC, O_TMPFILE, O_TRUNC, O_WRONLY};
use std::io::{self, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_test::task;

/// A way to set one option of `OpenOptions`.
type Set = fn(&mut fs::OpenOptions, bool) -> &mut fs::OpenOptions;

/// The options, the three accesses first, in the order that names a
/// combination of them.
const OPTIONS: [(&str, Set); 6] = [
    ("read", fs::OpenOptions::read),
    ("write", fs::OpenOptions::write),
    ("append", fs::OpenOptions::append),
    ("truncate", fs::OpenOptions::truncate),
    ("create", fs::OpenOptions::create),
    ("create_new", fs::OpenOptions::create_new),
];

/// Every combination of the options, each with the names of those it sets.
fn combinations() -> impl Iterator<Item = (String, fs::OpenOptions)> {
    (0..1u32 << OPTIONS.len()).map(|bits| {
        let mut options = fs::OpenOptions::new();
        let mut names = Vec::new();
        for (bit, (name, set)) in OPTIONS.iter().enumerate() {
            if (bits >> bit) & 1 == 1 {
                set(&mut options, true);
                names.push(*name);
            }
        }
        let name = match names.is_empty() {
            true => "nothing".to_owned(),
            false => names.join("+"),
        };
        (name, options)
    })
}

/// A directory of its own for one combination: what the open leaves there
/// is its doing alone.
async fn room(t: &Transcript, name: &str) -> PathBuf {
    let dir = t.path(name);
    fs::create_dir(&dir).await.unwrap();
    dir
}

/// Writes `bytes` through `file` and flushes. Tokio hands a write to a
/// thread, so it is the flush that tells of a handle that takes none.
async fn write_through(file: &mut fs::File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes).await?;
    file.flush().await
}

/// What `file` reads, from its start to its end.
async fn read_back(file: &mut fs::File) -> io::Result<Bytes<Vec<u8>>> {
    file.rewind().await?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).await?;
    Ok(Bytes(bytes))
}

/// The mode of what is at `path`, with the bits that tell its type.
async fn mode(path: impl AsRef<Path>) -> io::Result<Octal> {
    let meta = fs::metadata(path).await?;
    Ok(Octal(meta.mode()))
}

/// A file, a directory, and a symlink to each and to nothing: what an open
/// may tell apart.
async fn kinds(t: &Transcript) {
    fs::write(t.path("file"), "old").await.unwrap();
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), "old").await.unwrap();
    for target in ["file", "dir", "none"] {
        let link = t.path(format!("to-{target}"));
        fs::symlink(target, link).await.unwrap();
    }
}

/// Each combination of the options on a file that is there: `truncate`
/// empties it, `create_new` refuses it, and what `std` refuses leaves it be.
async fn every_combination_on_an_existing_file(t: &mut Transcript) {
    for (name, options) in combinations() {
        let dir = room(t, &name).await;
        fs::write(dir.join("file"), "old").await.unwrap();
        let opened = options.open(dir.join("file")).await;
        t.note(&name, (opened.map(drop), tree(&dir).await));
    }
}

/// Each combination on a path that nothing has: `create` and `create_new`
/// make an empty file there, with the usual mode, and nothing else does.
async fn every_combination_on_a_missing_path(t: &mut Transcript) {
    for (name, options) in combinations() {
        let dir = room(t, &name).await;
        let opened = options.open(dir.join("file")).await;
        t.note(&name, (opened.map(drop), tree(&dir).await));
    }
}

/// Each combination on a directory: it opens to read alone. Any way to
/// write to it is refused, and `create_new` finds its name taken.
async fn every_combination_on_a_directory(t: &mut Transcript) {
    for (name, options) in combinations() {
        let dir = room(t, &name).await;
        fs::create_dir(dir.join("dir")).await.unwrap();
        fs::write(dir.join("dir/file"), "old").await.unwrap();
        let opened = options.open(dir.join("dir")).await;
        t.note(&name, (opened.map(drop), tree(&dir).await));
    }
}

/// What the handle of each combination that opens the file reads: the file
/// as the open left it, if the options say `read`.
async fn what_each_combination_reads_of_an_existing_file(t: &mut Transcript) {
    let path = t.path("file");
    for (name, options) in combinations() {
        fs::write(&path, "old").await.unwrap();
        let Ok(mut file) = options.open(&path).await else {
            continue;
        };
        t.note(&name, read_back(&mut file).await);
    }
}

/// Where each combination that opens the file writes: at its start, or at
/// its end with `append`. A handle that only reads takes no write.
async fn where_each_combination_writes_in_an_existing_file(t: &mut Transcript) {
    let path = t.path("file");
    for (name, options) in combinations() {
        fs::write(&path, "old").await.unwrap();
        let Ok(mut file) = options.open(&path).await else {
            continue;
        };
        let wrote = write_through(&mut file, b"W").await;
        t.note(&name, (wrote, fs::read(&path).await.map(Bytes)));
    }
}

/// The handle of each combination that makes a file takes a write, and
/// reads it back if the options say `read`.
async fn what_each_combination_does_with_a_new_file(t: &mut Transcript) {
    for (name, options) in combinations() {
        let Ok(mut file) = options.open(t.path(&name)).await else {
            continue;
        };
        let wrote = write_through(&mut file, b"W").await;
        t.note(&name, (wrote, read_back(&mut file).await));
    }
}

/// `File::open` opens to read and for nothing else: a file, and a directory
/// as well. It makes nothing where nothing is.
async fn file_open_opens_to_read_alone(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, "old").await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("read", read_back(&mut file).await);
    t.note("write", write_through(&mut file, b"W").await);
    t.note("a directory", fs::File::open(t.root()).await.map(drop));
    let missing = fs::File::open(t.path("missing")).await;
    t.note("a missing path", missing.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// `File::create` opens to write and for nothing else. It makes the file,
/// or empties the one that is there, under every name that it has.
async fn file_create_makes_a_file_or_empties_it(t: &mut Transcript) {
    let (path, link) = (t.path("file"), t.path("link"));
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("what it makes", tree(t.root()).await);
    t.note("write", write_through(&mut file, b"new").await);
    t.note("read", read_back(&mut file).await);
    fs::hard_link(&path, &link).await.unwrap();
    t.note("with a second name", tree(t.root()).await);
    t.note("create it again", fs::File::create(&path).await.map(drop));
    let below = fs::File::create(t.path("missing/file")).await;
    t.note("create below a directory that is missing", below.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// `File::create_new` makes a file to read and to write, and takes no name
/// that is there, were it that of a symlink to nothing.
async fn file_create_new_takes_no_name_that_is_there(t: &mut Transcript) {
    let mut file = fs::File::create_new(t.path("new")).await.unwrap();
    t.note("write", write_through(&mut file, b"new").await);
    t.note("read back", read_back(&mut file).await);
    kinds(t).await;
    for name in ["new", "file", "dir", "to-file", "to-none"] {
        t.note(name, fs::File::create_new(t.path(name)).await.map(drop));
    }
    t.note("what is left", tree(t.root()).await);
}

/// Options are a value: one set opens file after file, a clone opens as
/// they did when it was made, and what is set can be set again.
async fn one_set_of_options_opens_file_after_file(t: &mut Transcript) {
    let (a, b) = (t.path("a"), t.path("b"));
    let mut options = fs::File::options();
    t.note("with nothing set", options.open(&a).await.map(drop));
    options.write(true).create_new(true);
    t.note("a", options.open(&a).await.map(drop));
    t.note("b", options.open(&b).await.map(drop));
    t.note("a again", options.open(&a).await.map(drop));
    let clone = options.clone();
    options.create_new(false);
    t.note("a, without create_new", options.open(&a).await.map(drop));
    t.note("a, by a clone from before", clone.open(&a).await.map(drop));
    options.custom_flags(O_DIRECTORY);
    t.note("a, with O_DIRECTORY", options.open(&a).await.map(drop));
    options.custom_flags(O_NOFOLLOW);
    t.note("a, with O_NOFOLLOW", options.open(&a).await.map(drop));
    let blank = fs::OpenOptions::default();
    t.note("a, by the default", blank.open(&a).await.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// Options made from those of `std` open as those would: with their access,
/// their mode and their custom flags.
async fn options_from_those_of_std(t: &mut Transcript) {
    let path = t.path("file");
    let mut plain = std_fs::OpenOptions::new();
    plain.read(true).write(true).create(true);
    plain.mode(0o600).custom_flags(O_EXCL);
    let options = fs::OpenOptions::from(plain);
    let mut file = options.open(&path).await.unwrap();
    t.note("write", write_through(&mut file, b"new").await);
    t.note("read back", read_back(&mut file).await);
    t.note("open again", options.open(&path).await.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// `mode` is the mode of a file that the open makes, less the umask of 022.
/// The bits above the permissions stay, and what is no bit of a mode goes.
async fn mode_is_the_mode_of_a_new_file_less_the_umask(t: &mut Transcript) {
    for bits in [0o666, 0o600, 0o777, 0, 0o4755, 0o2755, 0o1644, 0o40700] {
        let path = t.path(format!("{bits:o}"));
        let mut options = fs::File::options();
        options.write(true).create_new(true).mode(bits);
        let made = options.open(&path).await.map(drop);
        t.note(&format!("mode {bits:o}"), made.and(mode(&path).await));
    }
}

/// The mode is for the file that an open makes. A file that is there keeps
/// the mode it has, whether the open empties it or not.
async fn mode_leaves_a_file_that_is_there_alone(t: &mut Transcript) {
    let path = t.path("file");
    let mut options = fs::File::options();
    options.write(true).create(true).mode(0o600);
    let mut file = options.open(&path).await.unwrap();
    write_through(&mut file, b"old").await.unwrap();
    t.note("made with mode 600", tree(t.root()).await);
    options.mode(0o666);
    t.note("opened with mode 666", options.open(&path).await.map(drop));
    t.note("what is left", tree(t.root()).await);
    options.truncate(true);
    t.note("emptied with mode 666", options.open(&path).await.map(drop));
    t.note("what is left then", tree(t.root()).await);
}

/// Every open but the one that makes a file is held to its mode, and one
/// that the mode refuses leaves the file as it was.
async fn an_open_is_held_to_the_mode_of_the_file(t: &mut Transcript) {
    for bits in [0o444, 0o200, 0] {
        let path = t.path(format!("{bits:o}"));
        let mut options = fs::File::options();
        options.read(true).write(true).create_new(true).mode(bits);
        let mut file = options.open(&path).await.unwrap();
        let wrote = write_through(&mut file, b"new").await;
        let made = (wrote, read_back(&mut file).await);
        t.note(&format!("mode {bits:o}, by the handle that made it"), made);
        let read = fs::File::open(&path).await;
        t.note(&format!("mode {bits:o}, to read"), read.map(drop));
        let write = fs::File::options().write(true).open(&path).await;
        t.note(&format!("mode {bits:o}, to write"), write.map(drop));
        let emptied = fs::File::create(&path).await;
        t.note(&format!("mode {bits:o}, to create over"), emptied.map(drop));
        let meta = fs::metadata(&path).await;
        let len = meta.map(|meta| meta.len());
        t.note(&format!("mode {bits:o}, its length then"), len);
    }
}

/// An open that empties a file clears its setuid and setgid bits, unless
/// it is root who opens it. An open that changes nothing leaves them.
async fn an_open_that_empties_a_file_clears_its_setuid_bits(t: &mut Transcript) {
    let path = t.path("file");
    let mut options = fs::File::options();
    options.write(true).create_new(true).mode(0o6755);
    let made = options.open(&path).await.map(drop);
    t.note("made with mode 6755", made.and(mode(&path).await));
    options.create_new(false);
    let opened = options.open(&path).await.map(drop);
    t.note("opened to write", opened.and(mode(&path).await));
    options.truncate(true);
    let emptied = options.open(&path).await.map(drop);
    t.note("opened to be emptied", emptied.and(mode(&path).await));
}

/// `O_NOFOLLOW` opens no symlink, wherever it leads, unless a slash comes
/// after its name. A symlink on the way to the last name is followed.
async fn o_nofollow_refuses_a_symlink(t: &mut Transcript) {
    kinds(t).await;
    let mut options = fs::File::options();
    options.read(true).custom_flags(O_NOFOLLOW);
    for name in ["file", "dir", "to-file", "to-dir", "to-none", "missing"] {
        t.note(name, options.open(t.path(name)).await.map(drop));
    }
    for name in ["to-dir/file", "to-dir/", "to-file/"] {
        t.note(name, options.open(t.path(name)).await.map(drop));
    }
    options.write(true).create(true);
    let created = options.open(t.path("to-none")).await;
    t.note("to-none, to create", created.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// `O_DIRECTORY` opens a directory, by its name or through a symlink, and
/// nothing else. A symlink that is not to be followed is no directory: an
/// older kernel may say `ELOOP` of it, as `std` notes in `remove_dir_all`.
async fn o_directory_opens_only_a_directory(t: &mut Transcript) {
    kinds(t).await;
    let mut options = fs::File::options();
    options.read(true).custom_flags(O_DIRECTORY);
    for name in ["dir", "to-dir", "file", "to-file", "to-none", "missing"] {
        t.note(name, options.open(t.path(name)).await.map(drop));
    }
    options.custom_flags(O_DIRECTORY | O_NOFOLLOW);
    for name in ["dir", "to-dir", "to-file"] {
        let opened = options.open(t.path(name)).await;
        t.note(&format!("{name}, not followed"), opened.map(drop));
    }
    options.write(true).custom_flags(O_DIRECTORY);
    for name in ["dir", "file"] {
        let opened = options.open(t.path(name)).await;
        t.note(&format!("{name}, to write"), opened.map(drop));
    }
}

/// No open makes a directory: since Linux 6.4, `O_DIRECTORY` with a create
/// is refused whatever is at the path, and makes nothing.
async fn o_directory_with_a_create_is_refused(t: &mut Transcript) {
    fs::write(t.path("file"), "old").await.unwrap();
    fs::create_dir(t.path("dir")).await.unwrap();
    let mut options = fs::File::options();
    options.write(true).create(true).custom_flags(O_DIRECTORY);
    for name in ["dir", "file", "missing"] {
        t.note(name, options.open(t.path(name)).await.map(drop));
    }
    options.create_new(true);
    let exclusive = options.open(t.path("missing")).await;
    t.note("missing, with create_new", exclusive.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// `O_EXCL` makes a create exclusive, as `create_new` does: no name that is
/// there will do. Without a create it changes nothing: that is what Linux
/// does with a file, where `open(2)` leaves it undefined.
async fn o_excl_makes_a_create_exclusive(t: &mut Transcript) {
    kinds(t).await;
    let mut options = fs::File::options();
    options.write(true).create(true).custom_flags(O_EXCL);
    for name in ["new", "file", "dir", "to-file", "to-none"] {
        t.note(name, options.open(t.path(name)).await.map(drop));
    }
    options.create(false);
    for name in ["file", "missing"] {
        let opened = options.open(t.path(name)).await;
        t.note(&format!("{name}, with no create"), opened.map(drop));
    }
    options.custom_flags(O_CREAT | O_EXCL);
    for name in ["other", "file"] {
        let opened = options.open(t.path(name)).await;
        t.note(&format!("{name}, with O_CREAT"), opened.map(drop));
    }
    t.note("what is left", tree(t.root()).await);
}

/// `O_TRUNC` empties a file for any access, where the option `truncate`
/// wants the options to write and not to append. For an open to read that
/// is what Linux does, where `open(2)` leaves it unspecified.
async fn o_trunc_empties_a_file_for_any_access(t: &mut Transcript) {
    let path = t.path("file");
    for (access, set) in &OPTIONS[..3] {
        fs::write(&path, "old").await.unwrap();
        let mut options = fs::File::options();
        set(&mut options, true).custom_flags(O_TRUNC);
        let opened = options.open(&path).await;
        t.note(access, (opened.map(drop), fs::read(&path).await.map(Bytes)));
    }
    let mut options = fs::File::options();
    options.read(true).custom_flags(O_TRUNC);
    t.note("a directory", options.open(t.root()).await.map(drop));
    let missing = options.open(t.path("missing")).await;
    t.note("a missing path", missing.map(drop));
}

/// `O_APPEND` among the custom flags makes a handle append, as the option
/// does: a write goes to the end of the file, wherever the cursor is.
async fn o_append_sends_a_write_to_the_end(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, "old").await.unwrap();
    let mut options = fs::File::options();
    options.write(true).custom_flags(O_APPEND);
    let mut file = options.open(&path).await.unwrap();
    t.note("write", write_through(&mut file, b"W").await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    t.note("seek to the start", file.seek(SeekFrom::Start(0)).await);
    t.note("write there", write_through(&mut file, b"X").await);
    t.note("the file then", fs::read(&path).await.map(Bytes));
    options.write(false).read(true);
    let mut file = options.open(&path).await.unwrap();
    t.note("a handle that only reads", read_back(&mut file).await);
}

/// `O_SYNC` and `O_DSYNC` say when a write is safe on the disk, which no
/// program sees: the handle writes and reads as any other.
async fn o_sync_and_o_dsync_write_as_any_other(t: &mut Transcript) {
    for (name, flag) in [("O_SYNC", O_SYNC), ("O_DSYNC", O_DSYNC)] {
        let mut options = fs::File::options();
        options.read(true).write(true).create_new(true);
        options.custom_flags(flag);
        let mut file = options.open(t.path(name)).await.unwrap();
        let wrote = write_through(&mut file, b"new").await;
        t.note(name, (wrote, read_back(&mut file).await));
    }
    t.note("what is left", tree(t.root()).await);
}

/// The custom flags are no way to another access: `std` takes the bits of
/// the access mode out of them.
async fn custom_flags_leave_the_access_alone(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, "old").await.unwrap();
    let mut options = fs::File::options();
    options.read(true).custom_flags(O_RDWR);
    let mut file = options.open(&path).await.unwrap();
    let wrote = write_through(&mut file, b"W").await;
    t.note("read with O_RDWR, to write", wrote);
    options.custom_flags(O_WRONLY);
    let mut file = options.open(&path).await.unwrap();
    t.note("read with O_WRONLY, to read", read_back(&mut file).await);
    options.read(false).write(true).custom_flags(O_RDWR);
    let mut file = options.open(&path).await.unwrap();
    t.note("write with O_RDWR, to read", read_back(&mut file).await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `O_PATH` opens a place in the tree, were it that of a symlink, and not
/// the file there: the handle tells its metadata and reads and writes nothing.
async fn o_path_opens_a_place_and_no_file(t: &mut Transcript) {
    kinds(t).await;
    let path = t.path("file");
    let mut options = fs::File::options();
    options.read(true).write(true).custom_flags(O_PATH);
    let mut file = options.open(&path).await.unwrap();
    let meta = file.metadata().await;
    t.note("the length", meta.map(|meta| meta.len()));
    let mut bytes = Vec::new();
    let read = file.read_to_end(&mut bytes).await;
    t.note("read", read.map(|_| Bytes(bytes)));
    t.note("write", write_through(&mut file, b"W").await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    options.custom_flags(O_PATH | O_NOFOLLOW);
    let meta = match options.open(t.path("to-file")).await {
        Ok(link) => link.metadata().await,
        Err(error) => Err(error),
    };
    let is_symlink = meta.map(|meta| meta.is_symlink());
    t.note("to-file, not followed, is a symlink", is_symlink);
}

/// `O_TMPFILE` makes a file that has no name in the directory it opens, for
/// options that write: the handle reads and writes, and the directory lists
/// nothing. That takes a filesystem with such files: one without refuses
/// with `EOPNOTSUPP`.
async fn o_tmpfile_makes_a_file_with_no_name(t: &mut Transcript) {
    let mut options = fs::File::options();
    options.read(true).custom_flags(O_TMPFILE);
    t.note("to read alone", options.open(t.root()).await.map(drop));
    let mut opened = options.write(true).open(t.root()).await;
    t.note("to read and write", opened.as_ref().map(|_| ()));
    if let Ok(file) = &mut opened {
        t.note("write", write_through(file, b"new").await);
        t.note("read back", read_back(file).await);
        let meta = file.metadata().await;
        t.note("its names", meta.map(|meta| meta.nlink()));
    }
    t.note("what the directory lists", names(t.root()).await);
}

/// An open follows a symlink to the file it names: that file is written and
/// emptied, and the link stays. Only `create_new` refuses the link.
async fn an_open_goes_through_a_symlink(t: &mut Transcript) {
    let (path, link) = (t.path("file"), t.path("link"));
    fs::write(&path, "old").await.unwrap();
    fs::symlink("file", &link).await.unwrap();
    let mut options = fs::File::options();
    let mut file = options.read(true).write(true).open(&link).await.unwrap();
    t.note("write", write_through(&mut file, b"W").await);
    t.note("read back", read_back(&mut file).await);
    t.note("what is left", tree(t.root()).await);
    t.note("create", fs::File::create(&link).await.map(drop));
    t.note("create_new", fs::File::create_new(&link).await.map(drop));
    t.note("what is left then", tree(t.root()).await);
}

/// A symlink to a directory opens as the directory does: to read alone. A
/// file made by a path through the link is in the directory.
async fn a_symlink_to_a_directory_opens_as_the_directory(t: &mut Transcript) {
    let link = t.path("link");
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::symlink("dir", &link).await.unwrap();
    t.note("open", fs::File::open(&link).await.map(drop));
    let write = fs::File::options().write(true).open(&link).await;
    t.note("open to write", write.map(drop));
    t.note("create", fs::File::create(&link).await.map(drop));
    t.note("create_new", fs::File::create_new(&link).await.map(drop));
    let below = fs::File::create(link.join("file")).await;
    t.note("create a file below it", below.map(drop));
    t.note("what is left", tree(t.root()).await);
}

/// A symlink to nothing opens as the path it names: nothing opens, and a
/// create makes the file there. Only `create_new` refuses the link.
async fn an_open_through_a_dangling_symlink(t: &mut Transcript) {
    let link = t.path("link");
    fs::symlink("target", &link).await.unwrap();
    t.note("open", fs::File::open(&link).await.map(drop));
    let write = fs::File::options().write(true).open(&link).await;
    t.note("open to write", write.map(drop));
    t.note("create_new", fs::File::create_new(&link).await.map(drop));
    t.note("what is left", tree(t.root()).await);
    t.note("create", fs::File::create(&link).await.map(drop));
    let (far, whole) = (t.path("far"), t.path("whole"));
    fs::symlink("missing/target", &far).await.unwrap();
    fs::symlink(t.path("other"), &whole).await.unwrap();
    let far = fs::File::create(&far).await;
    t.note("create below a directory that is missing", far.map(drop));
    let whole = fs::File::create(&whole).await;
    t.note("create by a link to a whole path", whole.map(drop));
    t.note("what is left then", tree(t.root()).await);
}

/// Tokio opens a file on a thread: an open that waits for the thread has
/// made nothing yet, and makes its file later with nobody waiting for it.
async fn an_open_is_made_by_a_thread(t: &mut Transcript) {
    let path = t.path("file");
    let held = Held::thread();
    let mut open = task::spawn(fs::File::create(&path));
    let polled = open.poll().map(|opened| opened.map(drop));
    t.note("create, polled once", polled);
    t.note("the file is there", std_fs::exists(&path));
    drop(open);
    held.release().await;
    t.note("what is left once the thread is free", tree(t.root()).await);
}

cases!(
    every_combination_on_an_existing_file,
    every_combination_on_a_missing_path,
    every_combination_on_a_directory,
    what_each_combination_reads_of_an_existing_file,
    where_each_combination_writes_in_an_existing_file,
    what_each_combination_does_with_a_new_file,
    file_open_opens_to_read_alone,
    file_create_makes_a_file_or_empties_it,
    file_create_new_takes_no_name_that_is_there,
    one_set_of_options_opens_file_after_file,
    options_from_those_of_std,
    mode_is_the_mode_of_a_new_file_less_the_umask,
    mode_leaves_a_file_that_is_there_alone,
    an_open_is_held_to_the_mode_of_the_file,
    an_open_that_empties_a_file_clears_its_setuid_bits,
    o_nofollow_refuses_a_symlink,
    o_directory_opens_only_a_directory,
    o_directory_with_a_create_is_refused,
    o_excl_makes_a_create_exclusive,
    o_trunc_empties_a_file_for_any_access,
    o_append_sends_a_write_to_the_end,
    o_sync_and_o_dsync_write_as_any_other,
    custom_flags_leave_the_access_alone,
    o_path_opens_a_place_and_no_file,
    o_tmpfile_makes_a_file_with_no_name,
    an_open_goes_through_a_symlink,
    a_symlink_to_a_directory_opens_as_the_directory,
    an_open_through_a_dangling_symlink,
    #[one_thread]
    an_open_is_made_by_a_thread,
);
