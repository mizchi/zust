//! Avoid a metadata lookup per workspace file between editor requests.
//! A watch set is valid only for one snapshot. Any event (including
//! overflow or a removed watch) falls back to a fresh metadata check.
use super::{WsFile, file_stamp};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Pending,
    Poll,
    Armed(Watch),
}

impl State {
    pub(super) fn unchanged(&mut self, files: &[(PathBuf, Box<WsFile>)]) -> bool {
        if matches!(self, Self::Pending) {
            *self = Watch::arm(files).map(Self::Armed).unwrap_or(Self::Poll);
        }
        let Self::Armed(watch) = self else {
            return false;
        };
        if !matches!(watch.fd.read(&mut [0u8; 512]), Err(e) if e.kind() == ErrorKind::WouldBlock) {
            *self = Self::Pending;
            return false;
        }
        // Recheck periodically as well, e.g. for writes through mmap.
        if watch.verified.elapsed() >= Duration::from_millis(250) {
            watch.verified = Instant::now();
            return false;
        }
        true
    }
}

pub(super) struct Watch {
    fd: File,
    verified: Instant,
}

fn cpath(p: &Path) -> Option<CString> {
    CString::new(p.as_os_str().as_bytes()).ok()
}

// Stamps remain the authority for network shares, FUSE and other
// filesystems where changes might come from outside this kernel.
fn local(path: &CStr) -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: path is NUL terminated. statfs initializes stat on success.
    let fs = unsafe {
        if libc::statfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return false;
        }
        stat.assume_init()
    };
    matches!(
        fs.f_type as u32,
        0xef53 | 0x0102_1994 | 0x5846_5342 | 0x9123_683e
    ) // ext, tmpfs, XFS, btrfs
}

impl Watch {
    fn arm(files: &[(PathBuf, Box<WsFile>)]) -> Option<Self> {
        // Keep resource usage bounded even if the system watch limit is higher.
        if files.is_empty() || files.len() > 8192 || !local(&cpath(&files[0].0)?) {
            return None;
        }
        // SAFETY: on success this is a fresh descriptor owned by fd.
        let fd = unsafe {
            let raw = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            if raw < 0 {
                return None;
            }
            File::from_raw_fd(raw)
        };
        let add = |p: &Path, events| -> Option<()> {
            let path = cpath(p)?;
            let mask = events
                | libc::IN_DONT_FOLLOW
                | libc::IN_MOVE_SELF
                | libc::IN_DELETE_SELF
                | libc::IN_ATTRIB;
            // SAFETY: fd and the NUL-terminated path live through this call.
            let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) };
            (wd >= 0).then_some(())
        };
        let mut dirs = zust_core::fxhash::FxSet::default();
        let mut device = None;
        for (p, file) in files {
            if !p.is_absolute() {
                return None;
            }
            for dir in p.ancestors().skip(1) {
                if !dirs.insert(dir) {
                    break;
                }
                // The path must not walk through a symlink. Watch each
                // directory itself so moving a whole subtree invalidates us.
                add(dir, libc::IN_ONLYDIR)?;
            }
            add(p, libc::IN_MODIFY | libc::IN_CLOSE_WRITE)?;
            // Check after arming so an edit during installation can't be lost.
            let md = fs::symlink_metadata(p).ok()?;
            if !md.is_file()
                || md.dev() != *device.get_or_insert(md.dev())
                || file_stamp(&md) != file.stamp
            {
                return None;
            }
        }
        Some(Self {
            fd,
            verified: Instant::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Server;

    #[test]
    fn snapshot_invalidated_on_external_changes_and_replacements() {
        let dir = std::env::temp_dir().join(format!(
            "zust-watch-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        let path = src.join("lib.rs");
        let write = |p: &Path, name| fs::write(p, format!("pub struct {name};")).unwrap();
        write(&path, "First");
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"watch\"").unwrap();
        let mut srv = Server::new();
        srv.root = Some(dir.clone());
        let check = |srv: &mut Server, name: &str| {
            for _ in 0..3 {
                srv.refresh(false);
                assert!(
                    srv.files
                        .iter()
                        .any(|(_, f)| f.idx.defs.iter().any(|d| d.name == name)),
                    "{name}"
                );
            }
        };
        check(&mut srv, "First");
        let other = dir.join("other");
        fs::hard_link(&path, &other).unwrap();
        check(&mut srv, "First");
        write(&other, "ViaHardLink");
        check(&mut srv, "ViaHardLink");
        let replacement = dir.join("tmp");
        write(&replacement, "Replacement");
        let before = fs::metadata(&path).unwrap();
        assert_eq!(before.len(), fs::metadata(&replacement).unwrap().len());
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        fs::rename(&replacement, &path).unwrap();
        check(&mut srv, "Replacement");
        fs::rename(&src, dir.join("old")).unwrap();
        fs::create_dir(&src).unwrap();
        write(&path, "NewDirectory");
        check(&mut srv, "NewDirectory");

        // An indirect path must keep polling the target.
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        check(&mut srv, "ViaHardLink");
        assert!(matches!(srv.watch, State::Poll));
        write(&other, "Updated");
        check(&mut srv, "Updated");
        fs::remove_dir_all(dir).unwrap();
    }
}
