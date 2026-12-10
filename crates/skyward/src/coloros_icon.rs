//! ColorOS also ships complete launcher artwork keyed by the package ID.

use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(any(target_os = "android", all(unix, test)))]
pub(super) fn read(package: &str) -> Option<Vec<u8>> {
    read_from(Path::new("/my_stock/media/theme/uxicons/xhdpi"), package)
}

fn read_from(root: &Path, package: &str) -> Option<Vec<u8>> {
    if package.len() > 255 || !package.split('.').all(|part| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }) {
        return None;
    }
    let folder = root.join(package);
    if !folder.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    for variant in ["day.png", "mat.png", "peb.png", "nsd.png"] {
        let path = folder.join(variant);
        let Ok(stat) = path.symlink_metadata() else { continue };
        if !stat.is_file() || stat.len() > MAX_BYTES {
            continue;
        }
        let Ok(file) = File::open(path) else { continue };
        let mut bytes = Vec::with_capacity(stat.len() as usize);
        if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_ok()
            && bytes.len() as u64 <= MAX_BYTES
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Some(bytes);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_day_icon_only_from_its_package_directory() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("com.heytap.browser");
        std::fs::create_dir(&app).unwrap();
        for (name, data) in [("day.png", b"\x89PNG\r\n\x1a\nday".as_slice()), ("nsd.png", b"\x89PNG\r\n\x1a\nnsd")] {
            std::fs::write(app.join(name), data).unwrap();
        }
        assert!(read_from(root.path(), "com.heytap.browser").unwrap().ends_with(b"day"));
        assert!(read_from(root.path(), "../com.heytap.browser").is_none());
        std::os::unix::fs::symlink(app, root.path().join("com.other")).unwrap();
        assert!(read_from(root.path(), "com.other").is_none());
    }
}
