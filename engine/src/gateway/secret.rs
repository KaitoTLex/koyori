use anyhow::{Result, anyhow, ensure};
use serde::Deserialize;
use std::{
    env,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        io::AsRawFd,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(PartialEq, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Env(String),
    File(PathBuf),
    Argv(Vec<String>),
}
pub struct Secret(String);
impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
    fn parse(s: String) -> Result<Self> {
        let s = s.trim_end_matches(['\r', '\n']);
        ensure!(
            !s.is_empty() && s.len() <= 4096 && s.bytes().all(|b| b.is_ascii_graphic()),
            "invalid gateway key"
        );
        Ok(Self(s.into()))
    }
}
fn owned(m: &Metadata) -> bool {
    m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0
}
pub(super) fn private(m: &Metadata) -> bool {
    owned(m) && m.is_file() && m.nlink() == 1
}
impl Source {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Env(n) => {
                !n.is_empty() && n.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
            }
            Self::File(p) => p.is_absolute() && !p.starts_with("/nix/store"),
            Self::Argv(a) => a.first().is_some_and(|p| Path::new(p).is_absolute()),
        }
    }
    pub fn resolve(&self) -> Result<Secret> {
        ensure!(self.valid(), "invalid key reference");
        self.read()
            .and_then(Secret::parse)
            .map_err(|_| anyhow!("gateway key unavailable"))
    }
    fn read(&self) -> Result<String> {
        match self {
            Self::Env(n) => Ok(env::var(n)?),
            Self::File(p) => {
                let f = OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(p)?;
                ensure!(private(&f.metadata()?), "not private");
                let mut s = String::new();
                f.take(4099).read_to_string(&mut s)?;
                ensure!(s.len() < 4099, "too long");
                Ok(s)
            }
            Self::Argv(a) => helper(a),
        }
    }
}
fn helper(argv: &[String]) -> Result<String> {
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .env_clear()
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let result = (|| -> Result<String> {
        ensure!(
            unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == 0,
            "pipe"
        );
        let start = Instant::now();
        let mut bytes = vec![];
        loop {
            ensure!(start.elapsed() < Duration::from_secs(5), "timeout");
            let mut buf = [0; 4099];
            match pipe.read(&mut buf) {
                Ok(0) => {
                    if let Some(status) = child.try_wait()? {
                        ensure!(status.success(), "failed");
                        return Ok(String::from_utf8(bytes)?);
                    }
                }
                Ok(n) => {
                    bytes.extend_from_slice(&buf[..n]);
                    ensure!(bytes.len() < 4099, "too long");
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    if result.is_err() && child.try_wait()?.is_none() {
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        };
        child.wait()?;
    }
    result
}
/// Use a dedicated private directory beneath the trusted XDG state root.
pub fn save_key(dir: &Path, name: &str, input: &str) -> Result<PathBuf> {
    ensure!(
        dir.is_absolute()
            && !dir.starts_with("/nix/store")
            && super::identifier(name)
            && !name.contains('/'),
        "invalid key destination"
    );
    let key = Secret::parse(input.into())?;
    write_private(dir, name, key.expose().as_bytes())
}
pub(super) fn write_private(dir: &Path, name: &str, data: &[u8]) -> Result<PathBuf> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let m = dir.symlink_metadata()?;
    ensure!(m.is_dir() && owned(&m), "unsafe key directory");
    let dest = dir.join(name);
    if let Ok(m) = dest.symlink_metadata() {
        ensure!(private(&m), "unsafe key destination")
    }
    let tmp = dir.join(crate::id());
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, &dest)?;
        File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result?;
    Ok(dest)
}
