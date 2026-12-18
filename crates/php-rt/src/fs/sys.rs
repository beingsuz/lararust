use std::ffi::CString;
use std::fs::Metadata;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use crate::{Array, Value};

pub fn errno_text(code: i32) -> String {
    match code {
        1 => "Operation not permitted",
        2 => "No such file or directory",
        5 => "Input/output error",
        9 => "Bad file descriptor",
        12 => "Cannot allocate memory",
        13 => "Permission denied",
        16 => "Device or resource busy",
        17 => "File exists",
        18 => "Invalid cross-device link",
        20 => "Not a directory",
        21 => "Is a directory",
        22 => "Invalid argument",
        24 => "Too many open files",
        26 => "Text file busy",
        27 => "File too large",
        28 => "No space left on device",
        30 => "Read-only file system",
        36 => "File name too long",
        39 => "Directory not empty",
        40 => "Too many levels of symbolic links",
        _ => return format!("Unknown error {code}"),
    }
    .to_owned()
}

pub fn io_text(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => errno_text(code),
        None => error.to_string(),
    }
}

pub fn errno_of(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(0)
}

fn c_path(path: &str) -> Option<CString> {
    CString::new(Path::new(path).as_os_str().as_bytes()).ok()
}

pub fn access(path: &str, mode: i32) -> bool {
    let Some(c) = c_path(path) else { return false };
    // SAFETY: c is a valid NUL-terminated string that outlives the call.
    unsafe { libc::access(c.as_ptr(), mode) == 0 }
}

pub fn umask(mask: Option<u32>) -> u32 {
    // SAFETY: umask only manipulates process state and cannot fail.
    unsafe {
        let previous = libc::umask(mask.unwrap_or(0o022) as libc::mode_t);
        if mask.is_none() {
            libc::umask(previous);
        }
        previous as u32
    }
}

pub fn disk_space(path: &str, free: bool) -> Option<f64> {
    let c = c_path(path)?;
    // SAFETY: statvfs fills a zeroed struct for a valid NUL-terminated path.
    unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut stat) != 0 {
            return None;
        }
        let blocks = if free { stat.f_bavail } else { stat.f_blocks };
        Some(blocks as f64 * stat.f_frsize as f64)
    }
}

pub fn stat(path: &str) -> io::Result<Metadata> {
    std::fs::metadata(path)
}

pub fn lstat(path: &str) -> io::Result<Metadata> {
    std::fs::symlink_metadata(path)
}

pub fn stat_array(meta: &Metadata) -> Value {
    let values: [(&str, i64); 13] = [
        ("dev", meta.dev() as i64),
        ("ino", meta.ino() as i64),
        ("mode", i64::from(meta.mode())),
        ("nlink", meta.nlink() as i64),
        ("uid", i64::from(meta.uid())),
        ("gid", i64::from(meta.gid())),
        ("rdev", meta.rdev() as i64),
        ("size", meta.size() as i64),
        ("atime", meta.atime()),
        ("mtime", meta.mtime()),
        ("ctime", meta.ctime()),
        ("blksize", meta.blksize() as i64),
        ("blocks", meta.blocks() as i64),
    ];
    let mut out = Array::new();
    for (i, (_, v)) in values.iter().enumerate() {
        out.insert(Value::Int(i as i64), Value::Int(*v));
    }
    for (name, v) in values {
        out.insert(Value::from(name), Value::Int(v));
    }
    Value::from(out)
}

pub fn file_type(meta: &Metadata) -> &'static str {
    let t = meta.file_type();
    if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "dir"
    } else if t.is_file() {
        "file"
    } else {
        use std::os::unix::fs::FileTypeExt;
        if t.is_fifo() {
            "fifo"
        } else if t.is_char_device() {
            "char"
        } else if t.is_block_device() {
            "block"
        } else {
            "unknown"
        }
    }
}

pub fn set_mode(path: &str, mode: u32) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

pub fn set_times(path: &str, mtime: i64, atime: i64) -> io::Result<()> {
    let c = c_path(path).ok_or_else(|| io::Error::from_raw_os_error(22))?;
    let times = [
        libc::timespec { tv_sec: atime as libc::time_t, tv_nsec: 0 },
        libc::timespec { tv_sec: mtime as libc::time_t, tv_nsec: 0 },
    ];
    // SAFETY: c is NUL-terminated and times points to two initialised timespecs.
    let result = unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), 0) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
