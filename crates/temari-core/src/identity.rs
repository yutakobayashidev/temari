//! Item identity and fingerprints (ADR 0004).

use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// The file system identity of an Item: device and inode numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
}

/// Size and modification time, used to detect that an Item changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub mtime_ns: i64,
}

impl FileId {
    pub fn of(meta: &Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// The file system's own identifier for the volume holding `path`, as
/// `statfs` reports it. Unlike a device number, it stays the same across
/// restarts on file systems that derive it from their UUID (and, on btrfs,
/// from the subvolume). `None` where the file system gives none, and on
/// platforms where it is derived from the device number.
#[cfg(target_os = "linux")]
pub fn volume_of(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut buf = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c` is a valid C string and `buf` is writable for one `statfs`.
    if unsafe { libc::statfs(c.as_ptr(), buf.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `statfs` returned 0, so it filled `buf`; `fsid_t` is two C ints.
    let val: [libc::c_int; 2] = unsafe { std::mem::transmute(buf.assume_init().f_fsid) };
    let id = ((val[0] as u32 as u64) << 32) | val[1] as u32 as u64;
    (id != 0).then_some(id)
}

#[cfg(not(target_os = "linux"))]
pub fn volume_of(_path: &Path) -> Option<u64> {
    None
}

impl Stamp {
    pub fn of(meta: &Metadata) -> Self {
        Self {
            size: meta.size(),
            mtime_ns: meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
        }
    }
}

/// A content fingerprint. For a file, the BLAKE3 hash of its contents; for a
/// folder, a hash over the relative path and content hash of every file inside.
pub fn fingerprint(path: &Path) -> io::Result<[u8; 32]> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        let mut entries = Vec::new();
        collect(path, Path::new(""), &mut entries)?;
        entries.sort();
        let mut h = blake3::Hasher::new();
        for (rel, digest) in entries {
            h.update(rel.as_bytes());
            h.update(&[0]);
            h.update(&digest);
        }
        Ok(*h.finalize().as_bytes())
    } else {
        hash_file(path)
    }
}

fn hash_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(*h.finalize().as_bytes())
}

fn collect(root: &Path, rel: &Path, out: &mut Vec<(String, [u8; 32])>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let child = rel.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &child, out)?;
        } else if kind.is_file() {
            out.push((
                child.to_string_lossy().into_owned(),
                hash_file(&root.join(&child))?,
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_share_fingerprints_and_edits_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("sub/x.txt"), "x").unwrap();
        let b = dir.path().join("b");
        fs::create_dir_all(b.join("sub")).unwrap();
        fs::write(b.join("sub/x.txt"), "x").unwrap();
        assert_eq!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
        fs::write(b.join("sub/x.txt"), "y").unwrap();
        assert_ne!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
    }
}
