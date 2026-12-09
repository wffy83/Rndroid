// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 LetterboxConfigurationPersister: the original WMS-owned four volatile positions,
//! AtomicFile recovery, one-shot StrictMode read scope, and PersisterQueue write path.

use native_framework::native_atomic_file::{atomic_file_exists, fail_atomic_write, finish_atomic_write,
    is_io_error, open_atomic_read, start_atomic_write, ScopedOutput};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::AndroidUserStorageEnvironment;
use native_framework::native_strictmode_runtime::NativeStrictMode;
use native_window_manager_proto::windowmanager::LetterboxProto;
use crate::native_wm_persister_queue::{PersisterQueue, WriteQueueItem};
use protobuf::{CodedInputStream, CodedOutputStream, Message};
use std::error::Error;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

const TAG: &str = "WindowManager";
const FILE: &str = "letterbox_config";
type AnyError = Box<dyn Error + Send + Sync>;
/// An original resource-backed Supplier<Integer>; it is invoked only when defaults are needed.
pub(in crate::window_manager) type DefaultSupplier = Arc<dyn Fn() -> Result<i32, AnyError> + Send + Sync>;

fn log_read(error: &dyn Error) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
        &format!("Error reading from LetterboxConfigurationPersister. Using default values! {error}"));
}

fn log_close(error: &dyn Error) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
        &format!("Error reading from LetterboxConfigurationPersister {error}"));
}

fn log_write(error: &dyn Error) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
        &format!("Error writing to LetterboxConfigurationPersister. Using default values! {error}"));
}

struct Positions {
    horizontal: AtomicI32,
    vertical: AtomicI32,
    book: AtomicI32,
    tabletop: AtomicI32,
}

impl Positions {
    fn new() -> Self {
        Self { horizontal: AtomicI32::new(0), vertical: AtomicI32::new(0),
            book: AtomicI32::new(0), tabletop: AtomicI32::new(0) }
    }

    fn snapshot(&self) -> [i32; 4] {
        // Four separate Java volatile reads; this is deliberately not an atomic tuple.
        [self.horizontal.load(Ordering::SeqCst), self.vertical.load(Ordering::SeqCst),
            self.book.load(Ordering::SeqCst), self.tabletop.load(Ordering::SeqCst)]
    }
}

/// One LetterboxConfiguration-owned persister; `start` is separate because the AOSP outer
/// constructor first registers DeviceConfig and reads its resources, then starts this queue.
pub(in crate::window_manager) struct LetterboxConfigurationPersister {
    _device_context: NativeApplicationContext,
    defaults: [DefaultSupplier; 4],
    file: PathBuf,
    positions: Positions,
    queue: PersisterQueue,
}

impl LetterboxConfigurationPersister {
    /// Constructs the original device-protected Context, AtomicFile path, queue and one-shot
    /// read before the outer LetterboxConfiguration constructor reads its other resources.
    pub(in crate::window_manager) fn new(system_ui_context: &NativeApplicationContext,
        defaults: [DefaultSupplier; 4]) -> Result<Self, AnyError> {
        let device_context = system_ui_context.create_device_protected_storage_context();
        let folder = AndroidUserStorageEnvironment::from_process_environment()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?
            .data_system_directory();
        let file = folder.join(FILE);
        let queue = PersisterQueue::new()?;
        let persister = Self { _device_context: device_context, defaults, file,
            positions: Positions::new(), queue };
        NativeStrictMode::with_fresh_lax_thread_policy_no_finally(|| {
            persister.read_current_configuration()
        })?;
        Ok(persister)
    }

    /// Starts the original queue Thread after the outer configuration constructor completes.
    pub(in crate::window_manager) fn start(&self) -> Result<(), AnyError> { Ok(self.queue.start_persisting()?) }

    /// Returns the current normal/book-mode horizontal volatile position.
    pub(in crate::window_manager) fn horizontal_position(&self, for_book_mode: bool) -> i32 {
        if for_book_mode { self.positions.book.load(Ordering::SeqCst) }
        else { self.positions.horizontal.load(Ordering::SeqCst) }
    }

    /// Returns the current normal/tabletop vertical volatile position.
    pub(in crate::window_manager) fn vertical_position(&self, for_tabletop_mode: bool) -> i32 {
        if for_tabletop_mode { self.positions.tabletop.load(Ordering::SeqCst) }
        else { self.positions.vertical.load(Ordering::SeqCst) }
    }

    /// Updates the chosen horizontal volatile and queues a flush write only on change.
    pub(in crate::window_manager) fn set_horizontal_position(&self, for_book_mode: bool, position: i32) {
        let field = if for_book_mode { &self.positions.book } else { &self.positions.horizontal };
        if field.load(Ordering::SeqCst) != position {
            field.store(position, Ordering::SeqCst);
            self.update_configuration();
        }
    }

    /// Updates the chosen vertical volatile and queues a flush write only on change.
    pub(in crate::window_manager) fn set_vertical_position(&self, for_tabletop_mode: bool, position: i32) {
        let field = if for_tabletop_mode { &self.positions.tabletop } else { &self.positions.vertical };
        if field.load(Ordering::SeqCst) != position {
            field.store(position, Ordering::SeqCst);
            self.update_configuration();
        }
    }

    fn use_default_value(&self) -> Result<(), AnyError> {
        // Each supplier and assignment is ordered; a later failure retains earlier writes.
        self.positions.horizontal.store((self.defaults[0])()?, Ordering::SeqCst);
        self.positions.vertical.store((self.defaults[1])()?, Ordering::SeqCst);
        self.positions.book.store((self.defaults[2])()?, Ordering::SeqCst);
        self.positions.tabletop.store((self.defaults[3])()?, Ordering::SeqCst);
        Ok(())
    }

    fn read_current_configuration(&self) -> Result<(), AnyError> {
        // AtomicFile.exists is outside Java's IOException catch/finally.
        if !atomic_file_exists(&self.file)? { return self.use_default_value(); }
        let mut input = match open_atomic_read(&self.file) {
            Ok(input) => input,
            Err(error) if is_io_error(&error) => { log_read(&error); return self.use_default_value(); }
            Err(error) => return Err(error.into()),
        };
        let read = (|| -> io::Result<[i32; 4]> {
            let mut bytes = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let length = input.read(&mut buffer)?;
                if length == 0 { break; }
                bytes.extend_from_slice(&buffer[..length]);
            }
            let mut stream = CodedInputStream::from_bytes(&bytes);
            let proto = LetterboxProto::parse_from(&mut stream)
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            stream.check_eof().map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            Ok([
                proto.get_letterbox_position_for_horizontal_reachability() as i32,
                proto.get_letterbox_position_for_vertical_reachability() as i32,
                proto.get_letterbox_position_for_book_mode_reachability() as i32,
                proto.get_letterbox_position_for_tabletop_mode_reachability() as i32,
            ])
        })();
        let result = match read {
            Ok([horizontal, vertical, book, tabletop]) => {
                self.positions.horizontal.store(horizontal, Ordering::SeqCst);
                self.positions.vertical.store(vertical, Ordering::SeqCst);
                self.positions.book.store(book, Ordering::SeqCst);
                self.positions.tabletop.store(tabletop, Ordering::SeqCst);
                Ok(())
            }
            Err(error) if is_io_error(&error) => { log_read(&error); self.use_default_value() }
            Err(error) => Err(error.into()),
        };
        // The original finally closes even after a read/parse failure. Only IOException from
        // close is caught; it resets all four positions again, in supplier order.
        match input.close() {
            Ok(()) => result,
            Err(error) if error.is_io() => {
                self.use_default_value()?;
                log_close(&error);
                result
            }
            Err(error) => Err(error.into()),
        }
    }

    fn update_configuration(&self) {
        self.queue.add_item(Arc::new(UpdateValuesCommand {
            file: self.file.clone(), values: self.positions.snapshot(),
        }), true);
    }
}

struct UpdateValuesCommand {
    file: PathBuf,
    values: [i32; 4],
}

impl UpdateValuesCommand {
    fn encode(&self) -> protobuf::ProtobufResult<Vec<u8>> {
        let mut bytes = Vec::new();
        {
            let mut stream = CodedOutputStream::vec(&mut bytes);
            // Nano emits only non-default scalars and keeps raw enum integers, including a
            // caller-supplied out-of-range int. The tags are the AOSP windowmanager.proto tags.
            for (index, value) in self.values.into_iter().enumerate() {
                if value != 0 { stream.write_enum(index as u32 + 1, value)?; }
            }
            stream.flush()?;
        }
        Ok(bytes)
    }
}

impl WriteQueueItem for UpdateValuesCommand {
    fn process(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let bytes = self.encode().map_err(CallbackFailure::new)?;
        let mut output: Option<ScopedOutput> = None;
        let result = (|| -> io::Result<()> {
            let (file, _) = start_atomic_write(&self.file)?;
            output = Some(file);
            output.as_mut().expect("opened AtomicFile").write_all(&bytes)?;
            finish_atomic_write(&self.file, output.as_ref().expect("opened AtomicFile"))
        })();
        if let Err(error) = result {
            if !is_io_error(&error) {
                return Err(atomic_failure(error));
            }
            if let Some(file) = output.as_ref() {
                if let Err(fail_error) = fail_atomic_write(&self.file, file) {
                    if !is_io_error(&fail_error) { return Err(atomic_failure(fail_error)); }
                }
            }
            log_write(&error);
        }
        Ok(())
    }
}

fn atomic_failure(error: io::Error)
    -> native_framework::native_handler_runtime::CallbackFailure {
    use native_framework::native_handler_runtime::CallbackFailure;
    match native_framework::native_atomic_file::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
