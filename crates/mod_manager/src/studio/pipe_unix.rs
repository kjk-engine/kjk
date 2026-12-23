//! The pipe on macOS and Linux: a Unix socket in a folder that only the
//! player's own account can open.

use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub type Stream = UnixStream;

/// The socket's name in the link folder.
const SOCKET: &str = "studio.sock";

/// The most bytes that the path of a socket has. macOS takes 104 with the
/// zero at the end, and Linux takes 108.
const PATH_BYTES: usize = 103;

/// The player's account.
fn account() -> u32 {
    // SAFETY: getuid has no arguments, touches no memory and cannot fail.
    unsafe { libc::getuid() }
}

/// `stream` with the limits of the pipe for each read and write.
fn limited(stream: Stream) -> io::Result<Stream> {
    stream.set_read_timeout(Some(super::SLICE))?;
    stream.set_write_timeout(Some(super::WRITE))?;
    Ok(stream)
}

fn fits(path: &Path) -> bool {
    path.as_os_str().len() <= PATH_BYTES
}

/// The socket of `folder` in the system's temporary folder, for a link folder
/// with a long path. Its own folder there belongs to the player's account.
fn short(folder: &Path) -> PathBuf {
    let name = format!("{}.sock", super::short_name(folder));
    let in_temp = |temp: PathBuf| temp.join(format!("kjk-{}", account())).join(&name);
    let path = in_temp(std::env::temp_dir());
    if fits(&path) {
        path
    } else {
        in_temp(PathBuf::from("/tmp"))
    }
}

/// The places where the pipe of `folder` can be, the best one first.
fn places(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let inside = Some(folder.join(SOCKET)).filter(|path| fits(path));
    inside.into_iter().chain([short(folder)])
}

/// Makes `folder` when it is not there, and closes it for every other
/// account. A folder of another account is an error.
fn close_to_others(folder: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(why) if why.kind() != io::ErrorKind::AlreadyExists => return Err(why),
        _ => {}
    }
    let found = fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != account() {
        return Err(io::Error::other(format!(
            "{} is not a folder of your account",
            folder.display()
        )));
    }
    fs::set_permissions(folder, Permissions::from_mode(0o700))
}

pub struct Listener {
    listener: UnixListener,
    socket: PathBuf,
}

impl Listener {
    pub fn open(folder: &Path) -> io::Result<Listener> {
        let folder = fs::canonicalize(folder)?;
        let mut failed = None;
        // A disk without sockets, such as one with exFAT, has the pipe in the
        // temporary folder too.
        for socket in places(&folder) {
            match Listener::at(&socket) {
                Ok(listener) => return Ok(listener),
                Err(why) => failed = Some(why),
            }
        }
        Err(failed.unwrap_or_else(|| io::ErrorKind::NotFound.into()))
    }

    fn at(socket: &Path) -> io::Result<Listener> {
        let folder = socket.parent().ok_or(io::ErrorKind::InvalidInput)?;
        close_to_others(folder)?;
        // This Studio has the lock of the link folder, so the socket of
        // another one stayed behind after a crash.
        match fs::remove_file(socket) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
            _ => {}
        }
        let listener = UnixListener::bind(socket)?;
        fs::set_permissions(socket, Permissions::from_mode(0o600))?;
        Ok(Listener {
            listener,
            socket: socket.to_path_buf(),
        })
    }

    pub fn place(&self) -> &Path {
        &self.socket
    }

    pub fn accept(&self) -> io::Result<Stream> {
        self.listener
            .accept()
            .and_then(|(stream, _)| limited(stream))
    }
}

/// Opens the socket at `path`, when it belongs to the player's account.
fn open_own(path: &Path) -> io::Result<Stream> {
    let found = fs::symlink_metadata(path)?;
    if !found.file_type().is_socket() || found.uid() != account() {
        return Err(io::Error::other(format!(
            "{} is not a pipe of your account",
            path.display()
        )));
    }
    UnixStream::connect(path).and_then(limited)
}

pub fn connect(folder: &Path, named: Option<&Path>) -> io::Result<Stream> {
    let folder = fs::canonicalize(folder)?;
    let mut failed = io::Error::from(io::ErrorKind::NotFound);
    for place in named
        .map(Path::to_path_buf)
        .into_iter()
        .chain(places(&folder))
    {
        match open_own(&place) {
            Ok(stream) => return Ok(stream),
            Err(why) => failed = why,
        }
    }
    Err(failed)
}
