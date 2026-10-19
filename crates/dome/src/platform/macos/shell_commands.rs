//! macOS keys TCC permission prompts and grants to a child's responsible
//! process, which defaults to its parent. Without disclaiming, every child
//! Dome spawns gets attributed to Dome.
//!
//! `responsibility_spawnattrs_setdisclaim` is the private libsystem_secinit
//! call that severs this. Stable since macOS 10.14, shipped in LLDB. Resolved
//! via dlsym so its disappearance on a future macOS only degrades to the
//! pre-fix behavior. Revisit if
//! `nm -gU /usr/lib/system/libsystem_secinit.dylib | grep setdisclaim` stops
//! listing it.
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int};
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::ptr;
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow};
use dispatch2::{DispatchObject, DispatchRetained, DispatchSource};
use futures::channel::oneshot;

use super::dispatcher::Dispatcher;

pub(super) struct CommandRequest {
    command: CString,
    environment: Vec<CString>,
}

pub(super) fn prepare_command(
    command: String,
    overrides: &HashMap<String, String>,
) -> Result<CommandRequest> {
    Ok(CommandRequest {
        command: CString::new(command).context("CString command")?,
        environment: merge_entries(&current_environ(), overrides),
    })
}

pub(super) fn execute(
    dispatcher: &Dispatcher,
    request: CommandRequest,
) -> oneshot::Receiver<Result<Output>> {
    let (sender, result) = oneshot::channel();
    drop(dispatcher.dispatch(move || {
        let mut sender = Some(sender);
        if let Err(error) = start(request, &mut sender) {
            discard_unused_result(
                sender.take().expect("unsubmitted command sender"),
                Err(error),
            );
        }
    }));
    result
}

pub(super) fn launch(request: CommandRequest) -> Result<()> {
    start(request, &mut None)
}

struct CommandCompletion {
    source: DispatchRetained<DispatchSource>,
    descriptor: OwnedFd,
    process_id: Option<libc::pid_t>,
    sender: Option<oneshot::Sender<Result<Output>>>,
    status: Option<Result<ExitStatus>>,
    stdout: CapturedStream,
    stderr: CapturedStream,
}

fn start(
    request: CommandRequest,
    sender: &mut Option<oneshot::Sender<Result<Output>>>,
) -> Result<()> {
    // dispatch2 0.3.0 marks this nullable result as non-null.
    // Remove this declaration when its binding permits a null result.
    unsafe extern "C" {
        fn dispatch_source_create(
            kind: dispatch2::dispatch_source_type_t,
            handle: usize,
            mask: usize,
            queue: Option<&dispatch2::DispatchQueue>,
        ) -> *mut DispatchSource;
    }

    let descriptor = signal_observer()?;
    let (stdout, stdout_writer) = CapturedStream::new(&descriptor, sender.is_some())?;
    let (stderr, stderr_writer) = CapturedStream::new(&descriptor, sender.is_some())?;
    let source = unsafe {
        dispatch_source_create(
            ptr::addr_of!(dispatch2::_dispatch_source_type_read).cast_mut(),
            descriptor.as_raw_fd() as usize,
            0,
            None,
        )
    };
    let source = std::ptr::NonNull::new(source).context("create command signal read source")?;
    let mut completion = Box::new(CommandCompletion {
        source: unsafe { DispatchRetained::from_raw(source) },
        descriptor,
        process_id: None,
        sender: None,
        status: None,
        stdout,
        stderr,
    });
    let context = ptr::from_mut(completion.as_mut()).cast();
    unsafe { completion.source.set_context(context) };
    completion.source.set_event_handler_f(command_signal);
    completion.source.set_cancel_handler_f(release_completion);
    let result = spawn_disclaimed_sh(request, stdout_writer.as_ref(), stderr_writer.as_ref());
    drop((stdout_writer, stderr_writer));
    match &result {
        Ok(process_id) => {
            completion.process_id = Some(*process_id);
            completion.sender = sender.take();
        }
        Err(_) => completion.source.cancel(),
    }
    // The cancel handler can free `completion` as soon as the source is activated.
    let source_to_activate = completion.source.clone();
    let _context = Box::into_raw(completion);
    source_to_activate.activate();
    result.map(|_| ())
}

fn signal_observer() -> Result<OwnedFd> {
    let descriptor = unsafe { libc::kqueue() };
    if descriptor < 0 {
        return Err(std::io::Error::last_os_error()).context("command signal kqueue");
    }
    let descriptor = unsafe { OwnedFd::from_raw_fd(descriptor) };
    let event = libc::kevent {
        ident: libc::SIGCHLD as usize,
        filter: libc::EVFILT_SIGNAL,
        flags: libc::EV_ADD | libc::EV_CLEAR,
        fflags: 0,
        data: 0,
        udata: ptr::null_mut(),
    };
    loop {
        if unsafe {
            libc::kevent(
                descriptor.as_raw_fd(),
                &event,
                1,
                ptr::null_mut(),
                0,
                ptr::null(),
            )
        } == 0
        {
            return Ok(descriptor);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error).context("register command SIGCHLD observer");
        }
    }
}

extern "C" fn command_signal(context: *mut std::ffi::c_void) {
    // A mutable borrow is safe because dispatch never runs one source's handlers
    // at the same time, even on a concurrent queue, and runs the cancel handler
    // only after this handler returns.
    let completion = unsafe { &mut *context.cast::<CommandCompletion>() };
    let mut event = unsafe { std::mem::zeroed::<libc::kevent>() };
    let immediate = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    loop {
        let count = unsafe {
            libc::kevent(
                completion.descriptor.as_raw_fd(),
                ptr::null(),
                0,
                &mut event,
                1,
                &immediate,
            )
        };
        if count >= 0 {
            break;
        }
        let error = std::io::Error::last_os_error();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::Interrupted,
            "owned signal kqueue failed: {error}"
        );
    }
    completion.stdout.drain();
    completion.stderr.drain();
    if let Some(process_id) = completion.process_id {
        match ready_status(process_id) {
            Ok(None) => {}
            result => {
                completion.process_id = None;
                completion.status = Some(result.map(|status| status.expect("completed child")));
            }
        }
    }
    if completion.status.is_none()
        || completion.stdout.reader.is_some()
        || completion.stderr.reader.is_some()
    {
        return;
    }
    let result = (|| {
        let status = completion.status.take().expect("completed status")?;
        let stdout = completion.stdout.take_output()?;
        let stderr = completion.stderr.take_output()?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })();
    if let Some(sender) = completion.sender.take() {
        discard_unused_result(sender, result);
    } else if let Err(error) = result {
        tracing::warn!(%error, "Failed to reap detached command");
    }
    completion.source.cancel();
}

extern "C" fn release_completion(context: *mut std::ffi::c_void) {
    // Freeing the completion is safe here because no event handler or kernel
    // registration can use it after the source is cancelled. The drop also
    // releases the completion's retained reference to the dispatch source.
    drop(unsafe { Box::from_raw(context.cast::<CommandCompletion>()) });
}

fn discard_unused_result(sender: oneshot::Sender<Result<Output>>, result: Result<Output>) {
    if let Err(Err(error)) = sender.send(result) {
        tracing::warn!(%error, "Captured command failed with no caller waiting");
    }
}

fn ready_status(process_id: libc::pid_t) -> Result<Option<ExitStatus>> {
    loop {
        let mut status = 0;
        let result = unsafe { libc::waitpid(process_id, &mut status, libc::WNOHANG) };
        if result == process_id {
            return Ok(Some(ExitStatus::from_raw(status)));
        }
        if result == 0 {
            return Ok(None);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error).context("waitpid command");
        }
    }
}

fn spawn_disclaimed_sh(
    request: CommandRequest,
    stdout: Option<&OwnedFd>,
    stderr: Option<&OwnedFd>,
) -> Result<libc::pid_t> {
    unsafe extern "C" {
        fn posix_spawn_file_actions_addinherit_np(
            actions: *mut libc::posix_spawn_file_actions_t,
            descriptor: c_int,
        ) -> c_int;
    }

    let mut disposition = unsafe { std::mem::zeroed::<libc::sigaction>() };
    if unsafe { libc::sigaction(libc::SIGCHLD, ptr::null(), &mut disposition) } != 0 {
        return Err(std::io::Error::last_os_error()).context("read SIGCHLD disposition");
    }
    if disposition.sa_sigaction == libc::SIG_IGN || disposition.sa_flags & libc::SA_NOCLDWAIT != 0 {
        return Err(anyhow!("SIGCHLD disposition prevents command reaping"));
    }
    let path = CString::new("/bin/sh").context("CString /bin/sh")?;
    let arg0 = CString::new("sh").context("CString argv[0]")?;
    let arg1 = CString::new("-c").context("CString -c")?;
    let arg2 = request.command;
    let mut argv: [*mut c_char; 4] = [
        arg0.as_ptr() as *mut c_char,
        arg1.as_ptr() as *mut c_char,
        arg2.as_ptr() as *mut c_char,
        ptr::null_mut(),
    ];
    let mut environment_pointers: Vec<*mut c_char> = request
        .environment
        .iter()
        .map(|entry| entry.as_ptr().cast_mut())
        .collect();
    environment_pointers.push(ptr::null_mut());

    let mut attrs: libc::posix_spawnattr_t = ptr::null_mut();
    let rc = unsafe { libc::posix_spawnattr_init(&mut attrs) };
    if rc != 0 {
        return Err(anyhow!("posix_spawnattr_init: {rc}"));
    }
    let _guard = SpawnAttributesGuard(&mut attrs as *mut _);

    // CLOEXEC_DEFAULT keeps every inherited descriptor out of the child. macOS
    // creates a pipe and marks it close-on-exec in separate syscalls, so without
    // the flag a concurrent spawn could inherit another command's pipe writer.
    let rc = unsafe {
        libc::posix_spawnattr_setflags(
            &mut attrs,
            (libc::POSIX_SPAWN_SETPGROUP
                | libc::POSIX_SPAWN_CLOEXEC_DEFAULT
                | libc::POSIX_SPAWN_SETSIGMASK) as i16,
        )
    };
    if rc != 0 {
        return Err(anyhow!("posix_spawnattr_setflags: {rc}"));
    }
    // Children must not inherit the dispatch worker's blocked signal mask.
    let mut signal_mask = unsafe { std::mem::zeroed::<libc::sigset_t>() };
    if unsafe { libc::sigemptyset(&mut signal_mask) } != 0 {
        return Err(std::io::Error::last_os_error()).context("empty child signal mask");
    }
    let rc = unsafe { libc::posix_spawnattr_setsigmask(&mut attrs, &signal_mask) };
    if rc != 0 {
        return Err(anyhow!("posix_spawnattr_setsigmask: {rc}"));
    }
    let rc = unsafe { libc::posix_spawnattr_setpgroup(&mut attrs, 0) };
    if rc != 0 {
        return Err(anyhow!("posix_spawnattr_setpgroup: {rc}"));
    }
    if let Some(set_disclaim) = resolve_setdisclaim() {
        let rc = unsafe { set_disclaim(&mut attrs, true) };
        if rc != 0 {
            tracing::warn!(rc, "TCC disclaim attr returned non-zero");
        }
    }

    let mut actions: libc::posix_spawn_file_actions_t = ptr::null_mut();
    let result = unsafe { libc::posix_spawn_file_actions_init(&mut actions) };
    if result != 0 {
        return Err(std::io::Error::from_raw_os_error(result)).context("command file actions");
    }
    let _actions_guard = FileActionsGuard(&mut actions);
    for (writer, target) in [
        (None, libc::STDIN_FILENO),
        (stdout, libc::STDOUT_FILENO),
        (stderr, libc::STDERR_FILENO),
    ] {
        if let Some(writer) = writer {
            let result = unsafe {
                libc::posix_spawn_file_actions_adddup2(&mut actions, writer.as_raw_fd(), target)
            };
            if result != 0 {
                return Err(std::io::Error::from_raw_os_error(result))
                    .context("redirect command output");
            }
        } else if unsafe { libc::fcntl(target, libc::F_GETFD) } >= 0 {
            let result = unsafe { posix_spawn_file_actions_addinherit_np(&mut actions, target) };
            if result != 0 {
                return Err(std::io::Error::from_raw_os_error(result))
                    .context("inherit command standard stream");
            }
        } else {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EBADF) {
                return Err(error).context("inspect command standard stream");
            }
        }
    }
    let mut process_id: libc::pid_t = 0;
    let rc = unsafe {
        libc::posix_spawn(
            &mut process_id,
            path.as_ptr(),
            &actions,
            &attrs,
            argv.as_mut_ptr(),
            environment_pointers.as_ptr(),
        )
    };
    if rc != 0 {
        return Err(anyhow!("posix_spawn /bin/sh: {rc}"));
    }
    Ok(process_id)
}

type SetDisclaimFn = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, bool) -> c_int;

struct SpawnAttributesGuard(*mut libc::posix_spawnattr_t);

impl Drop for SpawnAttributesGuard {
    fn drop(&mut self) {
        unsafe {
            libc::posix_spawnattr_destroy(self.0);
        }
    }
}

fn resolve_setdisclaim() -> Option<SetDisclaimFn> {
    static CACHED: OnceLock<Option<SetDisclaimFn>> = OnceLock::new();
    *CACHED.get_or_init(|| {
        for name in [
            c"responsibility_spawnattrs_setdisclaim_v2",
            c"responsibility_spawnattrs_setdisclaim",
        ] {
            let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
            if !p.is_null() {
                let f: SetDisclaimFn =
                    unsafe { std::mem::transmute::<*mut std::ffi::c_void, SetDisclaimFn>(p) };
                tracing::debug!(symbol = %name.to_string_lossy(), "Resolved TCC disclaim symbol");
                return Some(f);
            }
        }
        tracing::warn!(
            "No TCC disclaim symbol available, spawned children may inherit Dome's TCC attribution"
        );
        None
    })
}

fn current_environ() -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    unsafe {
        let mut envp = *libc::_NSGetEnviron();
        if envp.is_null() {
            return entries;
        }
        while !(*envp).is_null() {
            entries.push(CStr::from_ptr(*envp).to_bytes().to_vec());
            envp = envp.add(1);
        }
    }
    entries
}

fn merge_entries(inherited: &[Vec<u8>], overrides: &HashMap<String, String>) -> Vec<CString> {
    let mut result = Vec::new();
    for entry in inherited {
        let name_end = entry.iter().position(|&b| b == b'=').unwrap_or(entry.len());
        let replaced =
            std::str::from_utf8(&entry[..name_end]).is_ok_and(|name| overrides.contains_key(name));
        if replaced {
            continue;
        }
        if let Ok(entry) = CString::new(entry.clone()) {
            result.push(entry);
        }
    }
    for (name, value) in overrides {
        match CString::new(format!("{name}={value}")) {
            Ok(entry) => result.push(entry),
            Err(_) => tracing::warn!(%name, "Skipping env override with an interior NUL byte"),
        }
    }
    result
}

struct FileActionsGuard(*mut libc::posix_spawn_file_actions_t);

impl Drop for FileActionsGuard {
    fn drop(&mut self) {
        unsafe { libc::posix_spawn_file_actions_destroy(self.0) };
    }
}

struct CapturedStream {
    reader: Option<OwnedFd>,
    bytes: Vec<u8>,
    error: Option<anyhow::Error>,
}

impl CapturedStream {
    fn new(observer: &OwnedFd, capture: bool) -> Result<(Self, Option<OwnedFd>)> {
        let mut stream = Self {
            reader: None,
            bytes: Vec::new(),
            error: None,
        };
        if !capture {
            return Ok((stream, None));
        }
        let (reader, writer) = std::io::pipe().context("create command output pipe")?;
        // Keep redirects above the standard descriptors even if the parent closed one.
        let duplicate = unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
        if duplicate < 0 {
            return Err(std::io::Error::last_os_error()).context("duplicate output writer");
        }
        let writer = unsafe { OwnedFd::from_raw_fd(duplicate) };
        let reader: OwnedFd = reader.into();
        if unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } != 0 {
            return Err(std::io::Error::last_os_error()).context("nonblocking command output");
        }
        let event = libc::kevent {
            ident: reader.as_raw_fd() as usize,
            filter: libc::EVFILT_READ,
            flags: libc::EV_ADD,
            fflags: 0,
            data: 0,
            udata: ptr::null_mut(),
        };
        loop {
            if unsafe {
                libc::kevent(
                    observer.as_raw_fd(),
                    &event,
                    1,
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                )
            } == 0
            {
                break;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error).context("register command output pipe");
            }
        }
        stream.reader = Some(reader);
        Ok((stream, Some(writer)))
    }

    fn drain(&mut self) {
        let Some(reader) = &self.reader else { return };
        let mut buffer = [0u8; 16384];
        // The bound keeps one busy pipe from holding a dispatch worker. The pipe's read
        // filter is level-triggered, so unread output wakes the source again.
        for _ in 0..4 {
            let count =
                unsafe { libc::read(reader.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
            if count > 0 {
                self.bytes.extend_from_slice(&buffer[..count as usize]);
            } else if count == 0 {
                self.reader = None;
                return;
            } else {
                let error = std::io::Error::last_os_error();
                match error.kind() {
                    std::io::ErrorKind::Interrupted => continue,
                    std::io::ErrorKind::WouldBlock => return,
                    _ => {
                        self.error = Some(anyhow::Error::new(error).context("read command output"));
                        self.reader = None;
                        return;
                    }
                }
            }
        }
    }

    fn take_output(&mut self) -> Result<Vec<u8>> {
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(std::mem::take(&mut self.bytes)),
        }
    }
}
