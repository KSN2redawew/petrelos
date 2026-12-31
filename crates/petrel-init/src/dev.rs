// SPDX-License-Identifier: GPL-3.0-or-later
//! The development channel: a small command line over the USB network link.
//!
//! It gives root to whoever holds the cable, without asking. The `dev` feature must stay off in
//! releases.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv6Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::thread;

use crate::log::log;
use crate::{ATTENDED, gpu, modules, power};

const PORT: u16 = 7770;
const MAX_FILE: u64 = 256 << 20;
const HELP: &str = "\
dmesg             the kernel log so far
ls PATH           list a directory
cat PATH          print a file
put NAME SIZE     store the next SIZE bytes as /run/dev/NAME, executable
run NAME [ARGS]   run /run/dev/NAME and print its output
write PATH TEXT   write to a file in /sys or /proc
modules GROUP     load a group of drivers: display, touch, gpu, haptics, power, torch
                  (gpu and haptics after display, torch after haptics)
restart           restart into Android
off               power off
";

pub fn serve() {
    let listener = match TcpListener::bind((Ipv6Addr::UNSPECIFIED, PORT)) {
        Ok(listener) => listener,
        Err(error) => return log!("dev: {error}"),
    };
    log!("dev: listening on port {PORT}");
    for client in listener.incoming().flatten() {
        ATTENDED.store(true, Ordering::Relaxed);
        thread::spawn(move || {
            if let Err(error) = session(&client) {
                log!("dev: {error}");
            }
        });
    }
}

fn session(client: &TcpStream) -> io::Result<()> {
    let mut input = BufReader::new(client);
    let mut output = client;
    writeln!(output, "PetrelOS {}. Try: help", env!("CARGO_PKG_VERSION"))?;
    let mut line = String::new();
    loop {
        write!(output, "petrel> ")?;
        line.clear();
        if input.by_ref().take(4096).read_line(&mut line)? == 0 {
            return Ok(());
        }
        if let Err(error) = command(&line, &mut input, output) {
            writeln!(output, "error: {error}")?;
        }
    }
}

fn command(line: &str, input: &mut impl Read, mut output: &TcpStream) -> io::Result<()> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words[..] {
        [] => Ok(()),
        ["help"] => output.write_all(HELP.as_bytes()),
        ["dmesg"] => dmesg(output),
        ["ls", path] => {
            for entry in fs::read_dir(path)? {
                writeln!(output, "{}", entry?.file_name().to_string_lossy())?;
            }
            Ok(())
        }
        ["cat", path] => io::copy(&mut fs::File::open(path)?, &mut output).map(drop),
        ["write", path, ref text @ ..]
            if path.starts_with("/sys/") || path.starts_with("/proc/") =>
        {
            fs::write(path, text.join(" "))
        }
        ["put", name, size] => {
            let path = upload_path(name)?;
            let size = size.parse().ok().filter(|&size| size <= MAX_FILE);
            let size = size.ok_or_else(|| io::Error::other("bad size"))?;
            fs::create_dir_all("/run/dev")?;
            // A new file, so that replacing a program that is running works.
            let partial = path.with_extension("part");
            let copied = io::copy(&mut input.take(size), &mut fs::File::create(&partial)?)?;
            if copied != size {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            fs::set_permissions(&partial, fs::Permissions::from_mode(0o755))?;
            fs::rename(&partial, &path)?;
            writeln!(output, "{} bytes in {}", size, path.display())
        }
        ["run", name, ref arguments @ ..] => run(&upload_path(name)?, arguments, output),
        ["modules", group] => {
            writeln!(output, "{}", modules::load_group(group)?)?;
            if group == "gpu" {
                let limit = gpu::limit()?;
                log!("{limit}");
                writeln!(output, "{limit}")?;
            }
            Ok(())
        }
        ["restart"] => power::restart(),
        ["off"] => power::power_off(),
        _ => Err(io::Error::other("unknown command; try: help")),
    }
}

fn upload_path(name: &str) -> io::Result<PathBuf> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(part)), None) => Ok(Path::new("/run/dev").join(part)),
        _ => Err(io::Error::other("a plain file name, please")),
    }
}

fn run(program: &Path, arguments: &[&str], mut output: &TcpStream) -> io::Result<()> {
    let (mut reader, writer) = io::pipe()?;
    // PID 1's loop collects the exit status and logs it.
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()?;
    io::copy(&mut reader, &mut output).map(drop)
}

/// /dev/kmsg gives one record per read, "priority,sequence,microseconds,flags;text".
fn dmesg(mut output: &TcpStream) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    let mut log = fs::File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("/dev/kmsg")?;
    let mut record = vec![0; 8192];
    loop {
        match log.read(&mut record) {
            Ok(size) => writeln!(output, "{}", readable(&record[..size]))?,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            // Overwritten while reading: go on with the next one.
            Err(error) if error.raw_os_error() == Some(libc::EPIPE) => {}
            Err(error) => return Err(error),
        }
    }
}

fn readable(record: &[u8]) -> String {
    let text = String::from_utf8_lossy(record);
    let Some((header, message)) = text.split_once(';') else {
        return text.into_owned();
    };
    let time: u64 = header
        .split(',')
        .nth(2)
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let message = message.lines().next().unwrap_or("");
    format!("[{:5}.{:06}] {message}", time / 1_000_000, time % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uploads_stay_in_their_directory() {
        assert_eq!(upload_path("demo").unwrap(), Path::new("/run/dev/demo"));
        for name in ["../init", "/init", "a/b", "..", ""] {
            assert!(upload_path(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn kernel_log_records() {
        assert_eq!(
            readable(b"4,12,3000045,-;hello\n SUBSYSTEM=x\n"),
            "[    3.000045] hello"
        );
    }
}
