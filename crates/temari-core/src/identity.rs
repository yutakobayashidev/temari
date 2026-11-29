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
