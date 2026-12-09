use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const JOURNAL: &str = ".skyward-app-thaw";
const JOURNAL_MAGIC: &[u8] = b"Skyward app thaw\x01";
const STAGED_MAIN: &str = ".skyward-app-thaw-stage-main";
const STAGED_RESERVE: &str = ".skyward-app-thaw-stage-reserve";
const LABEL: &[u8] = b"u:object_r:system_data_file:s0\0";
const SYSTEM: u32 = 1000;
// From <linux/fs.h> and <linux/fsverity.h>. The ioctl takes a read-only
// descriptor after all write descriptors to the staged inode are closed.
const FS_IOC_GETFLAGS: libc::c_int = (0x8000_6601u32 | ((size_of::<libc::c_long>() as u32) << 16)) as libc::c_int;
const FS_VERITY_FL: libc::c_int = 0x0010_0000;
const FS_IOC_ENABLE_VERITY: libc::c_int = 0x4080_6685;

pub(super) fn open(path: &Path) -> Result<Option<File>> {
    let file = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("open {}", path.display())),
    };
    ensure!(file.metadata()?.is_file(), "{} is not a regular file", path.display());
    Ok(Some(file))
}

pub(super) fn contents(file: File, path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).with_context(|| format!("read {}", path.display()))?;
    ensure!(bytes.len() as u64 <= max, "{} exceeds the size limit", path.display());
    Ok(bytes)
}

pub(super) fn label(file: &File) -> Result<Vec<u8>> {
    let mut bytes = [0u8; 256];
    let len = unsafe { libc::fgetxattr(file.as_raw_fd(), c"security.selinux".as_ptr(), bytes.as_mut_ptr().cast(), bytes.len()) };
    ensure!(len >= 0, "read SELinux label: {}", io::Error::last_os_error());
    Ok(bytes[..len as usize].to_vec())
}

pub(super) fn verity(file: &File) -> Result<bool> {
    let mut flags: libc::c_int = 0;
    let status = unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_GETFLAGS, &mut flags as *mut libc::c_int) };
    ensure!(status == 0, "read filesystem flags: {}", io::Error::last_os_error());
    Ok(flags & FS_VERITY_FL != 0)
}

fn read_system(dir: &Path, name: &str, check_metadata: bool) -> Result<Vec<u8>> {
    let path = dir.join(name);
    let file = open(&path)?.with_context(|| format!("{name} is missing"))?;
    if check_metadata {
        let stat = file.metadata()?;
        ensure!(
            stat.uid() == SYSTEM && stat.gid() == SYSTEM && stat.mode() & 0o7777 == 0o660 && system_label(&file)? && verity(&file)?,
            "{name} does not have the expected owner, permissions, label or fs-verity"
        );
    }
    contents(file, &path, MAX_BYTES)
}

struct Snapshot {
    main: Vec<u8>,
    reserve: Vec<u8>,
}

impl Snapshot {
    fn read(dir: &Path, check_metadata: bool) -> Result<Self> {
        check_android_backup(dir)?;
        Ok(Self {
            main: read_system(dir, MAIN, check_metadata)?,
            reserve: read_system(dir, RESERVE, check_metadata)?,
        })
    }

    fn matches(&self, data: &[u8]) -> bool {
        self.main == data && self.reserve == data
    }
}

fn check_android_backup(dir: &Path) -> Result<()> {
    match dir.join(BACKUP).symlink_metadata() {
        Ok(_) => bail!("Android has an unfinished package-state write"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).context("check Android's temporary backup"),
    }
}

struct Journal {
    name: String,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl Journal {
    fn new(name: &str, before: Vec<u8>) -> Result<Self> {
        ensure!(name.len() <= 255, "package name exceeds the backup format limit");
        let after = plan_thaw(&before, name)?;
        Ok(Self { name: name.into(), before, after })
    }

    fn read(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join(JOURNAL);
        let Some(file) = open(&path)? else { return Ok(None) };
        let stat = file.metadata()?;
        ensure!(stat.uid() == 0 && stat.mode() & 0o7777 == 0o600, "invalid Skyward backup permissions");
        let bytes = contents(file, &path, MAX_BYTES + 512)?;
        let body = bytes.strip_prefix(JOURNAL_MAGIC).context("invalid Skyward backup header")?;
        let (&length, body) = body.split_first().context("empty Skyward backup")?;
        let (name, data) = body.split_at_checked(usize::from(length)).context("truncated Skyward backup")?;
        Ok(Some(Self::new(std::str::from_utf8(name)?, data.to_vec())?))
    }

    fn save(&self, dir: &Path, directory: &File) -> Result<()> {
        let mut bytes = JOURNAL_MAGIC.to_vec();
        bytes.push(self.name.len().try_into()?);
        bytes.extend(self.name.as_bytes());
        bytes.extend(&self.before);
        let staged = Stage::new(&dir.join(STAGED_MAIN), &bytes, false)?;
        staged.replace(&dir.join(JOURNAL))?;
        directory.sync_all().context("sync the Skyward backup")
    }
}

fn clear_backup(dir: &Path, directory: &File) -> Result<()> {
    fs::remove_file(dir.join(JOURNAL)).context("remove temporary app thaw backup")?;
    directory.sync_all().context("sync after removing temporary app thaw backup")
}

struct Stage(PathBuf);

fn system_label(file: &File) -> Result<bool> {
    let label = label(file)?;
    Ok(label == LABEL || label == LABEL[..LABEL.len() - 1])
}

#[repr(C)]
struct VerityArgs {
    version: u32,
    hash_algorithm: u32,
    block_size: u32,
    salt_size: u32,
    salt_ptr: u64,
    sig_size: u32,
    reserved: u32,
    sig_ptr: u64,
    reserved2: [u64; 11],
}

impl Stage {
    fn new(path: &Path, data: &[u8], android_state: bool) -> Result<Self> {
        let mut writer = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
            .context("create a staged package-state file")?;
        let stage = Self(path.to_owned());
        writer.write_all(data).context("write staged package state")?;
        if android_state {
            let fd = writer.as_raw_fd();
            ensure!(unsafe { libc::fchown(fd, SYSTEM, SYSTEM) } == 0, "set staged owner: {}", io::Error::last_os_error());
            ensure!(unsafe { libc::fchmod(fd, 0o660) } == 0, "set staged mode: {}", io::Error::last_os_error());
            if !system_label(&writer)? {
                let status = unsafe { libc::fsetxattr(fd, c"security.selinux".as_ptr(), LABEL.as_ptr().cast(), LABEL.len(), 0) };
                ensure!(status == 0, "set staged SELinux label: {}", io::Error::last_os_error());
            }
        }
        writer.sync_all().context("sync a staged package-state file")?;
        drop(writer);
        if android_state {
            let reader = open(&stage.0)?.context("staged package state disappeared")?;
            let args = VerityArgs {
                version: 1, hash_algorithm: 1, block_size: 4096, salt_size: 0,
                salt_ptr: 0, sig_size: 0, reserved: 0, sig_ptr: 0, reserved2: [0; 11],
            };
            let status = unsafe { libc::ioctl(reader.as_raw_fd(), FS_IOC_ENABLE_VERITY, &args as *const VerityArgs) };
            ensure!(status == 0, "enable fs-verity on staged file: {}", io::Error::last_os_error());
            ensure!(verity(&reader)?, "staged package state is missing fs-verity");
            reader.sync_all().context("sync staged fs-verity")?;
            ensure!(contents(reader, &stage.0, MAX_BYTES)? == data, "staged package state did not verify");
        }
        Ok(stage)
    }

    fn replace(&self, dest: &Path) -> Result<()> {
        fs::rename(&self.0, dest).with_context(|| format!("replace {}", dest.display()))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct StagedPair {
    main: Stage,
    reserve: Stage,
}

impl StagedPair {
    fn new(dir: &Path, data: &[u8]) -> Result<Self> {
        Ok(Self {
            main: Stage::new(&dir.join(STAGED_MAIN), data, true)?,
            reserve: Stage::new(&dir.join(STAGED_RESERVE), data, true)?,
        })
    }

    /// Until the main is replaced, Android reads the old main.
    fn install(self, dir: &Path, directory: &File, data: &[u8]) -> Result<()> {
        self.reserve.replace(&dir.join(RESERVE))?;
        directory.sync_all().context("sync reserve copy")?;
        self.main.replace(&dir.join(MAIN))?;
        directory.sync_all().context("sync package state")?;
        ensure!(Snapshot::read(dir, true)?.matches(data), "the two written copies did not verify");
        Ok(())
    }
}

fn lock_owner_dir() -> Result<(&'static Path, File)> {
    check_data()?;
    ensure!(supported_build(), "app thaw requires PKJ110_15.0.1.622(CN01)");
    let dir = Path::new(DIR);
    let directory = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(dir)?;
    ensure!(unsafe { libc::flock(directory.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0, "package-state work is already running");
    for name in [STAGED_MAIN, STAGED_RESERVE] {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("remove unfinished app thaw file {name}")),
        }
    }
    Ok((dir, directory))
}

fn recover_interrupted(dir: &Path, directory: &File) -> Result<()> {
    let Some(journal) = Journal::read(dir)? else { return Ok(()) };
    (|| {
        let files = Snapshot::read(dir, true)?;
        if interrupted_needs_restore(&journal.before, &journal.after, &files.main, &files.reserve)? {
            StagedPair::new(dir, &journal.before)?.install(dir, directory, &journal.before)?;
        }
        clear_backup(dir, directory)
    })()
    .context("could not resolve the previous app thaw; no new change was started")
}

fn rollback(dir: &Path, directory: &File, before: &[u8]) -> Result<()> {
    check_android_backup(dir)?;
    // A failed verification may mean one copy is unreadable. Restore from
    // the saved bytes unless both originals still verify.
    if !Snapshot::read(dir, true).is_ok_and(|files| files.matches(before)) {
        StagedPair::new(dir, before)?.install(dir, directory, before)?;
    }
    clear_backup(dir, directory)
}

pub fn list() -> Result<Vec<String>> {
    let (dir, directory) = lock_owner_dir()?;
    recover_interrupted(dir, &directory)?;
    let files = Snapshot::read(dir, false)?;
    ensure!(files.matches(&files.main), "main and reserve package state files differ");
    Ok(read_packages(&files.main)?.into_iter().filter(|(_, p)| p.eligible()).map(|(name, _)| name.into()).collect())
}

pub fn change(name: &str) -> Result<()> {
    let (dir, directory) = lock_owner_dir()?;
    recover_interrupted(dir, &directory)?;
    let files = Snapshot::read(dir, true)?;
    ensure!(files.matches(&files.main), "main and reserve package state files differ");
    let journal = Journal::new(name, files.main)?;
    journal.save(dir, &directory)?;
    if let Err(write) = StagedPair::new(dir, &journal.after).and_then(|pair| pair.install(dir, &directory, &journal.after)) {
        return match rollback(dir, &directory, &journal.before) {
            Ok(()) => Err(write.context("app thaw failed; original state restored")),
            Err(restore) => Err(write.context(format!("app thaw failed; automatic recovery did not finish: {restore:#}"))),
        };
    }
    clear_backup(dir, &directory).context("app was enabled, but temporary backup cleanup did not finish")
}
