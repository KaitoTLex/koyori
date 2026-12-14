//! Fixed offline extractor. No plugin, shell, provider, environment or user argv.
use super::*;
use std::{
    io::{Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Child, Command, Stdio},
};
const READY: &str = "EPERM:create,write-open,read-open,unix,connect,inet,inet6,worker";
pub const MAX: usize = 480;

fn restrict() -> bool {
    #[cfg(target_arch = "x86_64")]
    let arch = 0xc000003e;
    #[cfg(target_arch = "aarch64")]
    let arch = 0xc00000b7;
    // seccomp_data: nr at 0, audit architecture at 4. No compatibility ABI.
    let stmt = |code, k, jt, jf| libc::sock_filter { code, k, jt, jf };
    let mut rules = vec![
        stmt(0x20, 4, 0, 0),
        stmt(0x15, arch, 1, 0),
        stmt(6, libc::SECCOMP_RET_KILL_PROCESS, 0, 0),
        stmt(0x20, 0, 0, 0),
    ];
    for nr in [
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_rt_sigreturn,
        libc::SYS_brk,
        libc::SYS_munmap,
    ] {
        rules.push(stmt(0x15, nr as u32, 0, 1));
        rules.push(stmt(6, libc::SECCOMP_RET_ALLOW, 0, 0));
    }
    rules.push(stmt(6, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32, 0, 0));
    let filter = libc::sock_fprog {
        len: rules.len() as u16,
        filter: rules.as_mut_ptr(),
    };
    // Trusted single-thread bootstrap only. Close everything except the two
    // unidirectional pipes before enabling the filter or reading any bytes.
    unsafe {
        libc::syscall(libc::SYS_close_range, 2u32, u32::MAX, 0) == 0
            && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &filter) == 0
    }
}
fn probes() -> bool {
    fn denied(rc: i32) -> bool {
        rc == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    // No network destinations, worker handles or real session identifiers needed.
    unsafe {
        denied(libc::open(
            c"/koyori-fixture-denial".as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_WRONLY,
            0o600,
        )) && denied(libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY))
            && denied(libc::open(c"/proc/self/status".as_ptr(), libc::O_RDONLY))
            && denied(libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0))
            && denied(libc::connect(-1, std::ptr::null(), 0))
            && denied(libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0))
            && denied(libc::socket(libc::AF_INET6, libc::SOCK_STREAM, 0))
            && denied(libc::kill(0, 0))
    }
}
pub fn run() -> ! {
    if restrict() && probes() {
        // No process IO wrappers after lockdown. One request at a time.
        let send =
            |s: &str| unsafe { libc::write(1, s.as_ptr().cast(), s.len()) == s.len() as isize };
        if send(READY) && send("\n") {
            let mut data = [0u8; 4096];
            loop {
                let mut n = 0;
                while n < data.len() {
                    if unsafe { libc::read(0, data[n..].as_mut_ptr().cast(), 1) } != 1 {
                        unsafe { libc::_exit(0) }
                    }
                    if data[n] == b'\n' {
                        break;
                    }
                    n += 1;
                }
                let Ok(request) = std::str::from_utf8(&data[..n]) else {
                    break;
                };
                let parts = request.split('\t').collect::<Vec<_>>();
                let &[_, depth, question, source, link] = parts.as_slice() else {
                    break;
                };
                let focus = if question.is_empty() {
                    "Start with"
                } else {
                    question
                };
                let lesson = match depth {
                    "0" => "",
                    "2" => {
                        " A module groups related names; imports show dependencies, not execution order."
                    }
                    _ => " Verify the report against source.",
                };
                let reply = format!("{focus}: {link} | {source}. Intent uncertain.{lesson}");
                if !send(&reply[..reply.floor_char_boundary(MAX)]) || !send("\n") {
                    break;
                }
            }
        }
    }
    unsafe { libc::_exit(1) }
}
pub struct Session(Child);
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Session {
    pub fn id(&self) -> u32 {
        self.0.id()
    }
    pub fn start() -> Result<Self> {
        let mut cmd = Command::new("/proc/self/exe");
        cmd.arg("--docs-fixture")
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0
                    || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) < 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut s = Self(cmd.spawn()?);
        child::nonblocking(s.0.stdin.as_ref().unwrap())?;
        ensure!(s.receive()? == READY, "sandbox unavailable");
        Ok(s)
    }
    pub fn request(&mut self, frame: &str) -> Result<String> {
        ensure!(frame.len() < 4096 && !frame.contains('\n'), "frame limit");
        self.0
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{frame}\n").as_bytes())?;
        self.receive()
    }
    fn receive(&mut self) -> Result<String> {
        let pipe = self.0.stdout.as_mut().unwrap();
        let mut fd = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let mut result = Vec::new();
        let start = Instant::now();
        while result.len() <= MAX && start.elapsed() < Duration::from_millis(250) {
            ensure!(
                unsafe { libc::poll(&mut fd, 1, 250) } == 1,
                "fixture timeout"
            );
            let mut buf = [0; MAX + 1];
            let n = pipe.read(&mut buf)?;
            ensure!(n > 0, "fixture exited");
            result.extend_from_slice(&buf[..n]);
            if result.last() == Some(&b'\n') && result.len() <= MAX + 1 {
                result.pop();
                let s = String::from_utf8(result)?;
                ensure!(s.chars().all(files::safe), "invalid response");
                return Ok(s);
            }
        }
        anyhow::bail!("fixture limit")
    }
}
