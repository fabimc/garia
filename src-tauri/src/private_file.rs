//! Files that belong to the owner and are always whole.
//!
//! The bytes go to a new `0600` file that is renamed over the old one once
//! they are on the disk. So nobody else can read the file for a moment before
//! the mode is set, and a crash in the middle leaves the last good copy.

use std::{fs, io, io::Write, path::Path};

pub fn write(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    // Two writers of one file must not share a half-written copy.
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    name.push(format!(".{}-{serial}.tmp", std::process::id()));
    let tmp = dir.join(name);

    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes.as_ref())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
        return written;
    }
    if let Ok(dir) = fs::File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_write_replaces_the_file_and_closes_it_to_others() {
        let dir = std::env::temp_dir().join(format!("garia-private-{}", std::process::id()));
        let path = dir.join("a.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "a much longer old version").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        write(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no temporary left");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_write_that_fails_leaves_the_old_file() {
        let dir = std::env::temp_dir().join(format!("garia-private-fail-{}", std::process::id()));
        let path = dir.join("taken");
        fs::create_dir_all(path.join("child")).unwrap();
        assert!(write(&path, "x").is_err());
        assert!(path.join("child").is_dir());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
