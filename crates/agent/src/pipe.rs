//! Opt-in local Windows IPC. Only the application thread owns the simulation.

use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde_json::Value;
use windows_sys::Win32::{
    Foundation::{
        ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING,
        INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    },
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, SetNamedPipeHandleState,
    },
};

pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(5);

fn path(name: &str) -> io::Result<Vec<u16>> {
    if name.is_empty()
        || name.len() > 80
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pipe name must contain 1..=80 ASCII letters, digits, '.', '-' or '_'",
        ));
    }
    Ok(format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain(Some(0))
        .collect())
}

pub fn validate_name(name: &str) -> io::Result<()> {
    path(name).map(|_| ())
}

fn timed_out() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "IPC timeout; outcome may be unknown, inspect the live state before retrying a mutation",
    )
}

fn check(deadline: Instant, stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "IPC stopped"));
    }
    if Instant::now() >= deadline {
        return Err(timed_out());
    }
    Ok(())
}

fn transfer(
    file: &mut File,
    bytes: &mut [u8],
    writing: bool,
    deadline: Instant,
    stop: &AtomicBool,
) -> io::Result<()> {
    let mut offset = 0;
    while offset < bytes.len() {
        check(deadline, stop)?;
        let result = if writing {
            file.write(&bytes[offset..])
        } else {
            file.read(&mut bytes[offset..])
        };
        match result {
            Ok(0) => thread::sleep(POLL),
            Ok(n) => offset += n,
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => thread::sleep(POLL),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn read_frame(file: &mut File, deadline: Instant, stop: &AtomicBool) -> io::Result<Value> {
    let mut header = [0; 4];
    transfer(file, &mut header, false, deadline, stop)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame must contain 1..=1048576 bytes",
        ));
    }
    let mut bytes = vec![0; len];
    transfer(file, &mut bytes, false, deadline, stop)?;
    serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn write_frame(
    file: &mut File,
    value: &Value,
    deadline: Instant,
    stop: &AtomicBool,
) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC frame exceeds 1 MiB",
        ));
    }
    transfer(
        file,
        &mut (bytes.len() as u32).to_le_bytes(),
        true,
        deadline,
        stop,
    )?;
    transfer(file, &mut bytes, true, deadline, stop)
}

/// One bounded pending request. Expired requests cannot mutate the host.
pub struct Request {
    message: Value,
    reply: Sender<Option<Value>>,
    deadline: Instant,
    stop: Arc<AtomicBool>,
}

impl Request {
    pub fn method(&self) -> Option<&str> {
        self.message["method"].as_str()
    }

    pub fn respond(self, execute: impl FnOnce(Value) -> Option<Value>) {
        let response = if Instant::now() >= self.deadline || self.stop.load(Ordering::Acquire) {
            Some(crate::transport_error(
                self.message["id"].clone(),
                "IPC request expired before execution; no command applied",
            ))
        } else {
            execute(self.message)
        };
        // A disconnected client is expected; it must not take down the application.
        if self.reply.send(response).is_err() {
            eprintln!("agent-pipe: client disconnected before response delivery");
        }
    }
}

/// Stops and joins the nonblocking listener, including partial reads and pending replies.
pub struct Listener {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("agent-pipe: listener thread panicked");
        }
    }
}

/// Binds synchronously so duplicate names and permissions fail before startup succeeds.
pub fn listen(
    name: &str,
    dispatch: impl Fn(Request) -> bool + Send + 'static,
) -> io::Result<Listener> {
    let name = path(name)?;
    // Protected DACL: only the pipe owner and SYSTEM. Reject remote clients too.
    let sddl: Vec<_> = "D:P(A;;GA;;;OW)(A;;GA;;;SY)\0".encode_utf16().collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: terminated UTF-16 input; output is freed after CreateNamedPipe copies it.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if converted == 0 {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: valid name and security attributes; the returned handle is uniquely owned.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_FRAME_BYTES as u32 + 4,
            MAX_FRAME_BYTES as u32 + 4,
            0,
            &attributes,
        )
    };
    let create_error = (handle == INVALID_HANDLE_VALUE).then(io::Error::last_os_error);
    unsafe {
        LocalFree(descriptor);
    }
    if let Some(error) = create_error {
        return Err(error);
    }
    let mut file = unsafe { File::from_raw_handle(handle) };
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = thread::Builder::new()
        .name("agent-pipe".into())
        .spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                let connected =
                    unsafe { ConnectNamedPipe(file.as_raw_handle(), std::ptr::null_mut()) };
                if connected == 0 {
                    let error = io::Error::last_os_error();
                    match error.raw_os_error().map(|e| e as u32) {
                        Some(ERROR_PIPE_CONNECTED) => {}
                        Some(ERROR_PIPE_LISTENING) => {
                            thread::sleep(POLL);
                            continue;
                        }
                        Some(ERROR_NO_DATA) => {
                            unsafe {
                                DisconnectNamedPipe(file.as_raw_handle());
                            }
                            thread::sleep(POLL);
                            continue;
                        }
                        _ => {
                            eprintln!("agent-pipe: connect failed: {error}");
                            break;
                        }
                    }
                }
                let deadline = Instant::now() + REQUEST_TIMEOUT;
                let result = (|| -> io::Result<()> {
                    let message = read_frame(&mut file, deadline, &worker_stop)?;
                    let (reply, responses) = mpsc::channel();
                    if !dispatch(Request {
                        message,
                        reply,
                        deadline,
                        stop: worker_stop.clone(),
                    }) {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "application event loop closed",
                        ));
                    }
                    let response = loop {
                        check(deadline, &worker_stop)?;
                        match responses.recv_timeout(POLL) {
                            Ok(response) => break response,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                return Err(io::Error::new(
                                    io::ErrorKind::BrokenPipe,
                                    "application dropped request",
                                ));
                            }
                        }
                    };
                    write_frame(
                        &mut file,
                        &response.unwrap_or(Value::Null),
                        deadline,
                        &worker_stop,
                    )?;
                    // DisconnectNamedPipe discards unread output; wait for the reader's acknowledgement.
                    let mut ack = [0];
                    transfer(&mut file, &mut ack, false, deadline, &worker_stop)?;
                    if ack != [1] {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "invalid IPC acknowledgement",
                        ));
                    }
                    Ok(())
                })();
                if let Err(error) = result
                    && !worker_stop.load(Ordering::Acquire)
                {
                    eprintln!("agent-pipe: {error}");
                }
                unsafe {
                    DisconnectNamedPipe(file.as_raw_handle());
                }
            }
        })?;
    Ok(Listener {
        stop,
        worker: Some(worker),
    })
}

/// One connection and one request, with no automatic retry or headless fallback.
pub fn exchange(name: &str, message: Value) -> io::Result<Option<Value>> {
    let name = path(name)?;
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let stop = AtomicBool::new(false);
    // SAFETY: terminated local pipe name; handle ownership transfers to File.
    let handle = loop {
        check(deadline, &stop)?;
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                0xc0000000,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            break handle;
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) {
            return Err(error);
        }
        thread::sleep(POLL);
    };
    let mut file = unsafe { File::from_raw_handle(handle) };
    let mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
    if unsafe {
        SetNamedPipeHandleState(
            file.as_raw_handle(),
            &mode,
            std::ptr::null(),
            std::ptr::null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    write_frame(&mut file, &message, deadline, &stop)?;
    let response = read_frame(&mut file, deadline, &stop)?;
    transfer(&mut file, &mut [1], true, deadline, &stop)?;
    Ok((!response.is_null()).then_some(response))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn expired_or_stopped_requests_never_execute() {
        for stopped in [false, true] {
            let (reply, responses) = mpsc::channel();
            let request = Request {
                message: json!({"id": 12}),
                reply,
                deadline: if stopped {
                    Instant::now() + REQUEST_TIMEOUT
                } else {
                    Instant::now()
                },
                stop: Arc::new(AtomicBool::new(stopped)),
            };
            request.respond(|_| panic!("cancelled request executed"));
            let response = responses.recv().unwrap().unwrap();
            assert_eq!(response["id"], 12);
            assert_eq!(response["error"]["code"], -32001);
        }
    }

    #[test]
    fn malformed_partial_frames_are_bounded_and_listener_recovers() {
        fn open(name: &str) -> File {
            let deadline = Instant::now() + REQUEST_TIMEOUT;
            loop {
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(format!(r"\\.\pipe\{name}"))
                {
                    Ok(file) => return file,
                    Err(error)
                        if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(POLL)
                    }
                    Err(error) => panic!("opening test pipe: {error}"),
                }
            }
        }
        let name = format!("flex-pipe-frames-{}", std::process::id());
        let (commands, pending) = mpsc::channel();
        let listener = listen(&name, move |r| commands.send(r).is_ok()).unwrap();
        let mut raw = open(&name);
        raw.write_all(&((MAX_FRAME_BYTES + 1) as u32).to_le_bytes())
            .unwrap();
        drop(raw);
        let client_name = name.clone();
        let client =
            thread::spawn(move || exchange(&client_name, json!({"id": 3, "method": "ping"})));
        let request = pending.recv_timeout(REQUEST_TIMEOUT).unwrap();
        request.respond(|message| crate::handle_request(message, true, |_, _| unreachable!()));
        assert_eq!(
            client.join().unwrap().unwrap().unwrap()["result"],
            json!({})
        );
        let mut partial = open(&name);
        partial.write_all(&100u32.to_le_bytes()).unwrap();
        partial.write_all(b"{").unwrap();
        let start = Instant::now();
        drop(listener);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "shutdown must not wait for a partial frame"
        );
        assert!(
            pending.try_recv().is_err(),
            "malformed input must not dispatch commands"
        );
    }
}
