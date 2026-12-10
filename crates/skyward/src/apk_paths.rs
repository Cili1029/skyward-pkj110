//! Find the installed APKs for the visible thaw rows using PackageManager's settings.

use crate::package_state::{Reader, Value};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const SETTINGS_DIR: &str = "/data/system";
const MAX_SETTINGS: u64 = 24 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 512;
const MAX_CANDIDATES: usize = 2048;

pub(super) fn for_packages(packages: &[String]) -> HashMap<String, Vec<PathBuf>> {
    if packages.is_empty() {
        return HashMap::new();
    }
    let wanted = packages.iter().map(String::as_str).collect();
    let paths = indexed_paths(Path::new(SETTINGS_DIR), &wanted);
    paths.into_iter().filter_map(|(package, path)| {
        let (root, relative) = recovery_path(&path)?;
        let files = at(&root, relative).or_else(|| {
            let system = skyward_vab::mount_point("system");
            (root == system.join("system")).then(|| at(&system, relative)).flatten()
        })?;
        Some((package, files))
    }).collect()
}

fn indexed_paths(dir: &Path, wanted: &HashSet<&str>) -> HashMap<String, String> {
    for name in ["packages-backup.xml", "packages.xml", "packages.xml.reservecopy"] {
        let path = dir.join(name);
        match read_settings(&path).and_then(|bytes| index(&bytes, wanted)) {
            Ok(paths) => return paths,
            Err(error) => {
                if !error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                    eprintln!("app metadata: could not use {name}: {error:#}");
                }
            }
        }
    }
    HashMap::new()
}

fn read_settings(path: &Path) -> Result<Vec<u8>> {
    let stat = path.symlink_metadata()?;
    ensure!(stat.is_file() && stat.len() <= MAX_SETTINGS, "invalid package index size or file type");
    let mut data = Vec::with_capacity(stat.len() as usize);
    fs::File::open(path)?.take(MAX_SETTINGS + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= MAX_SETTINGS, "package index grew beyond its limit");
    Ok(data)
}

fn index(data: &[u8], wanted: &HashSet<&str>) -> Result<HashMap<String, String>> {
    let mut paths = HashMap::new();
    let mut record = |name: Option<&str>, code: Option<&str>| {
        if let (Some(name), Some(code)) = (name, code) {
            if wanted.contains(name) && code.len() < 4096 {
                paths.insert(name.to_owned(), code.to_owned());
            }
        }
    };
    if !data.starts_with(b"ABX\0") {
        let options = roxmltree::ParsingOptions { nodes_limit: 250_000, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(std::str::from_utf8(data)?, options)?;
        let root = doc.root_element();
        ensure!(root.has_tag_name("packages"), "unexpected package index");
        for node in root.children().filter(|n| n.has_tag_name("package")) {
            record(node.attribute("name"), node.attribute("codePath"));
        }
        return Ok(paths);
    }

    let mut reader = Reader::start(data)?;
    let mut stack = Vec::new();
    let mut seen_root = false;
    let mut attributes = false;
    let (mut name, mut code) = (None, None);
    loop {
        let token = reader.take(1).context("package index ended before its closing tag")?[0];
        match token {
            0x32 => {
                let tag = reader.interned()?;
                if stack.is_empty() {
                    ensure!(!seen_root && tag == b"packages", "unexpected package index");
                    seen_root = true;
                } else if stack.len() == 1 && tag == b"package" {
                    (name, code) = (None, None);
                }
                ensure!(stack.len() < 64, "package index nested too deeply");
                stack.push(tag);
                attributes = true;
            }
            0x33 => {
                let tag = reader.interned()?;
                ensure!(stack.pop() == Some(tag), "mismatched package index closing tag");
                if stack.len() == 1 && tag == b"package" {
                    record(name.take(), code.take());
                }
                attributes = false;
            }
            0x11 => {
                ensure!(seen_root && stack.is_empty() && reader.finished(), "incomplete package index");
                return Ok(paths);
            }
            token if token & 0xf == 0xf => {
                ensure!(attributes, "misplaced package index attribute");
                let attr = reader.interned()?;
                let value = reader.value(token >> 4)?;
                if stack.len() == 2 && stack[1] == b"package" {
                    if let Value::Text(bytes) = value {
                        match attr {
                            b"name" => name = std::str::from_utf8(bytes).ok(),
                            b"codePath" => code = std::str::from_utf8(bytes).ok(),
                            _ => {}
                        }
                    }
                }
            }
            token if (4..=10).contains(&(token & 0xf)) => {
                reader.value(token >> 4)?;
                attributes = false;
            }
            _ => bail!("unexpected package index token {token:#04x}"),
        }
    }
}

/// Installed Android's `/system` is nested on the mounted system partition.
/// Product and other OEM partitions use the same roots as the recovery's mount page.
fn recovery_path(code: &str) -> Option<(PathBuf, &Path)> {
    let path = Path::new(code);
    if !code.starts_with('/') || code.contains('\0') || path.components().any(|part| matches!(part, Component::ParentDir)) {
        return None;
    }
    if let Ok(rest) = path.strip_prefix("/data/app") {
        return (!rest.as_os_str().is_empty()).then_some((PathBuf::from("/data/app"), rest));
    }
    let rest = code.strip_prefix('/')?;
    let (mut partition, mut within) = rest.split_once('/')?;
    if partition == "system" {
        if let Some((alias @ ("product" | "system_ext" | "vendor" | "odm"), tail)) = within.split_once('/') {
            (partition, within) = (alias, tail);
        }
    }
    let oem = partition.starts_with("my_") && partition.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !oem && !matches!(partition, "system" | "product" | "system_ext" | "vendor" | "odm" | "oem") {
        return None;
    }
    let within = Path::new(within);
    if within.as_os_str().is_empty() || within.is_absolute() {
        return None;
    }
    let mounted = skyward_vab::mount_point(partition);
    Some((if partition == "system" { mounted.join("system") } else { mounted }, within))
}

/// A file name can identify a data install directory, but only the manifest
/// identifies a factory app. Remember those read-only packages across pages.
#[derive(Default)]
pub(super) struct FactoryCatalog {
    ids: HashMap<PathBuf, Option<String>>,
}

fn child_dirs_or_apks(parent: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.take(MAX_CANDIDATES).flatten() {
            if let Ok(kind) = entry.file_type() {
                let path = entry.path();
                if kind.is_dir() || (kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("apk"))) {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort_unstable();
    paths
}

/// Android puts updated and downloaded APKs below `[~~random/]package-random`.
/// Only inspect a matching directory; read_apks verifies its manifest before display.
fn data_fallback(data: &Path, missing: &HashSet<String>) -> Vec<(String, Vec<PathBuf>)> {
    let mut found = Vec::new();
    let mut queue = child_dirs_or_apks(data);
    let mut remaining = MAX_CANDIDATES;
    while let Some(path) = queue.pop() {
        if remaining == 0 { break; }
        remaining -= 1;
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
        if path.parent() == Some(data) && name.starts_with("~~") {
            queue.extend(child_dirs_or_apks(&path));
            continue;
        }
        let package = name.split_once('-').map_or(name, |(id, _)| id);
        if missing.contains(package) && let Ok(relative) = path.strip_prefix(data) && let Some(files) = at(data, relative) {
            found.push((package.to_owned(), files));
        }
    }
    found
}

fn app_roots() -> Vec<PathBuf> {
    let system = skyward_vab::mount_point("system");
    let mut partitions = vec![system.join("system"), system];
    for partition in ["product", "system_ext", "vendor", "odm", "oem"] {
        partitions.push(skyward_vab::mount_point(partition));
    }
    for parent in [Path::new("/"), Path::new("/mnt")] {
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.take(MAX_DIR_ENTRIES).flatten() {
                if entry.file_name().to_str().is_some_and(|s| s.starts_with("my_")) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                    partitions.push(entry.path());
                }
            }
        }
    }
    let mut roots = Vec::new();
    for partition in partitions {
        for class in ["app", "priv-app", "del-app", "data-app"] {
            let root = partition.join(class);
            if root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                roots.push(root);
            }
        }
    }
    roots.sort_unstable();
    roots.dedup();
    roots
}

impl FactoryCatalog {
    pub(super) fn recover(
        &mut self, missing: &mut HashSet<String>, cancelled: impl Fn() -> bool, mut found: impl FnMut(&str, &[PathBuf]),
    ) {
        if missing.is_empty() || cancelled() { return; }
        for (package, files) in data_fallback(Path::new("/data/app"), missing) {
            if cancelled() { return; }
            if missing.contains(&package) && crate::apk_resources::package_id(&files[0]).as_ref() == Some(&package) {
                found(&package, &files);
                missing.remove(&package);
            }
        }
        if missing.is_empty() { return; }
        self.scan(&app_roots(), missing, cancelled, found, crate::apk_resources::package_id);
    }

    fn scan(
        &mut self, roots: &[PathBuf], missing: &mut HashSet<String>, cancelled: impl Fn() -> bool,
        mut found: impl FnMut(&str, &[PathBuf]), read_id: impl Fn(&Path) -> Option<String>,
    ) {
        let mut remaining = MAX_CANDIDATES;
        for root in roots {
            for child in child_dirs_or_apks(root) {
                if missing.is_empty() || remaining == 0 || cancelled() { return; }
                remaining -= 1;
                let Some(files) = child.file_name().and_then(|name| at(root, Path::new(name))) else { continue };
                let key = &files[0];
                if !self.ids.contains_key(key) && self.ids.len() < MAX_CANDIDATES {
                    self.ids.insert(key.clone(), read_id(key));
                }
                if let Some(Some(package)) = self.ids.get(key) && missing.remove(package) {
                    found(package, &files);
                }
            }
        }
    }
}

fn at(root: &Path, relative: &Path) -> Option<Vec<PathBuf>> {
    let root = root.canonicalize().ok()?;
    let code = root.join(relative).canonicalize().ok()?;
    if code == root || !code.starts_with(&root) {
        return None;
    }
    let is_apk = |path: &Path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("apk"));
    if !code.is_dir() {
        return (is_apk(&code) && code.is_file()).then_some(vec![code]);
    }
    let mut files = Vec::new();
    for (i, item) in fs::read_dir(&code).ok()?.enumerate() {
        if i >= MAX_DIR_ENTRIES {
            return None;
        }
        let Ok(item) = item else { continue };
        let path = item.path();
        if is_apk(&path) && item.file_type().is_ok_and(|t| t.is_file()) {
            files.push(path);
        }
    }
    files.sort_unstable();
    let base = files.iter().position(|p| p.file_name().is_some_and(|n| n == "base.apk"))
        .or_else(|| files.iter().position(|p| p.file_stem() == code.file_name()))
        .or_else(|| (files.len() == 1).then_some(0))?;
    let base = files.remove(base);
    files.insert(0, base);
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_top_level_packages_supply_the_code_path() {
        let wanted = ["com.sample"].into_iter().collect();
        let xml = br#"<packages><package codePath="/data/app/current" name="com.sample"><package name="com.sample" codePath="/data/app/nested"/></package><updated-package name="com.sample" codePath="/product/app/Factory"/><package name="other" codePath="/product/app/Other"/></packages>"#;
        let expected = HashMap::from([("com.sample".to_string(), "/data/app/current".to_string())]);
        assert_eq!(index(xml, &wanted).unwrap(), expected);
        // Interned package and attribute names, including a typed non-string attribute.
        let abx = b"ABX\0\x10\x32\xff\xff\0\x08packages\x32\xff\xff\0\x07package\
            \x2f\xff\xff\0\x08codePath\0\x11/data/app/current\x3f\xff\xff\0\x04name\xff\xff\0\x0acom.sample\
            \x6f\xff\xff\0\x06userId\0\0\x27\x10\x33\0\x01\x32\xff\xff\0\x0fupdated-package\
            \x3f\0\x03\0\x04\x2f\0\x02\0\x14/product/app/Factory\x33\0\x06\x33\0\0\x11";
        assert_eq!(index(abx, &wanted).unwrap(), expected);
        assert!(index(&abx[..abx.len() - 2], &wanted).is_err());
    }

    #[test]
    fn maps_installed_paths_and_refuses_paths_outside_app_storage() {
        assert_eq!(recovery_path("/system/priv-app/Setup"), Some(("/mnt/system/system".into(), Path::new("priv-app/Setup"))));
        assert_eq!(recovery_path("/system/product/app/One"), recovery_path("/product/app/One"));
        assert_eq!(recovery_path("/data/app/~~abc/Example/base.apk"), Some(("/data/app".into(), Path::new("~~abc/Example/base.apk"))));
        assert!(recovery_path("/my_product/app/Example").is_some());
        for path in ["/data/app", "/data/app/../misc", "/system//dev", "/data/misc/anything", "/dev/block", "../base.apk"] {
            assert!(recovery_path(path).is_none(), "{path}");
        }
    }

    #[test]
    fn oversized_or_missing_settings_leave_metadata_unavailable() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("packages.xml");
        assert!(for_packages(&[]).is_empty());
        assert!(read_settings(&settings).is_err());
        fs::File::create(&settings).unwrap().set_len(MAX_SETTINGS + 1).unwrap();
        assert!(read_settings(&settings).is_err());
    }

    #[test]
    fn unreadable_main_index_can_use_the_reserve_copy() {
        let dir = tempfile::tempdir().unwrap();
        let wanted = ["app.one"].into_iter().collect();
        fs::write(dir.path().join("packages.xml"), b"ABX\0bad").unwrap();
        fs::write(dir.path().join("packages.xml.reservecopy"), br#"<packages><package name="app.one" codePath="/my_product/app/One"/></packages>"#).unwrap();
        let paths = indexed_paths(dir.path(), &wanted);
        assert_eq!(paths.get("app.one").map(String::as_str), Some("/my_product/app/One"));
    }

    #[test]
    fn fallback_matches_randomized_install_directories_and_uses_manifest_names_for_factory_apps() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        for folder in ["~~first/com.example-extra", "~~second/com.example.other-extra"] {
            fs::create_dir_all(data.join(folder)).unwrap();
            fs::write(data.join(folder).join("base.apk"), []).unwrap();
        }
        let wanted = HashSet::from(["com.example".to_string()]);
        let matches = data_fallback(&data, &wanted);
        assert_eq!(matches.len(), 1);
        assert!(matches[0].1[0].ends_with("~~first/com.example-extra/base.apk"));

        let root = dir.path().join("priv-app");
        fs::create_dir_all(root.join("OppoSearch")).unwrap();
        fs::write(root.join("OppoSearch/OppoSearch.apk"), []).unwrap();
        let mut catalog = FactoryCatalog::default();
        let mut hits = Vec::new();
        let mut visit = |package: &str, files: &[PathBuf]| hits.push((package.to_owned(), files.to_vec()));
        let identify = |path: &Path| path.ends_with("OppoSearch.apk").then(|| "com.example".into());
        let roots = [root];
        catalog.scan(&roots, &mut wanted.clone(), || false, &mut visit, identify);
        catalog.scan(&roots, &mut wanted.clone(), || false, &mut visit, |_| panic!("the same factory manifest should be cached"));
        assert_eq!(hits.len(), 2);
        assert!(hits[0].1[0].ends_with("OppoSearch/OppoSearch.apk"));
        catalog.recover(&mut HashSet::new(), || true, |_, _| panic!("cancelled"));
    }

    #[test]
    fn late_language_split_reaches_the_reader_from_the_install_directory() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("sample");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("base.apk"), []).unwrap();
        for n in 0..80 {
            fs::write(app.join(format!("feature{n}.apk")), []).unwrap();
        }
        let chinese = app.join("split_config.zh.apk");
        fs::write(&chinese, []).unwrap();
        let files = at(root.path(), Path::new("sample")).unwrap();
        let order = crate::apk_resources::read_order(&files, "zh-CN");
        assert!(order[0].ends_with("base.apk"));
        assert!(order[1].ends_with("split_config.zh.apk"));
        assert_eq!(order.len(), 32);
    }

    #[test]
    fn reads_only_this_install_directory_and_orders_the_base_first() {
        let root = tempfile::tempdir().unwrap();
        let setup = root.path().join("Setup");
        fs::create_dir(&setup).unwrap();
        for file in ["split_config.zh.apk", "Setup.apk", "split_config.xxhdpi.apk", "native.so"] {
            fs::write(setup.join(file), []).unwrap();
        }
        let files = at(root.path(), Path::new("Setup")).unwrap();
        let names: Vec<_> = files.iter().map(|p| p.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(names, ["Setup.apk", "split_config.xxhdpi.apk", "split_config.zh.apk"]);
        assert_eq!(at(root.path(), Path::new("Setup/Setup.apk")).unwrap(), files[..1]);
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            fs::write(other.path().join("base.apk"), []).unwrap();
            std::os::unix::fs::symlink(other.path(), root.path().join("escape")).unwrap();
            assert!(at(root.path(), Path::new("escape")).is_none());
        }
    }
}
