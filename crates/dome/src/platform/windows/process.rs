use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use futures::channel::oneshot;
use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_WRITE,
    FILE_SHARE_MODE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile,
};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CloseThreadpoolWait, CreateEventW, CreateThreadpoolWait,
    PTP_CALLBACK_INSTANCE, PTP_WAIT, ResetEvent, SetEvent, SetThreadpoolWait,
};
use windows::core::PCWSTR;

use crate::platform::windows::dispatcher::Dispatcher;

pub(super) struct CommandRequest {
    command: Command,
    empty: bool,
}

pub(super) fn prepare_command(
    command: String,
    overrides: &HashMap<String, String>,
) -> CommandRequest {
    let command = command.trim();
    let mut prepared = Command::new("cmd.exe");
    prepared
        .arg("/C")
        .raw_arg(command)
        .creation_flags(CREATE_NO_WINDOW.0)
        .env_clear()
        .envs(std::env::vars_os())
        .envs(overrides);
    CommandRequest {
        command: prepared,
        empty: command.is_empty(),
    }
}

pub(super) fn execute(
    dispatcher: &Dispatcher,
    request: CommandRequest,
) -> oneshot::Receiver<Result<Output>> {
    let (sender, result) = oneshot::channel();
    drop(dispatcher.dispatch(move |_| {
        let mut sender = Some(sender);
        if let Err(error) = start(request, &mut sender) {
            tracing::warn!(%error, operation = "execute_command", result = "start_failed", "Captured command startup failed");
            drop(
                sender
                    .take()
                    .expect("unsubmitted command sender")
                    .send(Err(error)),
            );
        }
    }));
    result
}

pub(super) fn spawn(request: CommandRequest) -> Result<()> {
    if !request.empty {
        drop(spawn_waiting(request, Stdio::null(), Stdio::null())?);
    }
    Ok(())
}

struct CommandCompletion {
    sender: Option<oneshot::Sender<Result<Output>>>,
    status: Option<Result<ExitStatus>>,
    stdout: Option<Result<Vec<u8>>>,
    stderr: Option<Result<Vec<u8>>>,
}

impl CommandCompletion {
    fn deliver(&mut self) {
        if self.status.is_none() || self.stdout.is_none() || self.stderr.is_none() {
            return;
        }
        let result = (|| {
            Ok(Output {
                status: self.status.take().expect("completed status")?,
                stdout: self.stdout.take().expect("completed stdout")?,
                stderr: self.stderr.take().expect("completed stderr")?,
            })
        })();
        drop(self.sender.take().expect("command sender").send(result));
    }
}

struct ProcessWait {
    wait: Option<PTP_WAIT>,
    child: Option<Child>,
    completion: Arc<Mutex<CommandCompletion>>,
}

impl Drop for ProcessWait {
    fn drop(&mut self) {
        if let Some(wait) = self.wait {
            unsafe { CloseThreadpoolWait(wait) };
        }
    }
}

fn start(
    request: CommandRequest,
    sender: &mut Option<oneshot::Sender<Result<Output>>>,
) -> Result<()> {
    let completion = Arc::new(Mutex::new(CommandCompletion {
        sender: None,
        status: None,
        stdout: None,
        stderr: None,
    }));
    let (stdout, stdout_writer) = OutputRead::new(completion.clone(), Stream::Stdout)?;
    let (stderr, stderr_writer) = OutputRead::new(completion.clone(), Stream::Stderr)?;
    let mut process = Box::new(ProcessWait {
        wait: None,
        child: None,
        completion: completion.clone(),
    });
    let context = std::ptr::from_mut(process.as_mut()).cast();
    process.wait = Some(
        unsafe { CreateThreadpoolWait(Some(command_exited), Some(context), None) }
            .context("create command threadpool wait")?,
    );
    let child = spawn_waiting(request, stdout_writer.into(), stderr_writer.into())?;
    let handle = HANDLE(child.as_raw_handle());
    process.child = Some(child);
    completion.lock().expect("command completion lock").sender = sender.take();
    stdout.start();
    stderr.start();
    let wait = process.wait.expect("process wait");
    let _context = Box::into_raw(process);
    unsafe { SetThreadpoolWait(wait, Some(handle), None) };
    Ok(())
}

unsafe extern "system" fn command_exited(
    _instance: PTP_CALLBACK_INSTANCE,
    context: *mut std::ffi::c_void,
    _wait: PTP_WAIT,
    wait_result: u32,
) {
    let mut process = unsafe { Box::from_raw(context.cast::<ProcessWait>()) };
    assert_eq!(wait_result, WAIT_OBJECT_0.0, "process wait has no timeout");
    let result = process
        .child
        .as_mut()
        .expect("launched child")
        .try_wait()
        .context("read command exit status")
        .and_then(|status| status.context("signaled process has no exit status"));
    if let Err(error) = &result {
        tracing::warn!(process_id = process.child.as_ref().expect("launched child").id(), %error, operation = "read_command_exit", "Captured command exit status unavailable");
    } else if let Ok(status) = &result {
        tracing::debug!(process_id = process.child.as_ref().expect("launched child").id(), operation = "command_exit", success = status.success(), exit_code = ?status.code(), "Captured command exited");
    }
    let completion = process.completion.clone();
    drop(process);
    let mut completion = completion.lock().expect("command completion lock");
    completion.status = Some(result);
    completion.deliver();
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

struct OutputRead {
    pipe: OwnedHandle,
    event: OwnedHandle,
    wait: Option<PTP_WAIT>,
    overlapped: OVERLAPPED,
    buffer: [u8; 16384],
    bytes: Vec<u8>,
    immediate: Option<Result<u32, windows::core::Error>>,
    completion: Arc<Mutex<CommandCompletion>>,
    stream: Stream,
}

impl OutputRead {
    fn new(
        completion: Arc<Mutex<CommandCompletion>>,
        stream: Stream,
    ) -> Result<(Box<Self>, OwnedHandle)> {
        let (pipe, writer) = output_pipe()?;
        let event = unsafe { CreateEventW(None, true, false, None) }
            .context("create command output event")?;
        let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
        let mut read = Box::new(Self {
            pipe,
            event,
            wait: None,
            overlapped: OVERLAPPED::default(),
            buffer: [0; 16384],
            bytes: Vec::new(),
            immediate: None,
            completion,
            stream,
        });
        let context = std::ptr::from_mut(read.as_mut()).cast();
        read.wait = Some(
            unsafe { CreateThreadpoolWait(Some(output_ready), Some(context), None) }
                .context("create command output wait")?,
        );
        Ok((read, writer))
    }

    fn start(mut self: Box<Self>) {
        let event = HANDLE(self.event.as_raw_handle());
        if let Err(error) = unsafe { ResetEvent(event) } {
            self.finish(Err(error).context("reset command output event"));
            return;
        }
        self.overlapped = OVERLAPPED {
            hEvent: event,
            ..OVERLAPPED::default()
        };
        let mut count = 0;
        let result = unsafe {
            ReadFile(
                HANDLE(self.pipe.as_raw_handle()),
                Some(&mut self.buffer),
                Some(&mut count),
                Some(&mut self.overlapped),
            )
        };
        match result {
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => self.immediate = None,
            result => {
                self.immediate = Some(result.map(|()| count));
                // Synchronous completion need not signal OVERLAPPED.hEvent.
                if let Err(error) = unsafe { SetEvent(event) } {
                    self.finish(Err(error).context("signal command output event"));
                    return;
                }
            }
        }
        let wait = self.wait.expect("output wait");
        // A rearmed callback may run immediately. Transfer the Box before arming
        // and never touch its buffer or OVERLAPPED again in this invocation.
        let _context = Box::into_raw(self);
        unsafe { SetThreadpoolWait(wait, Some(event), None) };
    }

    fn finish(self: Box<Self>, result: Result<Vec<u8>>) {
        if let Err(error) = &result {
            tracing::warn!(%error, operation = "read_command_output", stream = match self.stream { Stream::Stdout => "stdout", Stream::Stderr => "stderr" }, "Captured command output read failed");
        }
        let completion = self.completion.clone();
        let stream = self.stream;
        drop(self);
        let mut completion = completion.lock().expect("command completion lock");
        match stream {
            Stream::Stdout => completion.stdout = Some(result),
            Stream::Stderr => completion.stderr = Some(result),
        }
        completion.deliver();
    }
}

impl Drop for OutputRead {
    fn drop(&mut self) {
        if let Some(wait) = self.wait {
            unsafe { CloseThreadpoolWait(wait) };
        }
    }
}

unsafe extern "system" fn output_ready(
    _instance: PTP_CALLBACK_INSTANCE,
    context: *mut std::ffi::c_void,
    _wait: PTP_WAIT,
    wait_result: u32,
) {
    assert_eq!(wait_result, WAIT_OBJECT_0.0, "output wait has no timeout");
    let mut read = unsafe { Box::from_raw(context.cast::<OutputRead>()) };
    let result = read.immediate.take().unwrap_or_else(|| {
        let mut count = 0;
        unsafe {
            GetOverlappedResult(
                HANDLE(read.pipe.as_raw_handle()),
                &read.overlapped,
                &mut count,
                false,
            )
        }
        .map(|()| count)
    });
    match result {
        Ok(count) => {
            let count = count as usize;
            let OutputRead { bytes, buffer, .. } = read.as_mut();
            bytes.extend_from_slice(&buffer[..count]);
            read.start();
        }
        Err(error) if error.code() == ERROR_BROKEN_PIPE.to_hresult() => {
            let bytes = std::mem::take(&mut read.bytes);
            read.finish(Ok(bytes));
        }
        Err(error) => read.finish(Err(error).context("read command output")),
    }
}

fn output_pipe() -> Result<(OwnedHandle, OwnedHandle)> {
    static NEXT_PIPE: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT_PIPE.fetch_add(1, Ordering::Relaxed);
    let name: Vec<u16> = format!(r"\\.\pipe\dome-command-{}-{sequence}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            65536,
            0,
            None,
        )
    };
    if pipe.is_invalid() {
        return Err(windows::core::Error::from_thread()).context("create command output pipe");
    }
    let pipe = unsafe { OwnedHandle::from_raw_handle(pipe.0) };
    let writer = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
    }
    .context("open command output writer")?;
    let writer = unsafe { OwnedHandle::from_raw_handle(writer.0) };
    Ok((pipe, writer))
}

fn spawn_waiting(mut request: CommandRequest, stdout: Stdio, stderr: Stdio) -> Result<Child> {
    let child = request
        .command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()?;
    tracing::debug!(
        process_id = child.id(),
        operation = "spawn_command",
        result = "spawned",
        "Command process started"
    );
    Ok(child)
}
