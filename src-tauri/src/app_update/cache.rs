use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use tauri::{AppHandle, Manager};

const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn path(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_cache_dir().ok()?.join("pending-update.bin"))
}

pub(super) fn restore(path: &Path, verify: impl FnOnce(&[u8]) -> bool) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let length = metadata.len();
    if !metadata.is_file() || length == 0 || length > MAX_PACKAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(MAX_PACKAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return None;
    }
    verify(&bytes).then_some(bytes)
}

fn unique_stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{now}", std::process::id())
}

pub(super) fn persist(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Ok(());
    }
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension(format!("{}.tmp", unique_stamp()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestCache(PathBuf);

    impl Drop for TestCache {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn replaces_the_pending_package_and_restores_only_bytes_accepted_by_the_verifier() {
        let file = TestCache(
            std::env::temp_dir().join(format!("pc-timer-update-test-{}.bin", unique_stamp())),
        );
        assert!(restore(&file.0, |_| true).is_none());
        persist(&file.0, b"old package").unwrap();
        persist(&file.0, b"new package").unwrap();
        assert!(restore(&file.0, |bytes| bytes == b"old package").is_none());
        assert_eq!(
            restore(&file.0, |bytes| bytes == b"new package"),
            Some(b"new package".to_vec())
        );
    }
}
