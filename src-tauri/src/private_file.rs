//! Files that belong to the owner and are always whole.
//!
//! The bytes go to a new `0600` file that is renamed over the old one once
//! they are on the disk. So nobody else can read the file for a moment before
//! the mode is set, and a crash in the middle leaves the last good copy.
//!
//! A file that cannot be read back is moved aside, not started over: the next
//! save would put an empty list where someone's logins were.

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

/// `None` when there is no such file, or when what is there makes no sense —
/// then it has been kept under another name.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let error = match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => return Some(value),
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => e.to_string(),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut aside = path.as_os_str().to_os_string();
    aside.push(format!(".broken-{now}"));
    match fs::rename(path, &aside) {
        Ok(()) => eprintln!(
            "[garia] Could not read {}: {error}. Kept it as {}",
            path.display(),
            Path::new(&aside).display()
        ),
        Err(e) => eprintln!("[garia] Could not read {}: {error}, nor move it: {e}", path.display()),
    }
    None
}

/// Closes a folder to everyone else. aria2 writes its session file itself,
/// with the headers of every unfinished download in it, and not at `0600`.
pub fn close_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_makes_no_sense_is_kept_under_another_name() {
        let dir = std::env::temp_dir().join(format!("garia-broken-{}", std::process::id()));
        close_dir(&dir).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let path = dir.join("logins.json");
        assert_eq!(read_json::<Vec<String>>(&path), None);

        write(&path, r#"["a"]"#).unwrap();
        assert_eq!(read_json::<Vec<String>>(&path), Some(vec!["a".to_string()]));

        write(&path, r#"["a", "b"#).unwrap();
        assert_eq!(read_json::<Vec<String>>(&path), None);
        assert!(!path.exists());
        let kept = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(kept).unwrap(), r#"["a", "b"#);
        fs::remove_dir_all(&dir).unwrap();
    }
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
