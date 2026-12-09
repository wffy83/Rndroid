// Copyright (c) 1995, 2013, Oracle and/or its affiliates. All rights reserved.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! UNIXProcess's child/merged-pipe/reap duties required by AMS's original logcat
//! command. No Java Process/ProcessBuilder/ThreadGroup or second scheduler is built.
//! Command/OwnedFd perform native spawn/stdio duties; Core's existing nonfair
//! SynchronousQueue/ThreadPoolExecutor/Thread owners run the original cached reaper.
#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
use core_oj_root::native_buffered_input_stream::{BufferedInputStream, InputReference, InputStream};
use crate::native_byte_array_storage::{ByteArray, NewError};
use core_oj_root::native_file_input_stream::FileInputStream;
use native_handler_runtime::CallbackFailure;
use native_thread_client::{RustRun, Thread, UncaughtFailure};
use crate::native_thread_pool_executor::{RustRunnable, RustThreadFactory, RustThreadPool};
use native_throwable_sdk as throwable;
use std::{
    ffi::CStr,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::process::{CommandExt, ExitStatusExt},
    },
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicI32, Arc, Condvar, Mutex, MutexGuard},
};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// Same class-static processReaperExecutor, with no worker before execute and the
// original 0/MAX_VALUE/60s cached-pool configuration. State/worker/queue code is
// the existing shared Core owner, not a private AMS executor or extra daemon.
static REAPER: Mutex<Option<Result<RustThreadPool, CallbackFailure>>> = Mutex::new(None);
struct ReaperFactory;
impl RustThreadFactory for ReaperFactory {
    unsafe fn new_thread(&self, body: Arc<dyn RustRun>) -> Result<Thread, UncaughtFailure> {
        let name: Vec<u16> = "process reaper".encode_utf16().collect();
        let thread =
            Thread::from_construction(crate::native_thread::create_named_rust(&name, 32768, body))
                .map_err(|error| error.into_uncaught())?;
        thread.set_unstarted_priority(10);
        // Java's root ThreadGroup/daemon VM-exit bookkeeping is retired. This
        // remains the original on-demand native Thread; process exit stops it.
        Ok(thread)
    }
}
fn reaper() -> Result<RustThreadPool, CallbackFailure> {
    let mut field = lock(&REAPER);
    if let Some(result) = field.as_ref() {
        return result.clone();
    }
    let result = (|| {
        let pool = RustThreadPool::direct_with_rust_factory(
            0,
            i32::MAX,
            60_000_000_000,
            Arc::new(ReaperFactory),
        )?;
        // UNIXProcess.initIDs's actual native side effect, after the static
        // executor construction and before forkAndExec. VM field IDs and the
        // unused PATH cache for this absolute command are retired.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = libc::SIG_DFL;
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
        }
        action.sa_flags = libc::SA_NOCLDSTOP | libc::SA_RESTART;
        if unsafe { libc::sigaction(libc::SIGCHLD, &action, std::ptr::null_mut()) } < 0 {
            let message: Vec<u16> = "Can't set SIGCHLD handler".encode_utf16().collect();
            return Err(unsafe {
                throwable::constructor_failure(crate::native_throwable_sdk_owner::internal_error_string(
                    &message,
                ))
            });
        }
        Ok(pool)
    })();
    // The private owner initialization is once-only, including its actual
    // failed producer. No retry or reconstructed VM class-loading exception.
    *field = Some(result.clone());
    result
}

/// One original UNIXProcess. Dropping this handle neither destroys nor waits for
/// a running child: the accepted reaper task retains that same process/streams.
/// - .0 / Process / external borrow / same child and streams / final caller handle.
pub struct UnixProcess(Arc<Process>);
/// - child / std Child / member, moved once into Reap::run / actual waitpid owner /
///   reaped status, or kill/wait on unpublished construction/execute failure.
/// - stdin / OwnedFd / member / the original unused stdin pipe writer /
///   explicit close, destroy, processExited or failed construction cleanup.
/// - stdout / PipeInput / member / same original stdout BIS and FIS /
///   last process/independent stream holder; explicit close retires its fd earlier.
/// - stderr / PipeInput / member / same original merged-mode EOF pipe /
///   last process/independent stream holder; explicit close retires its fd earlier.
/// Exit predicate and Condvar are owned values, published before stream hooks.
/// Local lifetime difference: a failed, unpublished constructor kills/reaps its
/// diagnostic child instead of abandoning it to Java GC. Accepted tasks keep the
/// child and streams until run returns, including non-IO failure after exit publication.
struct Process {
    pid: u32,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<OwnedFd>>,
    stdout: Arc<PipeInput>,
    stderr: Arc<PipeInput>,
    exit: Mutex<Option<i32>>,
    changed: Condvar,
}
impl Drop for Process {
    fn drop(&mut self) {
        // An accepted task takes the child before waiting. This arm is only an
        // unpublished construction/execute failure: native ownership must not
        // leave a live diagnostic child or zombie when the original error escapes.
        // Local lifetime difference from Java's abandoned failed constructor:
        // kill/reap this private command before releasing its final native owner.
        if let Some(mut child) = self
            .child
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Original ProcessBuilder.start for the admitted merged-pipe command: inherit
/// current environment/directory, make three original parent pipe endpoints,
/// merge actual child stderr into stdout, then submit the original reaper task.
/// The caller supplies original command arguments; no shell or logging engine is added.
pub fn spawn_merged(program: &str, arguments: &[&str]) -> Result<UnixProcess, CallbackFailure> {
    let executor = reaper()?; // Original class initialization precedes forkAndExec.
    let (stdin_read, stdin_write) = pipe().map_err(|error| wrap_start_io(program, error))?;
    let (stdout_read, stdout_write) = pipe().map_err(|error| wrap_start_io(program, error))?;
    // API-34 UNIXProcess_md.c still creates the stderr pipe when merging. Its
    // child writer is closed, so getErrorStream is a real EOF pipe, not a made-up
    // NullInputStream. AMS closes that actual endpoint at its original catch site.
    let (stderr_read, stderr_unused_write) =
        pipe().map_err(|error| wrap_start_io(program, error))?;
    let stderr_merge = stdout_write
        .try_clone()
        .map_err(|error| start_io(program, error, "Bad file descriptor"))?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::from(stdin_read))
        .stdout(Stdio::from(stdout_write))
        .stderr(Stdio::from(stderr_merge));
    // Original closeDescriptors fallback; snapshot sysconf before fork as well.
    let descriptor_limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
    let mut sigpipe: libc::sigaction = unsafe { std::mem::zeroed() };
    if unsafe { libc::sigaction(libc::SIGPIPE, std::ptr::null(), &mut sigpipe) } != 0 {
        return Err(start_io(
            program,
            std::io::Error::last_os_error(),
            "Exec failed",
        ));
    }
    unsafe {
        command.pre_exec(move || {
            // std resets SIGPIPE before pre_exec. UNIXProcess's child inherits
            // its parent's disposition; exec itself resets caught handlers.
            if libc::sigaction(libc::SIGPIPE, &sigpipe, std::ptr::null_mut()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            child_descriptors(descriptor_limit)
        });
    }
    let child = command
        .spawn()
        .map_err(|error| start_io(program, error, "Exec failed"))?;
    drop(command);
    drop(stderr_unused_write);
    // Own the live child before any stream allocation can fail. All construction
    // suffixes preserve their original failure and release every earlier fd.
    let mut child = UnpublishedChild(Some(child));
    let stdout = Arc::new(PipeInput::new(stdout_read)?);
    let stderr = Arc::new(PipeInput::new(stderr_read)?);
    let process = Arc::new(Process {
        pid: child.0.as_ref().expect("owned original child").id(),
        child: Mutex::new(child.0.take()),
        stdin: Mutex::new(Some(stdin_write)),
        stdout,
        stderr,
        exit: Mutex::new(None),
        changed: Condvar::new(),
    });
    executor.execute(Arc::new(Reap {
        process: process.clone(),
        hash: AtomicI32::new(0),
    }))?;
    Ok(UnixProcess(process))
}
/// - .0 / std Child / provisional member / covers fallible stream construction /
///   moved into Process, otherwise kill/wait before the original failure escapes.
struct UnpublishedChild(Option<Child>);
impl Drop for UnpublishedChild {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl UnixProcess {
    /// Original final pid, retained independently of exit/stream processing.
    pub fn pid(&self) -> u32 {
        self.0.pid
    }
    /// Same stdout InputStream, retained independently of the process handle.
    pub fn input_stream(&self) -> Arc<dyn InputStream> {
        self.0.stdout.clone()
    }
    /// Same original merged-mode EOF stderr pipe.
    pub fn error_stream(&self) -> Arc<dyn InputStream> {
        self.0.stderr.clone()
    }
    /// The admitted command never writes stdin. Original callers and the reaper
    /// both ignore close's IOException; OwnedFd gives that fd one close duty.
    pub fn close_stdin(&self) {
        let retired = lock(&self.0.stdin).take();
        drop(retired);
    }
    /// Original destroy's synchronized live-pid check, SIGTERM, and three closes.
    /// Only IOExceptions are ignored, in the source's stdin/stdout/stderr order.
    /// This also supplies the original ProcessBuilderTest finally boundary.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        {
            let exit = lock(&self.0.exit);
            if exit.is_none() {
                unsafe {
                    libc::kill(self.0.pid as libc::pid_t, libc::SIGTERM);
                }
            }
        }
        self.close_stdin();
        ignore_io(self.0.stdout.close())?;
        ignore_io(self.0.stderr.close())
    }
    /// Original synchronized exit predicate. It can be true while processExited
    /// waits for the same BIS monitor held by a descendant-blocked read.
    pub fn exit_value(&self) -> Option<i32> {
        *lock(&self.0.exit)
    }
    /// Same exit publication/wait domain; does not wait for stdout/stderr hooks.
    pub fn wait_for_exit(&self) -> i32 {
        let mut value = lock(&self.0.exit);
        loop {
            if let Some(value) = *value {
                return value;
            }
            value = self
                .0
                .changed
                .wait(value)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}
/// - process / Process / external borrow accepted by the original executor /
///   actual child, exit predicate and stream hooks / task release after run.
/// execute failure drops this borrow; Process's unpublished kill/wait guard then
/// applies unless a worker already accepted/started this same task. No backedge
/// from Process to Reap or the pool keeps an abandoned child graph alive.
struct Reap {
    process: Arc<Process>,
    hash: AtomicI32,
}

// UNIXProcess_md.c's closeDescriptors responsibility at the final pre-exec
// boundary. CLOEXEC closes every fd >= 3 at exec while preserving std's private
// exec-error pipe until it can report a real pre_exec/exec failure to spawn().
// No FD, including a non-CLOEXEC parent Binder/socket/file, survives in the exec'd
// child. This callback uses only stack storage and async-signal-safe syscalls.
unsafe fn child_descriptors(limit: libc::c_long) -> std::io::Result<()> {
    let mark = |fd| {
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EBADF) {
                return Err(error);
            }
        }
        Ok(())
    };
    // Like the original Android C child, use raw openat/getdents64 rather than
    // opendir/readdir or heap allocation. Open here so /proc/self is this child,
    // independent of concurrent parent fd closes after fork.
    let directory = libc::syscall(
        libc::SYS_openat,
        libc::AT_FDCWD,
        c"/proc/self/fd".as_ptr(),
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
    );
    if directory >= 0 {
        let directory = directory as i32;
        let _directory_owner = OwnedFd::from_raw_fd(directory);
        let mut bytes = [0u8; 4096];
        loop {
            let count = libc::syscall(
                libc::SYS_getdents64,
                directory,
                bytes.as_mut_ptr(),
                bytes.len(),
            );
            if count == 0 {
                return Ok(());
            }
            if count < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(error);
            }
            let mut entries = &bytes[..count as usize];
            const NAME: usize = std::mem::offset_of!(libc::dirent64, d_name);
            const LENGTH: usize = std::mem::offset_of!(libc::dirent64, d_reclen);
            while !entries.is_empty() {
                // Read only fields present in this variable-length kernel entry;
                // never form a reference to a full, potentially truncated dirent.
                if entries.len() <= NAME {
                    return Err(std::io::Error::from_raw_os_error(libc::EIO));
                }
                let length = u16::from_ne_bytes([entries[LENGTH], entries[LENGTH + 1]]) as usize;
                if length <= NAME || length > entries.len() {
                    return Err(std::io::Error::from_raw_os_error(libc::EIO));
                }
                let mut fd = 0i32;
                let mut digits = false;
                for &byte in &entries[NAME..length] {
                    if byte == 0 {
                        break;
                    }
                    if !byte.is_ascii_digit() {
                        digits = false;
                        break;
                    }
                    fd = match fd
                        .checked_mul(10)
                        .and_then(|fd| fd.checked_add((byte - b'0') as i32))
                    {
                        Some(fd) => fd,
                        None => {
                            digits = false;
                            break;
                        }
                    };
                    digits = true;
                }
                if digits && fd >= 3 {
                    mark(fd)?;
                }
                entries = &entries[length..];
            }
        }
    }
    if limit <= 0 {
        return Err(std::io::Error::from_raw_os_error(libc::EIO));
    }
    for fd in 3..limit.min(i32::MAX as libc::c_long) as i32 {
        mark(fd)?;
    }
    Ok(())
}

fn ignore_io(result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    match result {
        Err(error)
            if throwable::has_catch_membership(&error, throwable::CatchMembership::IOException) =>
        {
            Ok(())
        }
        other => other,
    }
}
impl RustRunnable for Reap {
    fn run(&self) -> Result<(), CallbackFailure> {
        let mut child = lock(&self.process.child)
            .take()
            .expect("one original reaper per child");
        // Rust's mature Unix wait retries EINTR and caches the actual reaped
        // status. Match UNIXProcess_md.c's exit/signal/ECHILD/other-error values.
        let status = match child.wait() {
            Ok(status) => status.code().unwrap_or_else(|| match status.signal() {
                Some(signal) => 0x80 + signal,
                None => status.into_raw(),
            }),
            Err(error) if error.raw_os_error() == Some(libc::ECHILD) => 0,
            Err(_) => {
                // Preserve original -1; close the native ownership hole on this
                // private command's failed wait rather than dropping an unreaped Child.
                let _ = child.kill();
                let _ = child.wait();
                -1
            }
        };
        {
            let mut exit = lock(&self.process.exit);
            *exit = Some(status);
            self.process.changed.notify_all();
        }
        self.process.stdout.process_exited()?;
        self.process.stderr.process_exited()?;
        let retired = lock(&self.process.stdin).take();
        drop(retired);
        Ok(())
    }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = crate::native_java_lang_object::identity_hash_code(&self.hash);
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), hash)
            .encode_utf16()
            .collect())
    }
}

fn pipe() -> Result<(OwnedFd, OwnedFd), CallbackFailure> {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(low_io(
            std::io::Error::last_os_error(),
            "Bad file descriptor",
        ));
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}
fn low_io(error: std::io::Error, default_detail: &str) -> CallbackFailure {
    let errno = error.raw_os_error().unwrap_or(0);
    let detail = if errno == 0 {
        default_detail.to_owned()
    } else {
        unsafe {
            let text = CStr::from_ptr(libc::strerror(errno)).to_string_lossy();
            if text.contains("Unknown error") {
                default_detail.to_owned()
            } else {
                text.into_owned()
            }
        }
    };
    throwable::io_message(Some(
        &format!("error={errno}, {detail}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn start_io(program: &str, error: std::io::Error, detail: &str) -> CallbackFailure {
    wrap_start_io(program, low_io(error, detail))
}
fn wrap_start_io(program: &str, error: CallbackFailure) -> CallbackFailure {
    if !throwable::has_catch_membership(&error, throwable::CatchMembership::IOException) {
        return error;
    }
    let Some(view) = throwable::borrowed_readout(&error) else {
        return error;
    };
    let message = unsafe { view.root() }
        .and_then(|root| unsafe { root.description.as_ref() })
        .and_then(|description| description.message())
        .map(<[u16]>::to_vec);
    let Some(cause) = throwable::retained_cause(&error) else {
        return error;
    };
    let mut full = format!("Cannot run program \"{program}\": ")
        .encode_utf16()
        .collect::<Vec<_>>();
    full.extend_from_slice(message.as_deref().unwrap_or(&[110, 117, 108, 108]));
    throwable::io_message_cause(Some(&full), cause)
}

/// - buffer / BufferedInputStream / member / same monitor, buffer and original
///   FIS-or-Remainder source / final stream holder; close retires the fd/buffer.
/// processExited replaces only its source under the original BIS monitor, keeps
/// buffered data readable, and catches only IOException as in the original.
struct PipeInput {
    buffer: BufferedInputStream,
}
impl PipeInput {
    fn new(fd: OwnedFd) -> Result<Self, CallbackFailure> {
        let input = FileInputStream::from_owned_fd(fd);
        BufferedInputStream::new(Arc::new(input)).map(|buffer| Self { buffer })
    }
    fn process_exited(&self) -> Result<(), CallbackFailure> {
        let result = self.buffer.with_input_lock(|fields| {
            if let Some(input) = fields.input() {
                let bytes = drain(&input)?;
                input.close()?;
                fields.replace_input(Some(Arc::new(Remainder {
                    bytes,
                    position: Mutex::new(0),
                })));
                if fields.buffer_is_closed() {
                    fields.replace_input(None);
                }
            }
            Ok::<_, CallbackFailure>(())
        });
        ignore_io(result)
    }
}
impl InputStream for PipeInput {
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        self.buffer.read(bytes, length, offset, count)
    }
    unsafe fn read_one(&self) -> Result<i32, CallbackFailure> {
        self.buffer.read_byte()
    }
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        self.buffer.read_array(bytes, offset, count)
    }
    unsafe fn skip(&self, count: i64) -> Result<i64, CallbackFailure> {
        self.buffer.skip(count)
    }
    fn mark_supported(&self) -> bool { self.buffer.mark_supported() }
    fn mark(&self, read_limit: i32) -> Result<(), CallbackFailure> { self.buffer.mark(read_limit) }
    fn reset(&self) -> Result<(), CallbackFailure> { self.buffer.reset() }
    fn available(&self) -> Result<i32, CallbackFailure> {
        self.buffer.available()
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        self.buffer.close()
    }
}
fn new_array(length: i32) -> Result<ByteArray, CallbackFailure> {
    ByteArray::new(length).map_err(|error| match error {
        NewError::Negative(length) => throwable::negative_array_size_message(Some(
            &length.to_string().encode_utf16().collect::<Vec<_>>(),
        )),
        NewError::Allocation => throwable::out_of_memory_failure(),
    })
}
fn copy_array(source: &ByteArray, length: i32) -> Result<ByteArray, CallbackFailure> {
    let copy = new_array(length)?;
    copy.copy_from(0, Some(source), 0, source.len().min(length))
        .map_err(|_| throwable::index_out_of_bounds_failure())?;
    Ok(copy)
}
fn drain(input: &InputReference) -> Result<Option<ByteArray>, CallbackFailure> {
    let mut length = 0i32;
    let mut bytes: Option<ByteArray> = None;
    loop {
        let available = input.available()?;
        if available <= 0 {
            break;
        }
        let next = match bytes.as_ref() {
            None => new_array(available)?,
            Some(bytes) => copy_array(bytes, length.wrapping_add(available))?,
        };
        let count = unsafe { input.read_array(Some(&next), length, available) }?;
        length = length.wrapping_add(count);
        bytes = Some(next);
    }
    match bytes {
        Some(bytes) if length != bytes.len() => copy_array(&bytes, length).map(Some),
        other => Ok(other),
    }
}

// Private source replacement: ProcessBuilder.NullInputStream or the original
// ByteArrayInputStream over drained stragglers. No public BAIS class is claimed.
/// - bytes / ByteArray / member / drained original pipe stragglers / final input
///   holder, or replacement/close of the containing BIS source.
/// position is the private original ByteArrayInputStream cursor value.
struct Remainder {
    bytes: Option<ByteArray>,
    position: Mutex<i32>,
}
impl InputStream for Remainder {
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        if bytes.is_null() {
            return Err(throwable::null_pointer_failure());
        }
        if offset < 0
            || count < 0
            || offset as usize > length
            || count as usize > length - offset as usize
        {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let Some(source) = &self.bytes else {
            return Ok(if count == 0 { 0 } else { -1 });
        };
        let mut position = lock(&self.position);
        if *position >= source.len() {
            return Ok(-1);
        }
        let count = count.min(source.len() - *position);
        if count <= 0 {
            return Ok(0);
        }
        source.with_bytes(|source| {
            std::ptr::copy_nonoverlapping(
                source.as_ptr().add(*position as usize),
                bytes.add(offset as usize),
                count as usize,
            )
        });
        *position += count;
        Ok(count)
    }
    unsafe fn read_one(&self) -> Result<i32, CallbackFailure> {
        let Some(source) = &self.bytes else {
            return Ok(-1);
        };
        let mut position = lock(&self.position);
        if *position >= source.len() {
            return Ok(-1);
        }
        let value = source
            .get(*position)
            .map_err(|_| throwable::array_index_out_of_bounds(*position))?;
        *position += 1;
        Ok(value as i32)
    }
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        let bytes = bytes.ok_or_else(throwable::null_pointer_failure)?;
        if offset < 0 || count < 0 || offset > bytes.len() || count > bytes.len() - offset {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let Some(source) = &self.bytes else {
            return Ok(if count == 0 { 0 } else { -1 });
        };
        let mut position = lock(&self.position);
        if *position >= source.len() {
            return Ok(-1);
        }
        let count = count.min(source.len() - *position);
        if count <= 0 {
            return Ok(0);
        }
        bytes
            .copy_from(offset, Some(source), *position, count)
            .map_err(|_| throwable::index_out_of_bounds_failure())?;
        *position += count;
        Ok(count)
    }
    fn available(&self) -> Result<i32, CallbackFailure> {
        Ok(self
            .bytes
            .as_ref()
            .map_or(0, |bytes| bytes.len() - *lock(&self.position)))
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        Ok(())
    }
}
