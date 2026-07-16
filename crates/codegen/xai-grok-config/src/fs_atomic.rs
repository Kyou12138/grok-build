//! Atomic file writes, shared by the managed-cache marker and the signature
//! sidecar writers.

use std::path::Path;

/// Atomic temp + rename so a torn write can't leave a half-written file. The temp
/// name is unique per writer (pid + counter) and `create_new`, so concurrent
/// writers don't collide. `mode` (unix only) is applied at temp-file creation, so
/// the final file never exists with looser permissions.
///
/// On Windows, `std::fs::rename` fails when the destination already exists. We
/// remove the destination immediately before renaming so repeated writes to the
/// same path (managed cache / signature sidecars) succeed. There is a brief
/// window where the destination is absent; that matches common
/// write-tmp-then-replace patterns on Windows when `MoveFileEx` replace is not
/// used.
pub(crate) fn write_atomically(
    final_path: &Path,
    contents: &str,
    mode: Option<u32>,
) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static WRITE_NONCE: AtomicU64 = AtomicU64::new(0);

    let dir = final_path.parent().unwrap_or_else(|| Path::new("."));
    let name = final_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    let nonce = WRITE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{name}.{}.{nonce}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let result = options
        .open(&tmp)
        .and_then(|mut f| f.write_all(contents.as_bytes()))
        .and_then(|()| replace_file(&tmp, final_path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Rename `tmp` onto `final_path`, replacing any existing destination.
fn replace_file(tmp: &Path, final_path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Windows rename is not overwrite-by-default (unlike POSIX rename(2)).
        match std::fs::remove_file(final_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    std::fs::rename(tmp, final_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "xai-grok-config-fs-atomic-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn write_atomically_creates_new_file() {
        let dir = temp_dir();
        let path = dir.join("marker.json");
        write_atomically(&path, r#"{"v":1}"#, None).expect("first write");
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"v":1}"#);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Regression: managed cache / signature sidecars rewrite the same path.
    /// On Windows, a plain rename over an existing file fails without replace.
    #[test]
    fn write_atomically_overwrites_existing_destination() {
        let dir = temp_dir();
        let path = dir.join("managed_config_cache.json");
        write_atomically(&path, "first", None).expect("first write");
        write_atomically(&path, "second", None).expect("overwrite write");
        assert_eq!(fs::read_to_string(&path).unwrap(), "second");
        let _ = fs::remove_dir_all(&dir);
    }
}
