use super::*;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What a path names: one of these, for anything there is.
type Kind = Vec<&'static str>;

/// The names of the flags that are set.
fn named(flags: &[(bool, &'static str)]) -> Kind {
    let set = flags.iter().filter(|(set, _)| *set);
    set.map(|(_, name)| *name).collect()
}

/// What `meta` is the metadata of, going by its own flags.
fn kind(meta: &Metadata) -> Kind {
    let flags = [
        (meta.is_file(), "file"),
        (meta.is_dir(), "directory"),
        (meta.is_symlink(), "link"),
    ];
    named(&flags)
}

/// What the metadata is of, if there is any.
fn kind_of(meta: io::Result<Metadata>) -> io::Result<Kind> {
    meta.map(|meta| kind(&meta))
}

/// What `file_type` is the type of, out of all that Unix has.
fn type_of(file_type: FileType) -> Kind {
    let device = file_type.is_block_device() || file_type.is_char_device();
    let flags = [
        (file_type.is_file(), "file"),
        (file_type.is_dir(), "directory"),
        (file_type.is_symlink(), "link"),
        (file_type.is_fifo(), "pipe"),
        (file_type.is_socket(), "socket"),
        (device, "device"),
    ];
    named(&flags)
}

/// The mode of what is at `path`: the bits of its type, and below them
/// those of its permissions. A link is not followed.
async fn mode(path: impl AsRef<Path>) -> io::Result<Octal> {
    let meta = fs::symlink_metadata(path).await?;
    Ok(Octal(meta.permissions().mode()))
}

/// Sets the permissions of what `path` leads to.
async fn set_mode(path: &Path, bits: u32) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(bits)).await
}

/// How long the file at `path` is.
async fn len(path: &Path) -> io::Result<u64> {
    Ok(fs::metadata(path).await?.len())
}

/// How many links what is at `path` has. A link is not followed.
async fn links(path: &Path) -> io::Result<u64> {
    Ok(fs::symlink_metadata(path).await?.nlink())
}

/// Opens the file at `path` to append.
async fn open_to_append(path: &Path) -> fs::File {
    let mut options = fs::File::options();
    options.append(true).open(path).await.unwrap()
}

/// The time that many seconds and nanoseconds after the epoch.
fn at(secs: u64, nanos: u32) -> SystemTime {
    UNIX_EPOCH + Duration::new(secs, nanos)
}

/// Whether `meta` has its file modified at `time`, to the nanosecond.
fn modified_at(meta: &Metadata, time: SystemTime) -> io::Result<bool> {
    meta.modified().map(|modified| modified == time)
}

/// When `meta` has its file accessed and when modified, each in seconds
/// and nanoseconds since the epoch. These are for times that a case set.
fn stamps(meta: &Metadata) -> ((i64, i64), (i64, i64)) {
    let accessed = (meta.atime(), meta.atime_nsec());
    (accessed, (meta.mtime(), meta.mtime_nsec()))
}

/// The times of a path that move by themselves: when it was modified, and
/// when it last changed in any way.
type Times = (SystemTime, (i64, i64));

/// The times of what is at `path`, as they are now. A link is not followed.
async fn times(path: &Path) -> Times {
    let meta = fs::symlink_metadata(path).await.unwrap();
    (meta.modified().unwrap(), (meta.ctime(), meta.ctime_nsec()))
}

/// The times of a path, as they were when a case last looked. A link is
/// not followed.
struct Watch {
    path: PathBuf,
    seen: Times,
}

impl Watch {
    /// Looks at the times of `path`, and lets the clock move on: what
    /// changes the path next does so at a later time.
    async fn new(path: &Path) -> Self {
        let (path, seen) = (path.to_owned(), times(path).await);
        settle().await;
        Self { path, seen }
    }

    /// Whether the path was modified, and whether it changed, since the
    /// last look. The clock moves on again.
    async fn turned(&mut self) -> (bool, bool) {
        let (modified, changed) = times(&self.path).await;
        let turned = (modified > self.seen.0, changed > self.seen.1);
        self.seen = (modified, changed);
        settle().await;
        turned
    }

    /// Whether the path was modified since the last look.
    async fn moved(&mut self) -> bool {
        self.turned().await.0
    }
}

/// Metadata tells a file from a directory, by its flags and by its file
/// type, and has the bits of the type in the mode, above the permissions.
/// The permissions hold those bits too, and compare by them.
async fn metadata_tells_a_file_from_a_directory(t: &mut Transcript) {
    let (file, dir) = (t.path("file"), t.path("dir"));
    fs::write(&file, b"hello").await.unwrap();
    fs::create_dir(&dir).await.unwrap();
    let of_file = fs::metadata(&file).await.unwrap();
    t.note("a file", kind(&of_file));
    t.note("its file type", type_of(of_file.file_type()));
    t.note("its length", of_file.len());
    t.note("its mode", Octal(of_file.mode()));
    let permissions = of_file.permissions();
    let bare = permissions == Permissions::from_mode(0o644);
    t.note("its permissions are those of mode 644", bare);
    let typed = permissions == Permissions::from_mode(0o100644);
    t.note("its permissions are those of mode 100644", typed);
    let of_dir = fs::metadata(&dir).await.unwrap();
    t.note("a directory", kind(&of_dir));
    t.note("its file type", type_of(of_dir.file_type()));
    t.note("its mode", Octal(of_dir.mode()));
    let same = of_file.file_type() == of_dir.file_type();
    t.note("the one file type is the other", same);
    let slashed = fs::metadata(t.path("dir/")).await;
    t.note("a directory by a slash after it", kind_of(slashed));
    let own = fs::symlink_metadata(&file).await;
    t.note("a file by symlink_metadata", kind_of(own));
}

/// `metadata` tells of what a link leads to, and fails where it leads
/// nowhere. `symlink_metadata` tells of the link: as long as the path it
/// holds, with every permission bit. After a slash, it follows the link.
async fn metadata_follows_a_link_and_symlink_metadata_does_not(t: &mut Transcript) {
    fs::write(t.path("file"), b"hello").await.unwrap();
    fs::create_dir(t.path("dir")).await.unwrap();
    let links = [
        ("a link to a file", "to-file", "file"),
        ("a link to a directory", "to-dir", "dir"),
        ("a link to nothing", "to-nothing", "nothing"),
        ("a link to itself", "loop", "loop"),
    ];
    for (label, name, target) in links {
        let link = t.path(name);
        fs::symlink(target, &link).await.unwrap();
        t.note(label, kind_of(fs::metadata(&link).await));
        let own = fs::symlink_metadata(&link).await.unwrap();
        t.note("by symlink_metadata", type_of(own.file_type()));
        let shape = (own.len(), Octal(own.mode()), own.nlink());
        t.note("its length, mode and links", shape);
    }
    let through = len(&t.path("to-file")).await;
    t.note("the length by a link to a file", through);
    for name in ["to-file/", "to-dir/"] {
        let own = fs::symlink_metadata(t.path(name)).await;
        t.note(&format!("{name} by symlink_metadata"), kind_of(own));
    }
}

/// Neither function tells of a path that names nothing. The path is not
/// found, or leads through a file, which is not a directory.
async fn metadata_of_what_is_not_there(t: &mut Transcript) {
    fs::write(t.path("file"), b"hello").await.unwrap();
    let paths = [
        ("a name that nothing has", "nothing"),
        ("a name below a file", "file/below"),
        ("a file with a slash after it", "file/"),
    ];
    for (label, below) in paths {
        let path = t.path(below);
        t.note(label, kind_of(fs::metadata(&path).await));
        let own = fs::symlink_metadata(&path).await;
        t.note("by symlink_metadata", kind_of(own));
    }
}

/// A handle tells the metadata of the file it has open, as the path does,
/// and goes on telling of that file when the path names another. Opened
/// by a link, it tells of the file that the link led to.
async fn a_handle_tells_the_metadata_of_its_file(t: &mut Transcript) {
    let (path, link) = (t.path("file"), t.path("link"));
    fs::write(&path, b"hello").await.unwrap();
    let file = fs::File::open(&path).await.unwrap();
    let meta = file.metadata().await.unwrap();
    t.note("a file", kind(&meta));
    let shape = (meta.len(), Octal(meta.mode()), meta.nlink());
    t.note("its length, mode and links", shape);
    fs::write(&path, b"hello, world").await.unwrap();
    let longer = file.metadata().await.map(|meta| meta.len());
    t.note("its length once the path is written", longer);
    fs::rename(&path, t.path("moved")).await.unwrap();
    fs::write(&path, b"another").await.unwrap();
    let held = file.metadata().await.map(|meta| meta.len());
    t.note("once the path names another file", held);
    t.note("the length by the path", len(&path).await);
    fs::symlink("moved", &link).await.unwrap();
    let through = fs::File::open(&link).await.unwrap();
    t.note("a file opened by a link", kind_of(through.metadata().await));
    let dir = fs::File::open(t.root()).await.unwrap();
    t.note("a directory", kind_of(dir.metadata().await));
}

/// The length of a file is where it ends: past the last byte written, or
/// where `set_len` puts the end, whatever is before it.
async fn the_length_of_a_file_is_where_it_ends(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("a new file", len(&path).await);
    file.write_all(b"hello").await.unwrap();
    file.flush().await.unwrap();
    t.note("five bytes written", len(&path).await);
    let meta = file.metadata().await.unwrap();
    t.note("len and size by the handle", (meta.len(), meta.size()));
    file.set_len(2).await.unwrap();
    t.note("cut to two bytes", len(&path).await);
    file.set_len(1 << 20).await.unwrap();
    t.note("made a mebibyte long", len(&path).await);
    let mut end = open_to_append(&path).await;
    end.write_all(b"hello").await.unwrap();
    end.flush().await.unwrap();
    t.note("five bytes appended", len(&path).await);
    fs::write(&path, b"").await.unwrap();
    t.note("written over with nothing", len(&path).await);
}

/// A new file gets the mode it is opened with less the umask, 022: that is
/// 644 unless the options say otherwise. A file that is there keeps its
/// mode, and a copy gets that of its source, whatever the umask.
async fn a_new_file_gets_its_mode_through_the_umask(t: &mut Transcript) {
    let (created, written) = (t.path("created"), t.path("written"));
    fs::File::create(&created).await.unwrap();
    t.note("File::create", mode(&created).await);
    fs::File::create_new(t.path("new")).await.unwrap();
    t.note("File::create_new", mode(t.path("new")).await);
    fs::write(&written, b"hello").await.unwrap();
    t.note("write", mode(&written).await);
    for bits in [0o600, 0o666, 0o777, 0o7777, 0o000] {
        let path = t.path(format!("{bits:03o}"));
        let mut options = fs::File::options();
        options.write(true).create_new(true).mode(bits);
        options.open(&path).await.unwrap();
        t.note(&format!("opened with mode {bits:03o}"), mode(&path).await);
    }
    let mut options = fs::File::options();
    options.write(true).create(true).mode(0o600);
    options.open(&created).await.unwrap();
    t.note("one that was there, with mode 600", mode(&created).await);
    set_mode(&written, 0o666).await.unwrap();
    fs::copy(&written, t.path("copy")).await.unwrap();
    t.note("a copy of a file of mode 666", mode(t.path("copy")).await);
}

/// A new directory gets the mode it is built with less the umask: that is
/// 755 unless the builder says otherwise, for each directory it makes. Of
/// the bits above the permissions, it keeps the sticky one alone.
async fn a_new_directory_gets_its_mode_through_the_umask(t: &mut Transcript) {
    fs::create_dir(t.path("made")).await.unwrap();
    t.note("create_dir", mode(t.path("made")).await);
    fs::create_dir_all(t.path("a/b")).await.unwrap();
    let both = (mode(t.path("a")).await, mode(t.path("a/b")).await);
    t.note("create_dir_all, both that it made", both);
    for bits in [0o700, 0o777, 0o7777] {
        let path = t.path(format!("{bits:o}"));
        let mut builder = fs::DirBuilder::new();
        builder.mode(bits).create(&path).await.unwrap();
        t.note(&format!("built with mode {bits:o}"), mode(&path).await);
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(t.path("c/d")).await.unwrap();
    let both = (mode(t.path("c")).await, mode(t.path("c/d")).await);
    t.note("built with mode 700, both that it made", both);
}

/// A directory made in a directory that has the setgid bit has the bit
/// too, whatever mode it is made with, and hands it on. A file does not.
async fn a_directory_made_in_a_setgid_directory_is_setgid_too(t: &mut Transcript) {
    let dir = t.path("dir");
    fs::create_dir(&dir).await.unwrap();
    t.note("set to 2755", set_mode(&dir, 0o2755).await);
    t.note("its mode", mode(&dir).await);
    fs::create_dir(dir.join("made")).await.unwrap();
    t.note("a directory made in it", mode(dir.join("made")).await);
    fs::create_dir(dir.join("made/below")).await.unwrap();
    t.note("one made in that", mode(dir.join("made/below")).await);
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700).create(dir.join("built")).await.unwrap();
    t.note("one built with mode 700", mode(dir.join("built")).await);
    fs::write(dir.join("file"), b"hello").await.unwrap();
    t.note("a file made in it", mode(dir.join("file")).await);
}

/// `set_permissions` sets the twelve bits below the type, whatever the
/// umask is, and leaves the type alone, whatever the mode says it is.
async fn set_permissions_sets_the_bits_below_the_type(t: &mut Transcript) {
    let (path, dir) = (t.path("file"), t.path("dir"));
    fs::write(&path, b"hello").await.unwrap();
    fs::create_dir(&dir).await.unwrap();
    for bits in [0o600, 0o666, 0o7777, 0o000, 0o40755, 0o120644] {
        let set = fs::set_permissions(&path, Permissions::from_mode(bits)).await;
        t.note(&format!("a file set to {bits:03o}"), set);
        t.note("its mode", mode(&path).await);
    }
    for bits in [0o700, 0o100755] {
        let set = fs::set_permissions(&dir, Permissions::from_mode(bits)).await;
        t.note(&format!("a directory set to {bits:o}"), set);
        t.note("its mode", mode(&dir).await);
    }
    let missing = set_mode(&t.path("nothing"), 0o600).await;
    t.note("a name that nothing has", missing);
}

/// A handle sets the permissions of what it has open, a file or a
/// directory, though it is open only to read and whether or not the file
/// has a name. It stays open when every bit is taken away.
async fn set_permissions_through_a_handle(t: &mut Transcript) {
    let (path, dir) = (t.path("file"), t.path("dir"));
    fs::write(&path, b"hello").await.unwrap();
    fs::create_dir(&dir).await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    let set = file.set_permissions(Permissions::from_mode(0o600)).await;
    t.note("through a handle open to read", set);
    t.note("the mode by the path", mode(&path).await);
    let set = file.set_permissions(Permissions::from_mode(0o000)).await;
    t.note("every bit taken away", set);
    let meta = file.metadata().await.unwrap();
    t.note("the mode by the handle", Octal(meta.mode()));
    let mut held = Vec::new();
    let read = file.read_to_end(&mut held).await;
    t.note("read through the handle", read.map(|_| Bytes(&held)));
    fs::remove_file(&path).await.unwrap();
    let set = file.set_permissions(Permissions::from_mode(0o640)).await;
    t.note("once the file has no name", set);
    let meta = file.metadata().await.unwrap();
    t.note("the mode by the handle then", Octal(meta.mode()));
    let open = fs::File::open(&dir).await.unwrap();
    let set = open.set_permissions(Permissions::from_mode(0o700)).await;
    t.note("through a handle on a directory", set);
    t.note("the mode of the directory", mode(&dir).await);
}

/// `set_permissions` follows a link to the file it leads to, and fails
/// where it leads nowhere. The link itself keeps every bit.
async fn set_permissions_follows_a_link(t: &mut Transcript) {
    let (path, link) = (t.path("file"), t.path("link"));
    fs::write(&path, b"hello").await.unwrap();
    fs::symlink("file", &link).await.unwrap();
    t.note("by a link to a file", set_mode(&link, 0o600).await);
    t.note("the mode of the file", mode(&path).await);
    t.note("the mode of the link", mode(&link).await);
    let loose = t.path("loose");
    fs::symlink("nothing", &loose).await.unwrap();
    t.note("by a link to nothing", set_mode(&loose, 0o600).await);
    t.note("the mode of that link", mode(&loose).await);
}

/// Permissions are read-only when nobody may write: not the owner, the
/// group or the others. `set_readonly` clears all three bits or sets all
/// three, so taking it back lets more write than before.
// What the lint warns of is what this case notes.
#[allow(clippy::permissions_set_readonly_false)]
async fn readonly_is_no_write_bit_at_all(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    for bits in [0o644, 0o444, 0o555, 0o200, 0o020, 0o002, 0o000] {
        set_mode(&path, bits).await.unwrap();
        let permissions = fs::metadata(&path).await.unwrap().permissions();
        t.note(&format!("readonly at {bits:03o}"), permissions.readonly());
    }
    set_mode(&path, 0o640).await.unwrap();
    let mut permissions = fs::metadata(&path).await.unwrap().permissions();
    permissions.set_readonly(true);
    t.note("640 with set_readonly(true)", Octal(permissions.mode()));
    let set = fs::set_permissions(&path, permissions.clone()).await;
    t.note("set on the file", (set, mode(&path).await));
    permissions.set_readonly(false);
    t.note("then with set_readonly(false)", Octal(permissions.mode()));
    let set = fs::set_permissions(&path, permissions.clone()).await;
    t.note("that set on the file", (set, mode(&path).await));
    permissions.set_mode(0o600);
    t.note("then with set_mode(600)", Octal(permissions.mode()));
}

/// A file opens only for what its permissions allow its owner: not to be
/// written when it is read-only, and not to be read without a bit to read.
/// They are nothing to its removal, which is up to its directory.
async fn a_file_opens_only_as_its_permissions_allow(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    set_mode(&path, 0o444).await.unwrap();
    let mut options = fs::File::options();
    let opened = options.write(true).open(&path).await;
    t.note("at 444, opened to write", opened.map(drop));
    let created = fs::File::create(&path).await;
    t.note("at 444, created over", created.map(drop));
    t.note("at 444, written", fs::write(&path, b"other").await);
    t.note("at 444, read", fs::read(&path).await.map(Bytes));
    set_mode(&path, 0o200).await.unwrap();
    let opened = fs::File::open(&path).await;
    t.note("at 200, opened to read", opened.map(drop));
    t.note("at 200, read", fs::read(&path).await.map(Bytes));
    t.note("at 200, written", fs::write(&path, b"other").await);
    set_mode(&path, 0o644).await.unwrap();
    t.note("what it holds in the end", fs::read(&path).await.map(Bytes));
    set_mode(&path, 0o000).await.unwrap();
    t.note("at 000, removed", fs::remove_file(&path).await);
}

/// A directory serves only as its permissions allow its owner: it takes
/// and gives up names when it may be written, lists them when it may be
/// read, and leads to what they name when it may be searched.
async fn a_directory_serves_only_as_its_permissions_allow(t: &mut Transcript) {
    let dir = t.path("dir");
    let (kept, new) = (dir.join("kept"), dir.join("new"));
    fs::create_dir(&dir).await.unwrap();
    for name in ["kept", "removed", "renamed"] {
        fs::write(dir.join(name), b"hello").await.unwrap();
    }
    set_mode(&dir, 0o555).await.unwrap();
    t.note("at 555, a new file", fs::write(&new, b"").await);
    let made = fs::create_dir(dir.join("sub")).await;
    t.note("at 555, a new directory", made);
    let removed = fs::remove_file(dir.join("removed")).await;
    t.note("at 555, a file removed", removed);
    let renamed = fs::rename(dir.join("renamed"), dir.join("other")).await;
    t.note("at 555, a file renamed", renamed);
    t.note("at 555, a file written", fs::write(&kept, b"other").await);
    set_mode(&dir, 0o300).await.unwrap();
    t.note("at 300, its names", names(&dir).await);
    t.note("at 300, a file read", fs::read(&kept).await.map(Bytes));
    set_mode(&dir, 0o600).await.unwrap();
    t.note("at 600, its names", names(&dir).await);
    t.note("at 600, a file read", fs::read(&kept).await.map(Bytes));
    t.note("at 600, the length of a file", len(&kept).await);
    set_mode(&dir, 0o755).await.unwrap();
    t.note("what is left", tree(t.root()).await);
}

/// A write or a cut takes the setuid and setgid bits of a file away, and
/// leaves the sticky bit. A copy is written after it gets the mode of its
/// source, so it has neither.
async fn a_change_to_a_file_takes_its_setuid_bits(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    t.note("set to 7755", set_mode(&path, 0o7755).await);
    t.note("its mode", mode(&path).await);
    let mut file = open_to_append(&path).await;
    t.note("once open to append", mode(&path).await);
    file.write_all(b", world").await.unwrap();
    file.flush().await.unwrap();
    t.note("once written", mode(&path).await);
    t.note("set to 7755 again", set_mode(&path, 0o7755).await);
    file.set_len(5).await.unwrap();
    t.note("once cut", mode(&path).await);
    set_mode(&path, 0o7755).await.unwrap();
    fs::copy(&path, t.path("copy")).await.unwrap();
    t.note("once copied", mode(&path).await);
    t.note("its copy", mode(t.path("copy")).await);
}

/// A file has a link for each name: a hard link adds one, and a name
/// removed takes one away, alone or with its directory. A handle counts
/// them down to none. A link that leads to the file by a path is none.
async fn the_links_of_a_file_are_its_names(t: &mut Transcript) {
    let (first, second) = (t.path("first"), t.path("second"));
    fs::write(&first, b"hello").await.unwrap();
    t.note("a new file", links(&first).await);
    fs::hard_link(&first, &second).await.unwrap();
    let both = (links(&first).await, links(&second).await);
    t.note("by either name, once it has two", both);
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::hard_link(&first, t.path("dir/third")).await.unwrap();
    t.note("with a name in a directory", links(&first).await);
    fs::remove_dir_all(t.path("dir")).await.unwrap();
    t.note("once the directory is removed", links(&first).await);
    let link = t.path("link");
    fs::symlink("first", &link).await.unwrap();
    t.note("with a link that leads to it", links(&first).await);
    t.note("the link itself", links(&link).await);
    let file = fs::File::open(&first).await.unwrap();
    fs::remove_file(&first).await.unwrap();
    let both = (links(&first).await, links(&second).await);
    t.note("by either name, once the first is removed", both);
    let held = async || file.metadata().await.map(|meta| meta.nlink());
    t.note("by a handle", held().await);
    fs::write(&first, b"another").await.unwrap();
    fs::rename(&first, &second).await.unwrap();
    t.note("by the handle, once another file replaced it", held().await);
    t.note("the file that replaced it", links(&second).await);
}

/// What is new has one time: a file, a directory and a link were each
/// created, modified and accessed at the same moment.
// Not changed then, though: a system that labels what is new, as SELinux
// does, changes it once more, and that may be a tick of the clock later.
async fn what_is_new_has_one_time(t: &mut Transcript) {
    fs::File::create(t.path("a file")).await.unwrap();
    fs::create_dir(t.path("a directory")).await.unwrap();
    fs::symlink("a file", t.path("a link")).await.unwrap();
    for name in ["a file", "a directory", "a link"] {
        let meta = fs::symlink_metadata(t.path(name)).await.unwrap();
        let modified = meta.modified().ok();
        let created = meta.created().map(|then| Some(then) == modified);
        t.note(&format!("{name} was created when modified"), created);
        let accessed = meta.accessed().map(|then| Some(then) == modified);
        t.note("accessed then", accessed);
    }
}

/// A file is modified by a write, by `set_len` to any length, even its
/// own, and by an open that truncates, even an empty file. A link that
/// the write went through is not, and nothing moves when it was created.
async fn what_moves_the_modified_time_of_a_file(t: &mut Transcript) {
    let (path, link) = (t.path("file"), t.path("link"));
    let mut file = fs::File::create(&path).await.unwrap();
    fs::symlink("file", &link).await.unwrap();
    let created = fs::metadata(&path).await.unwrap().created().ok();
    let mut time = Watch::new(&path).await;
    let mut of_link = Watch::new(&link).await;
    file.write_all(b"hello").await.unwrap();
    file.flush().await.unwrap();
    t.note("moved by a write", time.moved().await);
    file.set_len(5).await.unwrap();
    t.note("by set_len to the length it has", time.moved().await);
    file.set_len(2).await.unwrap();
    t.note("by set_len to less", time.moved().await);
    file.set_len(8).await.unwrap();
    t.note("by set_len to more", time.moved().await);
    let mut end = open_to_append(&path).await;
    end.write_all(b"hello").await.unwrap();
    end.flush().await.unwrap();
    t.note("by an append", time.moved().await);
    fs::write(&link, b"").await.unwrap();
    t.note("by a write of nothing through a link", time.moved().await);
    t.note("the link, by that", of_link.moved().await);
    fs::File::create(&path).await.unwrap();
    t.note("by a file created over an empty one", time.moved().await);
    let meta = fs::metadata(&path).await.unwrap();
    t.note("created when it was", meta.created().ok() == created);
    let after = meta.modified().ok() > created;
    t.note("modified after it was created", after);
}

/// A file is not modified by what leaves its bytes alone: a read, an open
/// to write, a write of nothing, a sync, times that are not set, new
/// permissions, or a change to its names.
async fn what_leaves_the_modified_time_of_a_file(t: &mut Transcript) {
    let (path, other) = (t.path("file"), t.path("other"));
    fs::write(&path, b"hello").await.unwrap();
    let mut time = Watch::new(&path).await;
    fs::read(&path).await.unwrap();
    t.note("moved by a read", time.moved().await);
    let mut options = fs::File::options();
    let mut file = options.write(true).open(&path).await.unwrap();
    t.note("by an open to write", time.moved().await);
    file.write_all(b"").await.unwrap();
    file.flush().await.unwrap();
    t.note("by a write of nothing", time.moved().await);
    file.sync_all().await.unwrap();
    t.note("by sync_all", time.moved().await);
    file.set_times(fs::FileTimes::new()).await.unwrap();
    t.note("by set_times with no time", time.moved().await);
    set_mode(&path, 0o600).await.unwrap();
    t.note("by set_permissions", time.moved().await);
    fs::hard_link(&path, &other).await.unwrap();
    t.note("by a hard link to it", time.moved().await);
    fs::remove_file(&path).await.unwrap();
    time.path = other.clone();
    t.note("by the removal of a name", time.moved().await);
    fs::rename(&other, &path).await.unwrap();
    time.path = path;
    t.note("by a rename", time.moved().await);
}

/// The change time moves where the modified time does not: with new
/// permissions, even the same ones, with a name more or less, and with a
/// time that is set. A read and a sync move neither.
async fn the_change_time_tells_of_more_than_the_modified_time(t: &mut Transcript) {
    let (path, other) = (t.path("file"), t.path("other"));
    fs::write(&path, b"hello").await.unwrap();
    let mut file = open_to_append(&path).await;
    let mut time = Watch::new(&path).await;
    set_mode(&path, 0o600).await.unwrap();
    t.note("modified, changed by set_permissions", time.turned().await);
    set_mode(&path, 0o600).await.unwrap();
    t.note("by the same permissions again", time.turned().await);
    fs::hard_link(&path, &other).await.unwrap();
    t.note("by a hard link to it", time.turned().await);
    fs::remove_file(&other).await.unwrap();
    t.note("by the removal of a name", time.turned().await);
    let accessed = fs::FileTimes::new().set_accessed(at(1_000_000_000, 0));
    file.set_times(accessed).await.unwrap();
    t.note("by set_times with an access time", time.turned().await);
    file.set_times(fs::FileTimes::new()).await.unwrap();
    t.note("by set_times with no time", time.turned().await);
    file.sync_all().await.unwrap();
    t.note("by sync_all", time.turned().await);
    fs::read(&path).await.unwrap();
    t.note("by a read", time.turned().await);
    file.write_all(b", world").await.unwrap();
    file.flush().await.unwrap();
    t.note("by a write", time.turned().await);
    fs::rename(&path, &other).await.unwrap();
    time.path = other;
    t.note("by a rename", time.turned().await);
}

/// A directory is modified when a name is made in it, renamed in it or
/// removed from it, whatever the name is of. A file that moves from one
/// directory to another modifies both.
async fn what_moves_the_modified_time_of_a_directory(t: &mut Transcript) {
    let (dir, other) = (t.path("dir"), t.path("other"));
    let (file, hard) = (dir.join("file"), dir.join("hard"));
    fs::create_dir(&dir).await.unwrap();
    fs::create_dir(&other).await.unwrap();
    let mut time = Watch::new(&dir).await;
    let mut of_other = Watch::new(&other).await;
    fs::write(&file, b"hello").await.unwrap();
    t.note("moved by a new file", time.moved().await);
    fs::create_dir(dir.join("sub")).await.unwrap();
    t.note("by a new directory", time.moved().await);
    fs::symlink("file", dir.join("link")).await.unwrap();
    t.note("by a new link", time.moved().await);
    fs::hard_link(&file, &hard).await.unwrap();
    t.note("by a new hard link", time.moved().await);
    fs::rename(&hard, dir.join("renamed")).await.unwrap();
    t.note("by a rename in it", time.moved().await);
    fs::remove_file(dir.join("renamed")).await.unwrap();
    t.note("by a file removed", time.moved().await);
    fs::remove_dir(dir.join("sub")).await.unwrap();
    t.note("by a directory removed", time.moved().await);
    fs::rename(&file, other.join("file")).await.unwrap();
    t.note("by a file moved out of it", time.moved().await);
    t.note("the directory it moved to", of_other.moved().await);
}

/// A directory is not modified by what happens to the files in it, by what
/// happens in a directory below it, or by being listed. Nor by a name that
/// is not made, one renamed to itself, or a new name of its own.
async fn what_leaves_the_modified_time_of_a_directory(t: &mut Transcript) {
    let dir = t.path("dir");
    let file = dir.join("file");
    fs::create_dir_all(dir.join("sub")).await.unwrap();
    fs::write(&file, b"hello").await.unwrap();
    let mut time = Watch::new(&dir).await;
    fs::write(&file, b"other").await.unwrap();
    t.note("moved by a write to a file in it", time.moved().await);
    set_mode(&file, 0o600).await.unwrap();
    t.note("by set_permissions on a file in it", time.moved().await);
    fs::write(dir.join("sub/file"), b"hello").await.unwrap();
    t.note("by a new file in a directory in it", time.moved().await);
    t.note("its names", names(&dir).await);
    t.note("by listing it", time.moved().await);
    set_mode(&dir, 0o700).await.unwrap();
    t.note("by set_permissions on it", time.moved().await);
    let anew = fs::File::create_new(&file).await;
    t.note("a file created anew where one is", anew.map(drop));
    t.note("by that", time.moved().await);
    t.note("a file renamed to itself", fs::rename(&file, &file).await);
    t.note("by that again", time.moved().await);
    time.path = t.path("renamed");
    fs::rename(&dir, &time.path).await.unwrap();
    t.note("by a rename of it", time.moved().await);
}

/// `set_modified` sets when a file was modified, to the nanosecond, through
/// a handle that need not be open to write. When the file was accessed and
/// created stays, and the next write modifies it like any other.
async fn set_modified_sets_the_time_to_the_nanosecond(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let before = fs::metadata(&path).await.unwrap();
    let time = at(1_000_000_000, 123_456_789);
    let file = fs::File::open(&path).await.unwrap();
    t.note("set_modified", file.set_modified(time).await);
    let meta = fs::metadata(&path).await.unwrap();
    t.note("modified at the time set", modified_at(&meta, time));
    t.note("in seconds and nanoseconds", stamps(&meta).1);
    let accessed = meta.accessed().ok() == before.accessed().ok();
    t.note("accessed when it was", accessed);
    let created = meta.created().ok() == before.created().ok();
    t.note("created when it was", created);
    let meta = file.metadata().await.unwrap();
    t.note("by the handle", modified_at(&meta, time));
    fs::write(&path, b"other").await.unwrap();
    let meta = fs::metadata(&path).await.unwrap();
    let later = meta.modified().map(|modified| modified > time);
    t.note("modified later, once it is written", later);
}

/// `set_times` sets when a file was accessed and when it was modified,
/// each to the nanosecond, and leaves the one it is not given. With
/// neither it does nothing. A directory takes times as a file does.
async fn set_times_sets_the_times_it_is_given(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let file = fs::File::open(&path).await.unwrap();
    let new = fs::FileTimes::new;
    let accessed = new().set_accessed(at(1_000_000_000, 1));
    let both = accessed.set_modified(at(1_500_000_000, 500_000_000));
    let accessed = new().set_accessed(at(2_000_000_000, 999_999_999));
    let modified = new().set_modified(at(1_234_567_890, 123_456_789));
    let given = [
        ("set_times with both", both.clone()),
        ("with accessed alone", accessed),
        ("with modified alone", modified),
        ("with neither", new()),
    ];
    for (label, times) in given {
        t.note(label, file.set_times(times).await);
        let meta = fs::metadata(&path).await.unwrap();
        t.note("accessed and modified", stamps(&meta));
    }
    let dir = fs::File::open(t.root()).await.unwrap();
    t.note("on a directory", dir.set_times(both).await);
    let meta = fs::metadata(t.root()).await.unwrap();
    t.note("accessed and modified", stamps(&meta));
}

/// `set_modified` waits for the write before it: the time it sets is not
/// overtaken by a write that Tokio has yet to make.
async fn set_modified_waits_for_the_write_before_it(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    let time = at(1_000_000_000, 0);
    t.note("write", file.write_all(b"hello").await);
    t.note("set_modified", file.set_modified(time).await);
    t.note("flush", file.flush().await);
    let meta = fs::metadata(&path).await.unwrap();
    t.note("the length", meta.len());
    t.note("modified at the time set", modified_at(&meta, time));
}

/// A write that failed waits in its handle for the flush to tell of it.
/// `metadata` and `set_permissions` do not wait for the write, and leave
/// the flush the error as it is. `set_times` waits, and leaves the flush
/// the kind of the error without its number. It is asked for here as
/// `set_modified`, which is `set_times` with the one time.
async fn set_times_waits_for_a_failed_write_and_metadata_does_not(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("write to a file open to read", file.write_all(b"ab").await);
    let meta = file.metadata().await;
    t.note("metadata", meta.map(|meta| meta.len()));
    t.note("flush", file.flush().await);
    t.note("write again", file.write_all(b"ab").await);
    let set = file.set_permissions(Permissions::from_mode(0o600)).await;
    t.note("set_permissions", set);
    t.note("flush after that", file.flush().await);
    t.note("write once more", file.write_all(b"ab").await);
    let set = file.set_modified(at(1_000_000_000, 0)).await;
    t.note("set_modified", set);
    t.note("flush after that one", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A file takes a time before the epoch like any other. A second and a
/// half before it is two seconds before, and half a second on.
async fn a_time_before_the_epoch(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"hello").await.unwrap();
    let file = fs::File::open(&path).await.unwrap();
    let time = UNIX_EPOCH - Duration::from_millis(1500);
    let times = fs::FileTimes::new().set_accessed(time).set_modified(time);
    t.note("set_times", file.set_times(times).await);
    let meta = fs::metadata(&path).await.unwrap();
    t.note("modified at the time set", modified_at(&meta, time));
    let accessed = meta.accessed().map(|accessed| accessed == time);
    t.note("accessed at the time set", accessed);
    t.note("accessed and modified", stamps(&meta));
}

cases!(
    metadata_tells_a_file_from_a_directory,
    metadata_follows_a_link_and_symlink_metadata_does_not,
    metadata_of_what_is_not_there,
    a_handle_tells_the_metadata_of_its_file,
    the_length_of_a_file_is_where_it_ends,
    a_new_file_gets_its_mode_through_the_umask,
    a_new_directory_gets_its_mode_through_the_umask,
    a_directory_made_in_a_setgid_directory_is_setgid_too,
    set_permissions_sets_the_bits_below_the_type,
    set_permissions_through_a_handle,
    set_permissions_follows_a_link,
    readonly_is_no_write_bit_at_all,
    a_file_opens_only_as_its_permissions_allow,
    a_directory_serves_only_as_its_permissions_allow,
    a_change_to_a_file_takes_its_setuid_bits,
    the_links_of_a_file_are_its_names,
    what_is_new_has_one_time,
    what_moves_the_modified_time_of_a_file,
    what_leaves_the_modified_time_of_a_file,
    the_change_time_tells_of_more_than_the_modified_time,
    what_moves_the_modified_time_of_a_directory,
    what_leaves_the_modified_time_of_a_directory,
    set_modified_sets_the_time_to_the_nanosecond,
    set_times_sets_the_times_it_is_given,
    set_modified_waits_for_the_write_before_it,
    set_times_waits_for_a_failed_write_and_metadata_does_not,
    a_time_before_the_epoch,
);
