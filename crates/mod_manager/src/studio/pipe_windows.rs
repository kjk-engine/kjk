//! The pipe on Windows: a named pipe that only the player's own account can
//! open, and only from this computer.
//!
//! One end of such a pipe cannot read and write at the same time. Both ends
//! take turns instead: a request, then its progress and its answer.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub type Stream = File;

/// The size of the pipe's two buffers, in bytes.
const BUFFER: u32 = 64 * 1024;

/// How long a program waits for a pipe on which every place is taken.
const BUSY: Duration = Duration::from_secs(1);

fn name_of(folder: &Path) -> PathBuf {
    PathBuf::from(format!(
        r"\\.\pipe\kjk-studio-{}",
        super::short_name(folder)
    ))
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Memory that Windows made and that `LocalFree` takes back.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a Windows function whose
        // documentation asks for `LocalFree`, and nothing uses it any more.
        unsafe { LocalFree(self.0) };
    }
}

/// The account that runs this program, as `TOKEN_USER` with the bytes of its
/// SID after it.
struct Account(Vec<u64>);

impl Account {
    fn mine() -> io::Result<Account> {
        let mut token: HANDLE = null_mut();
        // SAFETY: `token` is a place for one handle.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // The buffer is of `u64`, so that `TOKEN_USER` lies on a full address.
        let mut buffer = vec![0u64; 32];
        let size = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(0);
        let mut used = 0;
        // SAFETY: the buffer has `size` bytes, and the token is open.
        let read = unsafe {
            let read = GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &raw mut used,
            );
            let failed = io::Error::last_os_error();
            CloseHandle(token);
            if read == 0 { Err(failed) } else { Ok(()) }
        };
        read.map(|()| Account(buffer))
    }

    fn sid(&self) -> PSID {
        // SAFETY: `mine` filled the buffer with a `TOKEN_USER`, whose pointer
        // goes into the same buffer.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_text(&self) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: the SID is whole, and `text` is a place for one pointer.
        if unsafe { ConvertSidToStringSidW(self.sid(), &raw mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let _free = Local(text.cast());
        // SAFETY: the text ends with a zero.
        let letters = unsafe {
            let mut length = 0;
            while *text.add(length) != 0 {
                length += 1;
            }
            std::slice::from_raw_parts(text, length)
        };
        String::from_utf16(letters).map_err(io::Error::other)
    }
}

pub struct Listener {
    place: PathBuf,
    /// Lets the player's own account in, and nobody else.
    security: Local,
    /// The instance of the pipe that the next program opens.
    next: Mutex<Option<OwnedHandle>>,
}

// SAFETY: the security descriptor is only read after it was made.
unsafe impl Send for Listener {}
// SAFETY: as above, and the rest is behind a mutex or never changes.
unsafe impl Sync for Listener {}

impl Listener {
    pub fn open(folder: &Path) -> io::Result<Listener> {
        let me = Account::mine()?.sid_text()?;
        // The account owns the pipe (`O:`), and the list of who may use it
        // (`D:P`) has only the account.
        let rules = wide(format!("O:{me}D:P(A;;GA;;;{me})").as_ref());
        let mut security: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `rules` ends with a zero, and `security` is a place for one
        // pointer.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &raw mut security,
                null_mut(),
            )
        };
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        let listener = Listener {
            place: name_of(folder),
            security: Local(security),
            next: Mutex::new(None),
        };
        // The first instance fails when a pipe with the name is there.
        let first = listener.instance(FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        listener.keep(Some(first));
        Ok(listener)
    }

    fn keep(&self, instance: Option<OwnedHandle>) -> Option<OwnedHandle> {
        let mut next = (self.next.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *next, instance)
    }

    fn instance(&self, flags: u32) -> io::Result<OwnedHandle> {
        let name = wide(self.place.as_os_str());
        let security = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.security.0,
            bInheritHandle: 0,
        };
        // SAFETY: the name ends with a zero, and the security attributes stay
        // alive during the call.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &raw const security,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is open, and nothing else has it.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    pub fn place(&self) -> &Path {
        &self.place
    }

    pub fn accept(&self) -> io::Result<Stream> {
        let instance = match self.keep(None) {
            Some(instance) => instance,
            None => self.instance(0)?,
        };
        // SAFETY: the handle is an instance of a named pipe, and the call
        // waits.
        let connected = unsafe { ConnectNamedPipe(instance.as_raw_handle(), null_mut()) };
        // SAFETY: reads the error of the call above.
        if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            return Err(io::Error::last_os_error());
        }
        // The next instance is there before this one is handed out, so that
        // another program always finds the pipe.
        self.keep(self.instance(0).ok());
        Ok(File::from(instance))
    }
}

/// Whether the player's own account owns the pipe `pipe`. Another account
/// could have made a pipe with the name before Studio did.
fn is_own(pipe: &File) -> io::Result<bool> {
    let me = Account::mine()?;
    let mut owner: PSID = null_mut();
    let mut security: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the handle is open, and `owner` and `security` are places for
    // one pointer each.
    let failed = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut security,
        )
    };
    if failed != 0 {
        return Err(io::Error::from_raw_os_error(failed.cast_signed()));
    }
    let _free = Local(security);
    // SAFETY: both SIDs are whole, and `security` has the memory of `owner`.
    Ok(!owner.is_null() && unsafe { EqualSid(owner, me.sid()) } != 0)
}

pub fn connect(folder: &Path, named: Option<&Path>) -> io::Result<Stream> {
    // `live.json` has no more than the name that the folder has anyway.
    let _ = named;
    let name = name_of(folder);
    let began = Instant::now();
    loop {
        let opened = (OpenOptions::new().read(true).write(true))
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&name);
        match opened {
            Ok(pipe) if is_own(&pipe)? => return Ok(pipe),
            Ok(_) => {
                return Err(io::Error::other(
                    "another account made a pipe with the name of kjk Studio's",
                ));
            }
            Err(why)
                if why.raw_os_error() == Some(ERROR_PIPE_BUSY.cast_signed())
                    && began.elapsed() < BUSY =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(why) => return Err(why),
        }
    }
}
