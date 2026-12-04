//! Durable, same-directory writes so a crash never leaves a half-written note.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `path` through a uniquely named temporary file and `rename`.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        counter
    ));

    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        match fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(first) => {
                // Windows cannot rename over an existing file. The fallback still writes a
                // complete replacement before exposing it; the note is never truncated.
                if path.exists() {
                    fs::remove_file(path)?;
                    fs::rename(&tmp, path)?;
                    Ok(())
                } else {
                    Err(first)
                }
            }
        }
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }

    // Flush the directory entry on Unix so the rename survives a power loss.
    #[cfg(unix)]
    if result.is_ok()
        && let Ok(dir) = File::open(parent)
    {
        let _ = dir.sync_all();
    }

    result
}
