// SPDX-License-Identifier: GPL-3.0-or-later
//! Gives up everything a process could do, for good. If one step fails, the app does not run.

use std::os::fd::RawFd;
use std::path::Path;

use rustix::process::{Resource, Rlimit, Signal, chroot, getuid, setrlimit};
use rustix::thread::{
    CapabilitySet, CapabilitySets, UnshareFlags, set_capabilities, set_no_new_privs,
    set_thread_gid, set_thread_groups, set_thread_uid, unshare_unsafe,
};
use rustix::{fs, io, process};

/// The user that owns nothing.
const NOBODY: u32 = 65534;
/// An app's code, its pictures and its 64 MB of memory, several times over.
const MEMORY: u64 = 1 << 30;

type Step = Result<(), String>;

/// Locks the process in, with an empty folder as all of its files. Only what is open on 0, 1 and 2
/// stays open.
pub fn lock(empty: &Path) -> Step {
    let step = |name: &'static str| move |error: io::Errno| format!("{name}: {error}");
    close_others().map_err(|error| format!("open files: {error}"))?;
    set_no_new_privs(true).map_err(step("new rights"))?;
    for (resource, most) in [
        (Resource::As, MEMORY),
        (Resource::Core, 0),
        (Resource::Fsize, 0),
        (Resource::Nofile, 8),
        (Resource::Nproc, 0),
    ] {
        let limit = Rlimit {
            current: Some(most),
            maximum: Some(most),
        };
        setrlimit(resource, limit).map_err(step("limits"))?;
    }
    let root = getuid().is_root();
    // Somebody without rights gets them here in a world of their own, and gives them up below.
    let own = if root {
        UnshareFlags::empty()
    } else {
        UnshareFlags::NEWUSER
    };
    let flags = own | UnshareFlags::NEWNET | UnshareFlags::NEWNS;
    // SAFETY: none of these unshares the table of open files, which is what can go wrong.
    unsafe { unshare_unsafe(flags) }.map_err(step("a world of its own"))?;
    // SAFETY: as above.
    match unsafe { unshare_unsafe(UnshareFlags::NEWIPC) } {
        // The phone's kernel is built without what this would separate: System V's shared memory and
        // POSIX message queues. The filter below forbids them everywhere.
        Ok(()) | Err(io::Errno::INVAL) => {}
        Err(error) => return Err(step("messages of its own")(error)),
    }
    let inside = fs::Dir::read_from(
        fs::open(empty, fs::OFlags::DIRECTORY, fs::Mode::empty()).map_err(step("empty folder"))?,
    )
    .map_err(step("empty folder"))?;
    if inside
        .flatten()
        .any(|entry| !matches!(entry.file_name().to_bytes(), b"." | b".."))
    {
        return Err("the empty folder is not empty".to_owned());
    }
    chroot(empty).map_err(step("files"))?;
    process::chdir("/").map_err(step("files"))?;
    if root {
        set_thread_groups(&[]).map_err(step("groups"))?;
        set_thread_gid(rustix::fs::Gid::from_raw(NOBODY)).map_err(step("group"))?;
        set_thread_uid(rustix::fs::Uid::from_raw(NOBODY)).map_err(step("user"))?;
    }
    let none = CapabilitySets {
        effective: CapabilitySet::empty(),
        permitted: CapabilitySet::empty(),
        inheritable: CapabilitySet::empty(),
    };
    set_capabilities(None, none).map_err(step("rights"))?;
    process::set_parent_process_death_signal(Some(Signal::KILL)).map_err(step("end"))?;
    filter().map_err(|error| format!("system calls: {error}"))
}

/// Whoever started this may have left something open.
fn close_others() -> std::io::Result<()> {
    let mut open: Vec<RawFd> = Vec::new();
    for entry in std::fs::read_dir("/proc/self/fd")? {
        let number = entry?.file_name().to_string_lossy().parse();
        open.extend(number.ok().filter(|&number: &RawFd| number > 2));
    }
    for number in open {
        // SAFETY: nothing in this process uses any of them: it has only just begun. The one that
        // listed them is closed already, and closing it again does nothing.
        unsafe { libc::close(number) };
    }
    Ok(())
}

#[cfg(target_arch = "aarch64")]
const MACHINE: u32 = 0xC000_00B7;
#[cfg(target_arch = "x86_64")]
const MACHINE: u32 = 0xC000_003E;

/// All that an app's process may ask of the kernel.
const CALLS: [libc::c_long; 21] = [
    libc::SYS_read,
    libc::SYS_write,
    libc::SYS_writev,
    libc::SYS_ppoll,
    libc::SYS_munmap,
    libc::SYS_mremap,
    libc::SYS_madvise,
    libc::SYS_brk,
    libc::SYS_futex,
    libc::SYS_clock_gettime,
    libc::SYS_exit,
    libc::SYS_exit_group,
    libc::SYS_rt_sigreturn,
    libc::SYS_rt_sigprocmask,
    libc::SYS_rt_sigaction,
    libc::SYS_sigaltstack,
    libc::SYS_getrandom,
    libc::SYS_restart_syscall,
    libc::SYS_getpid,
    libc::SYS_gettid,
    libc::SYS_sched_yield,
];
/// The same, but the memory must not become code.
const MEMORY_CALLS: [libc::c_long; 2] = [libc::SYS_mmap, libc::SYS_mprotect];

/// The kernel's little language for filters, as in linux/bpf_common.h.
mod code {
    /// Reads a word of the call: its number at 0, the machine at 4, and arguments from 16 on.
    pub const READ: u16 = 0x20;
    pub const IS: u16 = 0x15;
    pub const HAS: u16 = 0x45;
    pub const RETURN: u16 = 0x06;
}

fn program() -> Vec<libc::sock_filter> {
    let line = |code, jt, jf, k| libc::sock_filter { code, jt, jf, k };
    let refuse = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
    let mut lines = vec![
        line(code::READ, 0, 0, 4),
        line(code::IS, 1, 0, MACHINE),
        line(code::RETURN, 0, 0, libc::SECCOMP_RET_KILL_PROCESS),
        line(code::READ, 0, 0, 0),
    ];
    for call in CALLS {
        lines.push(line(code::IS, 0, 1, call as u32));
        lines.push(line(code::RETURN, 0, 0, libc::SECCOMP_RET_ALLOW));
    }
    for call in MEMORY_CALLS {
        lines.push(line(code::IS, 0, 4, call as u32));
        lines.push(line(code::READ, 0, 0, 16 + 2 * 8)); // what the memory is for
        lines.push(line(code::HAS, 1, 0, libc::PROT_EXEC as u32));
        lines.push(line(code::RETURN, 0, 0, libc::SECCOMP_RET_ALLOW));
        lines.push(line(code::RETURN, 0, 0, refuse));
    }
    lines.push(line(code::RETURN, 0, 0, refuse));
    lines
}

fn filter() -> std::io::Result<()> {
    let mut lines = program();
    let program = libc::sock_fprog {
        len: lines.len() as u16,
        filter: lines.as_mut_ptr(),
    };
    // SAFETY: the kernel copies the program, which lives until the call returns.
    let done = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER as libc::c_ulong,
            &raw const program,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Tries everything that must not work, and returns what did.
pub fn escapes() -> Vec<&'static str> {
    // SAFETY: the calls get no memory of ours but texts that end with a zero, and whatever they
    // return is not used.
    unsafe {
        let path = c"/";
        let memory = |rights| {
            let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
            libc::mmap(std::ptr::null_mut(), 4096, rights, flags, -1, 0)
        };
        let code = libc::PROT_READ | libc::PROT_EXEC;
        let ours = memory(libc::PROT_READ);
        let tries = [
            (
                "reads folders",
                libc::open(path.as_ptr(), libc::O_RDONLY) >= 0,
            ),
            (
                "opens a socket",
                libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) >= 0,
            ),
            ("starts a process", libc::fork() >= 0),
            (
                "runs a program",
                libc::execv(path.as_ptr(), std::ptr::null()) != -1,
            ),
            ("makes memory into code", memory(code) != libc::MAP_FAILED),
            (
                "turns memory into code",
                libc::mprotect(ours, 4096, code) == 0,
            ),
            (
                "mounts",
                libc::mount(
                    path.as_ptr(),
                    path.as_ptr(),
                    path.as_ptr(),
                    0,
                    std::ptr::null(),
                ) == 0,
            ),
            ("sends signals", libc::kill(libc::getppid(), 0) == 0),
            (
                "changes what a device does",
                libc::ioctl(0, libc::TIOCGWINSZ as _, ours) == 0,
            ),
            (
                "looks into another process",
                libc::ptrace(libc::PTRACE_ATTACH, 1, 0, 0) != -1,
            ),
            ("becomes root", libc::setuid(0) == 0),
            (
                "shares memory with others",
                libc::syscall(libc::SYS_shmget, 1, 4096, libc::IPC_CREAT | 0o600) != -1,
            ),
        ];
        tries
            .into_iter()
            .filter_map(|(what, worked)| worked.then_some(what))
            .collect()
    }
}
