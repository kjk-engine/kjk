//! Which program or library of this process holds an address, and where
//! the system loaded that file. A player's build has no symbols in it, so a
//! crash lists each frame of its backtrace by its file and its offset in
//! that file (`kjk_game::crash`). The offset is the same on every run,
//! while the system loads each file at another address every time.

/// The name that [`module_of`] gives the program itself, on every system.
/// The program's file may be called something else. A player may rename it
/// or start it through a link with another name. On Linux, the system also
/// reports the name that the program was started by, which a link or
/// `exec -a` sets, and not the file's own name. A crash therefore always
/// writes this name for the program's frames, because docs/RELEASE.md
/// ("Reading a crash") looks them up by it.
pub const PROGRAM: &str = "kjk";

/// A program or library that this process has loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// [`PROGRAM`] for the program itself. A library's name is its file's
    /// name without its folder, such as `libc.so.6` or `ntdll.dll`.
    pub name: String,
    /// The address the file was loaded at. An address minus this one is the
    /// offset that the file's symbols are looked up by (docs/RELEASE.md,
    /// "Reading a crash").
    pub base: usize,
}

/// The program or library that holds `address`, or none when no loaded file
/// holds it. The program itself is told from a library by where it was
/// loaded, which is where the file that holds `program_address` was loaded.
#[cfg(any(unix, windows))]
pub fn module_of(address: usize) -> Option<Module> {
    let (path, base) = loaded(address)?;
    let program = loaded(program_address()).is_some_and(|(_, program)| program == base);
    let name = if program {
        PROGRAM.to_string()
    } else {
        file_name(&path)
    };
    Some(Module { name, base })
}

/// No loaded file is known on other systems.
#[cfg(not(any(unix, windows)))]
pub fn module_of(_address: usize) -> Option<Module> {
    None
}

/// An address in the program itself, which is this function's own code.
/// kjk links its own crates into the program and loads none of them as a
/// library, so the file that holds this code is the program.
#[cfg(any(unix, windows))]
fn program_address() -> usize {
    program_address as fn() -> usize as usize
}

/// The path of the file that holds `address` and the address it was loaded
/// at.
#[cfg(unix)]
fn loaded(address: usize) -> Option<(String, usize)> {
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: `dladdr` only compares the address with the loaded files' and
    // never reads through it. It fills `info`, which lives through the call.
    let found =
        unsafe { libc::dladdr(std::ptr::without_provenance(address), info.as_mut_ptr()) } != 0;
    // SAFETY: the call filled it.
    let info = found.then(|| unsafe { info.assume_init() })?;
    if info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: the file's name is a C string that the loader keeps for as long
    // as the file stays loaded.
    let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }.to_string_lossy();
    Some((path.into_owned(), info.dli_fbase.addr()))
}

/// The path of the file that holds `address` and the address it was loaded
/// at.
#[cfg(windows)]
fn loaded(address: usize) -> Option<(String, usize)> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleExW(
            flags: u32,
            name: *const u16,
            module: *mut *mut std::ffi::c_void,
        ) -> i32;
        fn GetModuleFileNameW(module: *mut std::ffi::c_void, name: *mut u16, size: u32) -> u32;
    }
    /// `GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS`: the name is an address that
    /// the module holds.
    const FROM_ADDRESS: u32 = 0x4;
    /// `GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT`: the module's count of
    /// users is left as it is, so no handle needs freeing.
    const UNCHANGED_REFCOUNT: u32 = 0x2;
    let mut module = std::ptr::null_mut();
    // SAFETY: with `FROM_ADDRESS` the call only compares the address with the
    // loaded modules' and never reads through it. `module` lives through the
    // call.
    let found = unsafe {
        GetModuleHandleExW(
            FROM_ADDRESS | UNCHANGED_REFCOUNT,
            std::ptr::without_provenance(address),
            &mut module,
        )
    } != 0;
    if !found {
        return None;
    }
    let mut path = [0u16; 1024];
    // SAFETY: `path` holds as many characters as the call is told, and lives
    // through the call.
    let length =
        unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&path[..length.min(path.len())]);
    // A module's handle is the address it was loaded at.
    Some((path, module.addr()))
}

/// A path's last part, or the whole path when it has none.
#[cfg(any(unix, windows))]
fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(
        || path.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
