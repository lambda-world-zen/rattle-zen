// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Runs received code with nothing ambient. The receiver starts its own executable again as
//! `sealed-run`; that fresh process limits itself, enters the macOS sandbox and becomes the program, so
//! the program never exists outside it. What is left to it is one pair of pipes to the receiver: its
//! input, one byte at a time of what it was granted, and its answer. Builds are closed off too
//! (`sealed-build`): no network, writes only to the build's folders, no user files but the kit.
//! Where the sandbox can't be entered nothing starts, so a host that can't isolate can't serve.
//! macOS keeps no hard cap on memory: it is watched, and a program can pass its limit for a moment.
//! If the receiver itself is killed, a running program sees its pipe close: it stops, or is given two
//! seconds to clean up.

use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NOT_SEALED: i32 = 125;

/// What one call may use, beside its deadline.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub cpu_ms: u64,
    pub memory_mib: u64,
    pub output: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { cpu_ms: 10_000, memory_mib: 512, output: 1 << 19 }
    }
}

/// How a call under way is told to stop: asked, which leaves a program its clean-up, or killed.
#[derive(Default)]
pub struct Stop(AtomicU8);

impl Stop {
    pub fn ask(&self) {
        self.0.fetch_max(1, SeqCst);
    }
    pub fn kill(&self) {
        self.0.store(2, SeqCst);
    }
    pub fn asked(&self) -> bool {
        self.0.load(SeqCst) > 0
    }
    fn killed(&self) -> bool {
        self.0.load(SeqCst) > 1
    }
}

/// What came of passing a request to stop to a program.
enum Told {
    Yes,
    /// Its pipe is in use; try again.
    Later,
    /// It has nothing to clean up, so it is ended.
    End,
}

/// Call first in main: when this process was started to be sealed, it never returns.
pub fn enter_if_asked() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let rules = match a.first().map(|s| s.as_str()) {
        Some("sealed-run") if a.len() >= 3 => quoted(&a[2..3]).map(|p| (run_profile(&p[0]), 0, 2)),
        Some("sealed-build") if a.len() >= 6 => quoted(&a[2..5]).map(|p| (build_profile(&p), u64::MAX, 5)),
        _ => return,
    };
    let why = match (rules, a[1].parse::<u64>()) {
        (Ok((profile, file_bytes, at)), Ok(seconds)) => match host::enter(&profile, seconds, file_bytes) {
            Ok(()) => {
                let mut c = Command::new(&a[at]);
                if at == 2 {
                    c.env_clear().current_dir("/");
                }
                c.args(&a[at + 1..]).exec().to_string()
            }
            Err(e) => e,
        },
        (Err(e), _) => e,
        (_, Err(e)) => e.to_string(),
    };
    eprintln!("not sealed, so not started: {why}");
    std::process::exit(NOT_SEALED);
}

/// Paths as a profile can name them.
fn quoted(paths: &[String]) -> Result<Vec<String>, String> {
    paths
        .iter()
        .map(|p| {
            let p = std::fs::canonicalize(p).map_err(|e| format!("{p}: {e}"))?;
            p.to_str().filter(|p| !p.contains(['"', '\\', '\0'])).map(String::from).ok_or_else(|| "a path the sandbox can't name".to_string())
        })
        .collect()
}

// "deny default" leaves process-info open: other programs' arguments, and with them their environment.
fn run_profile(app: &str) -> String {
    format!(
        r#"(version 1)
(deny default)
(import "dyld-support.sb")
(deny process-info*)
(allow process-info* (target self))
(allow process-exec (literal "{app}"))
(allow file-read* file-map-executable (literal "{app}"))
(allow file-read* file-map-executable (subpath "/usr/lib"))
(allow sysctl-read (sysctl-name "hw.ncpu" "hw.logicalcpu" "hw.activecpu" "hw.pagesize" "hw.memsize"))
"#
    )
}

/// STAGE and the receiver's library cache may be written; of users' and other disks' files only these
/// and the kit may be read.
fn build_profile(p: &[String]) -> String {
    format!(
        r#"(version 1)
(allow default)
(deny network*)
(deny file-write*)
(deny file-read-data (subpath "/Users") (subpath "/Volumes") (subpath "/private/tmp") (subpath "/private/var/folders"))
(allow file-read-data (subpath "{0}") (subpath "{1}") (subpath "{2}"))
(allow file-write* (subpath "{0}") (subpath "{1}") (literal "/dev/null"))
"#,
        p[0], p[1], p[2]
    )
}

#[cfg(target_os = "macos")]
mod host {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};

    #[repr(C)]
    struct Limit {
        soft: u64,
        hard: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Usage {
        uuid: [u8; 16],
        user: u64,
        system: u64,
        skipped: [u64; 5],
        footprint: u64,
        times: [u64; 2],
    }
    #[repr(C)]
    #[derive(Default)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
        fn setrlimit(which: c_int, limit: *const Limit) -> c_int;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
        fn getdtablesize() -> c_int;
        fn proc_pid_rusage(pid: c_int, flavor: c_int, out: *mut c_void) -> c_int;
        fn mach_timebase_info(out: *mut Timebase) -> c_int;
    }
    const CPU: c_int = 0;
    const FILE_SIZE: c_int = 1;
    const CORE: c_int = 4;
    const DESCRIPTORS: c_int = 8;

    /// Limit and seal this process. Descriptors above stderr close when it becomes the program.
    pub fn enter(profile: &str, seconds: u64, file_bytes: u64) -> Result<(), String> {
        let rules = CString::new(profile).map_err(|e| e.to_string())?;
        unsafe {
            for fd in 3..getdtablesize() {
                fcntl(fd, 2, 1);
            }
            let limit = |which, soft, hard| match setrlimit(which, &Limit { soft, hard }) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error().to_string()),
            };
            limit(CPU, seconds, seconds + 1)?;
            limit(CORE, 0, 0)?;
            if file_bytes == 0 {
                limit(FILE_SIZE, 0, 0)?;
                limit(DESCRIPTORS, 64, 64)?;
            }
            let mut why = std::ptr::null_mut();
            if sandbox_init(rules.as_ptr(), 0, &mut why) != 0 {
                return Err(if why.is_null() { "sandbox refused".into() } else { CStr::from_ptr(why).to_string_lossy().trim().to_string() });
            }
        }
        Ok(())
    }

    /// Processor milliseconds and bytes of memory of a running child.
    pub fn usage(pid: u32) -> Option<(u64, u64)> {
        let (mut u, mut t) = (Usage::default(), Timebase::default());
        unsafe {
            mach_timebase_info(&mut t);
            if proc_pid_rusage(pid as c_int, 0, &mut u as *mut Usage as *mut c_void) != 0 {
                return None;
            }
        }
        Some((((u.user + u.system) as u128 * t.numer as u128 / t.denom as u128 / 1_000_000) as u64, u.footprint))
    }
}

#[cfg(not(target_os = "macos"))]
mod host {
    pub fn enter(_: &str, _: u64, _: u64) -> Result<(), String> {
        Err("this host has no sandbox Gaucho Remote can use".into())
    }
    pub fn usage(_: u32) -> Option<(u64, u64)> {
        None
    }
}

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

/// Start sealed, in a process group of its own.
fn start(mode: &str, seconds: u64, rest: &[&Path], args: &[&str], shape: impl FnOnce(&mut Command)) -> Result<Child, String> {
    let mut c = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    c.arg(mode).arg(seconds.to_string()).args(rest).args(args).env_clear().process_group(0);
    shape(&mut c);
    c.spawn().map_err(|e| e.to_string())
}

/// Stop the child and all it started, and wait until it is gone. The child is not yet reaped when the
/// group is signalled, so the number can't belong to anyone else.
fn end(child: &mut Child) -> Result<ExitStatus, String> {
    if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
        return Ok(s);
    }
    unsafe { kill(-(child.id() as i32), 9) };
    child.wait().map_err(|e| e.to_string())
}

const CANCEL: &str = "cancellation";

/// Run `work` beside a watcher that ends the child at its first limit, and passes on a request to stop.
/// The child is gone on return.
fn watched<T>(child: Child, deadline: Instant, limits: Limits, stop: &Stop, mut tell: impl FnMut() -> Told + Send, work: impl FnOnce(&Mutex<Child>) -> T) -> Result<(T, ExitStatus, Option<&'static str>), String> {
    let (child, over) = (Mutex::new(child), AtomicBool::new(false));
    std::thread::scope(|sc| {
        let (child, over) = (&child, &over);
        let watcher = sc.spawn(move || {
          let mut told = false;
          loop {
            if over.load(SeqCst) {
                return None;
            }
            let mut end_it = false;
            if stop.asked() && !told {
                match tell() {
                    Told::Yes => told = true,
                    Told::Later => {}
                    Told::End => end_it = true,
                }
            }
            {
                let mut c = child.lock().unwrap();
                if !matches!(c.try_wait(), Ok(None)) {
                    return None;
                }
                let (cpu, memory) = host::usage(c.id()).unwrap_or((0, 0));
                let limit = if end_it {
                    CANCEL
                } else if stop.killed() {
                    "clean-up time"
                } else if Instant::now() >= deadline {
                    "deadline"
                } else if memory > limits.memory_mib << 20 {
                    "memory limit"
                } else if cpu >= limits.cpu_ms {
                    "processor limit"
                } else {
                    ""
                };
                if !limit.is_empty() {
                    let _ = end(&mut c);
                    return Some(limit);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
          }
        });
        let out = work(child);
        over.store(true, SeqCst);
        let stopped = watcher.join().map_err(|_| "the watcher stopped")?;
        let status = end(&mut child.lock().unwrap())?;
        Ok((out, status, stopped.or(if status.signal() == Some(24) { Some("processor limit") } else { None })))
    })
}

/// The program's answer, as it came.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Nat(u64),
    Text(Vec<u8>),
    /// It was asked to stop and is gone, with every clean-up it held done.
    Stopped,
}

/// What a program may ask of the receiver while it runs.
pub trait Host {
    /// The byte at an offset of the call's grant at this position, or why not.
    fn read(&mut self, grant: usize, at: u64) -> Result<u16, String>;
    /// One line for the receiver's log.
    fn note(&mut self, line: String);
}

/// Give a built program its input and answer it until it answers. A refused read ends it, whatever it
/// would do next: a `fiber` program (one whose entry is an Io) is asked to stop, so what it holds is
/// released first; any other holds nothing and is ended at once. The same goes for `stop`.
#[allow(clippy::too_many_arguments)]
pub fn run(app: &Path, args: &[&str], input: &[u8], fiber: bool, deadline: Instant, limits: Limits, stop: &Stop, host: &mut dyn Host) -> Result<Answer, String> {
    let mut child = start("sealed-run", limits.cpu_ms.div_ceil(1000), &[app], args, |c| {
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    })?;
    let (to, mut from) = (Mutex::new(child.stdin.take().unwrap()), child.stdout.take().unwrap());
    let mut refused: Option<String> = None;
    let tell = || {
        if !fiber {
            return Told::End;
        }
        match to.try_lock() {
            Ok(mut to) => {
                let _ = to.write_all(b"s");
                Told::Yes
            }
            Err(_) => Told::Later,
        }
    };
    // None: the program ended, or was ended, without an answer.
    let (said, status, stopped) = watched(child, deadline, limits, stop, tell, |_| -> Option<Result<Answer, String>> {
        to.lock().unwrap().write_all(input).ok()?;
        let mut noted = 0;
        loop {
            let mut tag = [0u8; 1];
            from.read_exact(&mut tag).ok()?;
            let mut n = [0u8; 8];
            if tag[0] == b'r' {
                let mut grant = [0u8; 1];
                from.read_exact(&mut grant).ok()?;
                from.read_exact(&mut n).ok()?;
                match host.read(grant[0] as usize, u64::from_be_bytes(n)) {
                    Ok(b) => to.lock().unwrap().write_all(&[&b"b"[..], &b.to_be_bytes()].concat()).ok()?,
                    Err(why) if fiber => {
                        refused.get_or_insert(format!("read refused: {why}"));
                        to.lock().unwrap().write_all(b"x").ok()?;
                    }
                    Err(why) => return Some(Err(format!("read refused: {why}"))),
                }
                continue;
            }
            if fiber && tag[0] == b'l' {
                from.read_exact(&mut n).ok()?;
                let n = u64::from_be_bytes(n);
                if n > limits.output - noted {
                    return Some(Err("stopped at its output limit".into()));
                }
                noted += n;
                let mut line = vec![0u8; n as usize];
                from.read_exact(&mut line).ok()?;
                host.note(String::from_utf8_lossy(&line).into_owned());
                continue;
            }
            if fiber && tag[0] == b'c' {
                return Some(refused.take().map_or(Ok(Answer::Stopped), Err));
            }
            if tag[0] != b'n' && tag[0] != b't' {
                return Some(Err("the program said something that is not an answer".into()));
            }
            from.read_exact(&mut n).ok()?;
            let n = u64::from_be_bytes(n);
            if let Some(why) = refused.take() {
                return Some(Err(why));
            }
            if tag[0] == b'n' {
                return Some(Ok(Answer::Nat(n)));
            }
            if n > limits.output {
                return Some(Err("stopped at its output limit".into()));
            }
            let mut text = vec![0u8; n as usize];
            from.read_exact(&mut text).ok()?;
            return Some(Ok(Answer::Text(text)));
        }
    })?;
    match (said, stopped) {
        (Some(answer), _) => answer,
        (None, Some(CANCEL)) => Ok(Answer::Stopped),
        (None, Some(limit)) if fiber => Err(format!("stopped at its {limit}, before its clean-up could finish")),
        (None, Some(limit)) => Err(format!("stopped at its {limit}")),
        (None, None) if status.code() == Some(NOT_SEALED) => Err("this host could not isolate the program, so it did not run".into()),
        (None, None) => Err(format!("the program stopped: {status}")),
    }
}

/// Run the backend in `stage`: Err is what it said, or why it was stopped.
pub fn build(stage: &Path, library: &Path, kit: &Path, command: &Path, args: &[&str], deadline: Instant, stop: &Stop) -> Result<(), String> {
    let log = stage.join("backend.log");
    let file = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let child = start("sealed-build", 600, &[stage, library, kit, command], args, |c| {
        c.current_dir(stage).stdin(Stdio::null()).stdout(Stdio::null()).stderr(file);
        c.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").env("HOME", stage).env("TMPDIR", stage).env("LC_ALL", "C").env("RATTLE_CACHE", library);
    })?;
    let limits = Limits { cpu_ms: 600_000, memory_mib: 8192, output: 0 };
    let (_, status, stopped) = watched(child, deadline, limits, stop, || Told::End, |c| {
        while matches!(c.lock().unwrap().try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(5));
        }
    })?;
    if let Some(limit) = stopped {
        return Err(format!("the build was stopped at its {limit}"));
    }
    if status.success() {
        return Ok(());
    }
    let said = std::fs::read(&log).unwrap_or_default();
    let said = String::from_utf8_lossy(&said[said.len().saturating_sub(1500)..]).into_owned();
    Err(format!("the backend refused the lowered program: {said}"))
}
