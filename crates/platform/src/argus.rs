//! Asks a running Argus for its readings over the pipe it opens for programs of the same user.
//! It only answers questions: nothing can be changed this way.
use smooth_core::argus::{parse, request, Readings, Reply, PROTOCOLS};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA, SECURITY_IDENTIFICATION, SYNCHRONIZE};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

const LONGEST: usize = 1 << 20;

/// Remembers which version was understood.
#[derive(Default)]
pub struct Client {
    protocol: Option<u32>,
}

impl Client {
    /// Waits for the answer, so not for the thread of the interface. `None`: it is not running, or its AI access is off.
    pub fn read(&mut self) -> Option<Readings> {
        let pipe = pipe()?;
        let first = self.protocol.unwrap_or(*PROTOCOLS.start());
        for p in std::iter::once(first).chain(PROTOCOLS.filter(|p| *p != first)) {
            match parse(&ask(&pipe, &request(p))?) {
                Reply::Readings(r) => {
                    self.protocol = Some(p);
                    return Some(r);
                }
                Reply::Protocol => {}
                Reply::Nothing => return None,
            }
        }
        None
    }
}

/// Its name ends with the user's id; the system keeps us out of the pipes of others.
fn pipe() -> Option<String> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session).ok()? };
    let start = format!("Argus.Automation.dev.argus.taskmanager.{session}.");
    let name = std::fs::read_dir(r"\\.\pipe\").ok()?.flatten().filter_map(|f| f.file_name().into_string().ok()).find(|n| n.starts_with(&start))?;
    Some(format!(r"\\.\pipe\{name}"))
}

fn ask(pipe: &str, question: &[u8]) -> Option<Vec<u8>> {
    let mut f = open(pipe)?;
    let mut frame = (question.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(question);
    f.write_all(&frame).ok()?;
    let mut n = [0; 4];
    f.read_exact(&mut n).ok()?;
    let n = u32::from_le_bytes(n) as usize;
    if n == 0 || n > LONGEST {
        return None;
    }
    let mut answer = vec![0; n];
    f.read_exact(&mut answer).ok()?;
    Some(answer)
}

/// It answers one program at a time, so another one may be before us.
fn open(pipe: &str) -> Option<File> {
    const BUSY: i32 = 231;
    const GONE: i32 = 2;
    // No more than the pipe allows, and it may learn who asks but not act as us.
    let access = SYNCHRONIZE | FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES;
    for _ in 0..8 {
        match OpenOptions::new().access_mode(access.0).security_qos_flags(SECURITY_IDENTIFICATION.0).open(pipe) {
            Ok(f) => return Some(f),
            Err(e) if matches!(e.raw_os_error(), Some(BUSY | GONE)) => std::thread::sleep(std::time::Duration::from_millis(60)),
            Err(_) => return None,
        }
    }
    None
}

/// Where it is installed.
pub fn program() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"Argus\argus.exe");
    p.is_file().then_some(p)
}
