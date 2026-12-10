//! Read the package-level state Android stores for one user in ABX v0.

use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

const DISABLED: i32 = 2;
const ENABLED: i32 = 1;
const ROOT: &[u8] = b"package-restrictions";
const PKG: &[u8] = b"pkg";

#[cfg(target_os = "android")]
const DIR: &str = "/data/system/users/0";
#[cfg(target_os = "android")]
const MAIN: &str = "package-restrictions.xml";
#[cfg(target_os = "android")]
const RESERVE: &str = "package-restrictions.xml.reservecopy";
#[cfg(target_os = "android")]
const BACKUP: &str = "package-restrictions-backup.xml";
#[cfg(target_os = "android")]
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[cfg(target_os = "android")]
mod write;
#[cfg(target_os = "android")]
pub use write::{change, list};

#[cfg(any(target_os = "android", all(unix, test)))]
#[derive(Debug)]
pub(super) struct StorageBusy(pub &'static str);

#[cfg(any(target_os = "android", all(unix, test)))]
impl std::fmt::Display for StorageBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is using the storage", self.0)
    }
}

#[cfg(any(target_os = "android", all(unix, test)))]
impl std::error::Error for StorageBusy {}

#[cfg(any(target_os = "android", all(unix, test)))]
fn lock_for_thaw(directory: &std::fs::File) -> Result<()> {
    use std::{io, os::fd::AsRawFd};
    loop {
        if unsafe { libc::flock(directory.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => continue,
            io::ErrorKind::WouldBlock => return Err(StorageBusy("another package-state operation").into()),
            _ => return Err(error).context("lock package-state directory"),
        }
    }
}

#[cfg(all(unix, test))]
#[test]
fn only_lock_contention_is_reported_as_busy() {
    let dir = tempfile::tempdir().unwrap();
    let first = std::fs::File::open(dir.path()).unwrap();
    let second = std::fs::File::open(dir.path()).unwrap();
    lock_for_thaw(&first).unwrap();
    assert!(lock_for_thaw(&second).unwrap_err().is::<StorageBusy>());
    drop(first);
    lock_for_thaw(&second).unwrap();
}

#[derive(Default)]
struct Package<'a> {
    name: Option<&'a [u8]>,
    enabled: Option<(i32, usize)>,
    installed: Option<bool>,
}

impl Package<'_> {
    fn eligible(&self) -> bool {
        self.installed.unwrap_or(true) && self.enabled.is_some_and(|(state, _)| state == DISABLED)
    }
}

pub(super) enum Value<'a> {
    Text(&'a [u8]),
    Int(i32, usize),
    Bool(bool),
    Other,
}

pub(super) struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
    strings: Vec<&'a [u8]>,
}

impl<'a> Reader<'a> {
    pub(super) fn start(data: &'a [u8]) -> Result<Self> {
        ensure!(data.starts_with(b"ABX\0"), "expected Android binary XML (ABX version 0)");
        let mut reader = Reader { data, offset: 4, strings: Vec::new() };
        ensure!(reader.take(1)? == [0x10], "missing ABX start of document");
        Ok(reader)
    }

    pub(super) fn finished(&self) -> bool {
        self.offset == self.data.len()
    }

    pub(super) fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let end = self.offset + size;
        let bytes = self.data.get(self.offset..end).context("truncated ABX token")?;
        self.offset = end;
        Ok(bytes)
    }

    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }

    fn text(&mut self) -> Result<&'a [u8]> {
        let size = self.short()?;
        self.take(usize::from(size))
    }

    pub(super) fn interned(&mut self) -> Result<&'a [u8]> {
        let index = self.short()?;
        if index == u16::MAX {
            let text = self.text()?;
            if self.strings.len() < usize::from(u16::MAX) {
                self.strings.push(text);
            }
            Ok(text)
        } else {
            self.strings.get(usize::from(index)).copied().context("invalid ABX string reference")
        }
    }

    pub(super) fn value(&mut self, kind: u8) -> Result<Value<'a>> {
        let value = match kind {
            1 => Value::Other,
            2 => Value::Text(self.text()?),
            3 => Value::Text(self.interned()?),
            4 | 5 => {
                self.text()?; // Both byte array encodings use a 16-bit byte count.
                Value::Other
            }
            6 | 7 => {
                let offset = self.offset;
                Value::Int(i32::from_be_bytes(self.take(4)?.try_into()?), offset)
            }
            8 | 9 | 11 => {
                self.take(8)?;
                Value::Other
            }
            10 => {
                self.take(4)?;
                Value::Other
            }
            12 => Value::Bool(true),
            13 => Value::Bool(false),
            _ => bail!("unsupported ABX value type {kind}"),
        };
        Ok(value)
    }
}

fn read_packages(data: &[u8]) -> Result<BTreeMap<&str, Package<'_>>> {
    let mut reader = Reader::start(data)?;
    let mut tags = Vec::new();
    let mut attributes = BTreeSet::new();
    let mut root_seen = false;
    let mut accepting_attributes = false;
    let mut current = None;
    let mut packages = BTreeMap::new();
    loop {
        let token = reader.take(1)?[0];
        match token {
            0x32 => {
                let tag = reader.interned()?;
                if tags.is_empty() {
                    ensure!(!root_seen && tag == ROOT, "expected one package-restrictions root");
                    root_seen = true;
                } else if tags.len() == 1 && tag == PKG {
                    current = Some(Package::default());
                }
                tags.push(tag);
                attributes.clear();
                accepting_attributes = true;
            }
            0x33 => {
                let tag = reader.interned()?;
                ensure!(tags.pop() == Some(tag), "mismatched ABX closing tag");
                if tags.len() == 1 && tag == PKG {
                    let package = current.take().context("missing package record")?;
                    let name = std::str::from_utf8(package.name.context("unnamed package record")?)?;
                    ensure!(!name.is_empty(), "empty package name");
                    ensure!(packages.insert(name, package).is_none(), "duplicate package record {name}");
                }
                accepting_attributes = false;
            }
            0x11 => {
                ensure!(root_seen && tags.is_empty() && reader.finished(), "incomplete ABX document or trailing data");
                return Ok(packages);
            }
            token if token & 0xf == 0xf => {
                ensure!(accepting_attributes, "ABX attribute outside an opening tag");
                let name = reader.interned()?;
                ensure!(attributes.insert(name), "duplicate ABX attribute");
                let value = reader.value(token >> 4)?;
                if tags.as_slice() != [ROOT, PKG] {
                    continue;
                }
                let package = current.as_mut().context("missing package record")?;
                match (name, value) {
                    (b"name", Value::Text(name)) => package.name = Some(name),
                    (b"enabled", Value::Int(state, offset)) => package.enabled = Some((state, offset)),
                    (b"inst", Value::Bool(installed)) => package.installed = Some(installed),
                    (b"name" | b"enabled" | b"inst", _) => bail!("unexpected type for a package attribute"),
                    _ => {}
                }
            }
            // Text, comments and similar tokens do not carry package state.
            token if (4..=10).contains(&(token & 0xf)) => {
                reader.value(token >> 4)?;
                accepting_attributes = false;
            }
            _ => bail!("unexpected ABX token 0x{token:02x}"),
        }
    }
}

fn plan_thaw(data: &[u8], name: &str) -> Result<Vec<u8>> {
    let packages = read_packages(data)?;
    let package = packages.get(name).with_context(|| format!("no package record for {name}"))?;
    ensure!(package.eligible(), "{name} is not an installed package in state {DISABLED} (pm disable)");
    let (_, offset) = package.enabled.context("missing enabled attribute")?;
    let mut preview = data.to_vec();
    preview[offset..offset + 4].copy_from_slice(&ENABLED.to_be_bytes());
    Ok(preview)
}

#[cfg(any(target_os = "android", test))]
fn interrupted_needs_restore(before: &[u8], after: &[u8], main: &[u8], reserve: &[u8]) -> Result<bool> {
    if main == reserve {
        // Both copies already match. Keep a completed thaw, or keep
        // newer settings if Android has since rewritten both copies.
        read_packages(main)?;
        return Ok(false);
    }
    ensure!(
        [main, reserve].into_iter().all(|data| data == before || data == after),
        "package state differs from the temporary backup; the backup was kept"
    );
    Ok(true)
}

#[cfg(target_os = "android")]
fn check_data() -> Result<()> {
    use std::path::Path;
    ensure!(
        skyward_config::ramdisk::in_recovery() && skyward_sys::prop("ro.boot.prjname").as_deref() == Some("24019"),
        "app recovery requires Skyward on PKJ110"
    );
    ensure!(
        skyward_block::mount::is_mount_point(Path::new(skyward_crypto::data::MOUNT))?,
        "/data is not mounted. Open internal storage in Skyward and try again."
    );
    Ok(())
}

#[cfg(target_os = "android")]
pub fn supported_build() -> bool {
    // ColorOS records its release in my_manifest. The system build
    // properties available to Recovery can report the Android build ID.
    const MANIFEST: &str = "/my_manifest/build.prop";
    skyward_sys::prop("ro.boot.prjname").as_deref() == Some("24019")
        && std::fs::read_to_string(MANIFEST).is_ok_and(|props| is_supported_manifest(&props))
}

#[cfg(any(target_os = "android", test))]
fn is_supported_manifest(props: &str) -> bool {
    props.lines().find_map(|line| line.strip_prefix("ro.build.display.id=")) == Some("PKJ110_15.0.1.622(CN01)")
}

#[cfg(target_os = "android")]
pub fn inspect_owner(name: Option<&str>) -> Result<()> {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    check_data()?;
    let read = |name: &str| -> Result<Option<Vec<u8>>> {
        let path = Path::new(DIR).join(name);
        let Some(file) = write::open(&path)? else {
            println!("{name}: missing");
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let label_bytes = write::label(&file).unwrap_or_default();
        let label = String::from_utf8_lossy(&label_bytes);
        let verity = match write::verity(&file) {
            Ok(true) => "yes",
            Ok(false) => "no",
            Err(_) => "unknown",
        };
        let bytes = write::contents(file, &path, MAX_BYTES)?;
        println!(
            "{name}: {} bytes, uid={}, gid={}, mode={:04o}, label={}, fs-verity={verity}",
            bytes.len(), metadata.uid(), metadata.gid(), metadata.mode() & 0o7777, label.trim_end_matches('\0')
        );
        Ok(Some(bytes))
    };

    println!("Android user 0  |  read-only  |  {DIR}");
    if let Ok(domain) = fs::read_to_string("/proc/self/attr/current") {
        println!("SELinux context: {}", domain.trim_end_matches(['\0', '\n']));
    }
    let main = read(MAIN)?;
    let backup = read(BACKUP)?;
    let reserve = read(RESERVE)?;
    // Android prefers its temporary backup when present, then the main
    // file, then the reserve. Avoid simulating recovery from damaged copies.
    let (source, data) = backup
        .as_deref()
        .map(|data| (BACKUP, data))
        .or_else(|| main.as_deref().map(|data| (MAIN, data)))
        .or_else(|| reserve.as_deref().map(|data| (RESERVE, data)))
        .context("no package state file found for user 0")?;
    println!("Reading {source}");
    let packages = read_packages(data).with_context(|| format!("parse {source}"))?;
    let reserve_matches = match (&main, &reserve) {
        (Some(main), Some(reserve)) => {
            let matches = main == reserve;
            println!("Main and reserve: {}", if matches { "match" } else { "differ" });
            matches
        }
        _ => false,
    };
    if let Some(name) = name {
        ensure!(source == MAIN && reserve_matches, "preview requires matching main and reserve files and no temporary backup");
        let preview = plan_thaw(data, name)?;
        let after = read_packages(&preview)?;
        ensure!(
            after.get(name).and_then(|package| package.enabled).is_some_and(|(state, _)| state == ENABLED),
            "could not verify the preview"
        );
        println!("{name}: enabled {DISABLED} -> {ENABLED} (preview only)");
    } else {
        let mut count = 0;
        for (name, package) in packages {
            if package.eligible() {
                count += 1;
                println!("{name}");
            }
        }
        println!("{count} installed package(s) with enabled={DISABLED}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_the_coloros_release_from_the_manifest() {
        assert!(is_supported_manifest(
            "ro.build.display.id.show=PKJ110_15.0.1.622(CN01)\r\nro.build.display.id=PKJ110_15.0.1.622(CN01)\r\n"
        ));
        assert!(!is_supported_manifest("ro.build.display.id=AP3A.240617.008 dev-keys\n"));
        assert!(!is_supported_manifest("ro.build.display.id.show=PKJ110_15.0.1.622(CN01)\n"));
        assert!(!is_supported_manifest("ro.build.display.id=PKJ110_15.0.1.623(CN01)\n"));
    }

    // Full ABX document. A component has the same name as the target and
    // the other package shares the interned attribute name with the target.
    fn sample() -> Vec<u8> {
        b"ABX\0\x10\x32\xff\xff\0\x14package-restrictions\
          \x32\xff\xff\0\x03pkg\x2f\xff\xff\0\x04name\0\x05app.a\
          \x6f\xff\xff\0\x07enabled\0\0\0\x02\
          \x32\xff\xff\0\x09component\x2f\0\x02\0\x05app.a\x6f\0\x03\0\0\0\x02\x33\0\x04\
          \x33\0\x01\
          \x32\0\x01\x2f\0\x02\0\x05app.b\x6f\0\x03\0\0\0\x03\x33\0\x01\
          \x32\0\x01\x2f\0\x02\0\x05app.c\x6f\0\x03\0\0\0\x02\xdf\xff\xff\0\x04inst\x33\0\x01\
          \x33\0\0\x11".to_vec()
    }

    #[test]
    fn preview_changes_only_the_installed_pm_disabled_package() -> Result<()> {
        let data = sample();
        let before = read_packages(&data)?;
        let preview = plan_thaw(&data, "app.a")?;
        let after = read_packages(&preview)?;
        assert_eq!(after["app.a"].enabled.map(|(state, _)| state), Some(ENABLED));
        assert_eq!(after["app.b"].enabled, before["app.b"].enabled);
        assert_eq!(after["app.c"].enabled, before["app.c"].enabled);
        assert_eq!(data.iter().zip(&preview).filter(|(a, b)| a != b).count(), 1);
        for name in ["app.b", "app.c", "unknown"] {
            assert!(plan_thaw(&data, name).is_err());
        }
        Ok(())
    }

    #[test]
    fn interrupted_thaw_restores_a_split_pair_without_overwriting_newer_settings() -> Result<()> {
        let before = sample();
        let after = plan_thaw(&before, "app.a")?;
        let mut newer = before.clone();
        let (_, offset) = read_packages(&before)?["app.b"].enabled.unwrap();
        newer[offset..offset + 4].copy_from_slice(&ENABLED.to_be_bytes());

        assert!(interrupted_needs_restore(&before, &after, &before, &after)?);
        assert!(interrupted_needs_restore(&before, &after, &after, &before)?);
        for consistent in [&before, &after, &newer] {
            assert!(!interrupted_needs_restore(&before, &after, consistent, consistent)?);
        }
        assert!(interrupted_needs_restore(&before, &after, &newer, &after).is_err());
        assert!(interrupted_needs_restore(&before, &after, b"invalid", b"invalid").is_err());
        Ok(())
    }

    #[test]
    fn rejects_invalid_or_incomplete_documents() {
        let data = sample();
        for length in 0..data.len() {
            assert!(read_packages(&data[..length]).is_err());
        }
        let mut duplicate = data;
        let name = duplicate.windows(5).position(|bytes| bytes == b"app.b").unwrap();
        duplicate[name + 4] = b'a';
        assert!(read_packages(&duplicate).is_err());
    }
}
