//! Symlink-safe atomic file writes, path normalization, and terminal control stripping.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn ensure_not_symlink(path: &Path, role: &str) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Refusing to access symlink {role} '{}': replace it with a regular path first.",
                path.display()
            ),
        ));
    }
    Ok(())
}

/// Atomically writes `contents` to `target`, refusing symlinks on `target` or its parent directory.
///
/// # Errors
/// Returns an `io::Error` if the target is a symlink or filesystem writes/renames fail.
pub fn atomic_write(target: &Path, contents: &[u8]) -> io::Result<()> {
    ensure_not_symlink(target, "target")?;
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    ensure_not_symlink(parent, "directory")?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{seq}"));
    let write_res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Strips ANSI CSI/OSC escape sequences and Unicode bidirectional control characters from untrusted text.
#[must_use]
pub fn sanitize_terminal_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1B' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('\x40'..='\x7E').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if matches!(
            ch,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        ) {
            continue;
        }
        if ch.is_control() && ch != '\t' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Converts `path` under `root` to a normalized POSIX relative path, rejecting `..` traversals.
#[must_use]
pub fn normalize_rel_path(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok().unwrap_or(path);
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(seg) => parts.push(seg.to_str()?.to_string()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        Some(".".to_string())
    } else {
        Some(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_ansi_and_bidi() {
        let dirty = "\x1b[31merror\x1b[0m \u{202E}txt.rs";
        assert_eq!(sanitize_terminal_text(dirty), "error txt.rs");
    }

    #[test]
    fn atomic_write_writes_and_refuses_symlinks() {
        let dir = std::env::temp_dir().join(format!("deslop-fs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ok.txt");
        atomic_write(&file, b"hello").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello");

        #[cfg(unix)]
        {
            let link = dir.join("sym.txt");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            let err = atomic_write(&link, b"bad").unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_rejects_parent_traversal() {
        let root = Path::new("/tmp/repo");
        assert_eq!(
            normalize_rel_path(root, Path::new("/tmp/repo/src/lib.rs")),
            Some("src/lib.rs".to_string())
        );
        assert_eq!(normalize_rel_path(root, Path::new("../etc/passwd")), None);
    }
}
