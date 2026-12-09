// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Only the original AMS ShellCommand.hang consumer and its Binder shell Parcel envelope.
//! Other AMS commands retain the existing unsupported result; no Shell platform is introduced.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use super::managed_crash_ingress::ManagedCrashBridgeContext;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, SpIBinder};
use native_core_oj::native_print_writer::output_owner::{FileOutputStream, OutputPrintWriter};
use native_framework::{native_binder_death::{self, proxy},
    native_handler_runtime::CallbackFailure, native_parcel_file_descriptor::ParcelFileDescriptor,
    native_parcel_owner::binder_fd::read_file_descriptor,
    native_throwable_sdk as throwable};
use std::{ffi::c_void, sync::Arc};

extern "C" {
    fn native_activity_manager_hang_send_result(receiver: *mut binder::unstable_api::AIBinder, result: i32);
}

struct Invocation {
    input: Option<Arc<ParcelFileDescriptor>>,
    output: Option<Arc<ParcelFileDescriptor>>,
    error: Option<Arc<ParcelFileDescriptor>>,
    args: Option<Vec<Option<Vec<u16>>>>,
    callback: Option<SpIBinder>,
    result: Option<SpIBinder>,
}
fn same(value: &[u16], ascii: &str) -> bool { value.iter().copied().eq(ascii.encode_utf16()) }
fn units(value: &str) -> Result<Vec<u16>, CallbackFailure> {
    let mut output = Vec::new();
    output.try_reserve_exact(value.len()).map_err(|_| throwable::out_of_memory_failure())?;
    output.extend(value.encode_utf16());
    Ok(output)
}
fn concat(parts: &[&[u16]]) -> Result<Vec<u16>, CallbackFailure> {
    let length = parts.iter().try_fold(0usize, |n, part| n.checked_add(part.len()))
        .ok_or_else(throwable::out_of_memory_failure)?;
    let mut output = Vec::new();
    output.try_reserve_exact(length).map_err(|_| throwable::out_of_memory_failure())?;
    for part in parts { output.extend_from_slice(part); }
    Ok(output)
}
fn read_invocation(data: &BorrowedParcel<'_>) -> Result<Arc<Invocation>, CallbackFailure> {
    let mut source = Arc::new(Invocation { input: None, output: None, error: None,
        args: None, callback: None, result: None });
    let result = (|| {
        let invocation = Arc::get_mut(&mut source).expect("unpublished shell invocation");
        invocation.input = read_file_descriptor(data)?;
        invocation.output = read_file_descriptor(data)?;
        invocation.error = read_file_descriptor(data)?;
        let count = proxy::read_int(data);
        if count >= 0 {
            let mut args = Vec::new();
            args.try_reserve_exact(count as usize).map_err(|_| throwable::out_of_memory_failure())?;
            for _ in 0..count { args.push(proxy::read_string16_original(data)?); }
            invocation.args = Some(args);
        }
        // ShellCallback.CREATOR then ResultReceiver.CREATOR each read their original Binder.
        invocation.callback = proxy::read_strong_binder(data);
        invocation.result = proxy::read_strong_binder(data);
        Ok::<_, CallbackFailure>(())
    })();
    match result {
        Ok(()) => Ok(source),
        // Retain already-decoded FD/source prefixes through failure formatting and RETURN;
        // their real PFD finalizers, not an invented partial-parse finally, own retirement.
        Err(failure) => Err(failure),
    }
}

struct Writers<'a> {
    invocation: &'a Invocation,
    output: Option<OutputPrintWriter>,
    error: Option<OutputPrintWriter>,
    output_stream: Option<FileOutputStream>,
    error_stream: Option<FileOutputStream>,
}
impl Writers<'_> {
    fn create_stream(descriptor: &ParcelFileDescriptor) -> Result<FileOutputStream, CallbackFailure> {
        // Original getRawOutputStream stores this actual FileOutputStream(FileDescriptor)
        // before PrintWriter construction. It retains the descriptor and does not own OS close.
        unsafe { FileOutputStream::borrowed_descriptor(descriptor.file_descriptor()) }
            .map_err(|error| match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            })
    }
    fn output(&mut self) -> Result<&OutputPrintWriter, CallbackFailure> {
        if self.output.is_none() {
            if self.output_stream.is_none() {
                let descriptor = self.invocation.output.as_ref().ok_or_else(throwable::null_pointer_failure)?;
                self.output_stream = Some(Self::create_stream(descriptor)?);
            }
            self.output = Some(OutputPrintWriter::from_file_output_stream(
                self.output_stream.as_ref().expect("stored original out stream").clone(), false)?);
        }
        Ok(self.output.as_ref().expect("initialized original out writer"))
    }
    fn error(&mut self) -> Result<&OutputPrintWriter, CallbackFailure> {
        if self.error.is_none() {
            if self.error_stream.is_none() {
                let descriptor = self.invocation.error.as_ref().or(self.invocation.output.as_ref())
                    .ok_or_else(throwable::null_pointer_failure)?;
                self.error_stream = Some(Self::create_stream(descriptor)?);
            }
            self.error = Some(OutputPrintWriter::from_file_output_stream(
                self.error_stream.as_ref().expect("stored original err stream").clone(), false)?);
        }
        Ok(self.error.as_ref().expect("initialized original err writer"))
    }
    fn flush(&self) -> Result<(), CallbackFailure> {
        // BasicShellCommandHandler finally flushes only writers actually created, out first.
        if let Some(output) = &self.output { output.flush()?; }
        if let Some(error) = &self.error { error.flush()?; }
        Ok(())
    }
}
fn run_hang(context: &ManagedCrashBridgeContext, invocation: &Invocation,
    writers: &mut Writers<'_>) -> Result<i32, CallbackFailure> {
    // ActivityManagerShellCommand.onCommand obtains pw before dispatching the command.
    let _ = writers.output()?;
    let args = invocation.args.as_ref().expect("selected hang command array");
    let mut allow_restart = false;
    for arg in &args[1..] {
        let arg = arg.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        // Exact getNextOption: stop at a non-option or --; trailing arguments aren't consumed.
        if !arg.starts_with(&[b'-' as u16]) || same(arg, "--") { break; }
        let option = if arg.len() > 2 && arg[1] != b'-' as u16 { &arg[..2] } else { arg };
        if same(option, "--allow-restart") { allow_restart = true; }
        else {
            let message = concat(&[&units("Error: Unknown option: ")?, option])?;
            writers.error()?.borrowed().println(Some(&message))?;
            return Ok(-1);
        }
    }
    writers.output()?.borrowed().println(Some(&units("Hanging the system...")?))?;
    writers.output()?.flush()?;
    // The getShellCallbackBinder dereference is inside runHang's NPE catch, after the flush.
    let result = invocation.callback.clone().ok_or_else(throwable::null_pointer_failure)
        .and_then(|who| super::hang::hang(context, Some(who), allow_restart));
    match result {
        Ok(()) => Ok(0),
        Err(failure) if throwable::catch_membership(&failure) == Some(throwable::CatchMembership::NullPointer) => {
            let mut bytes = [0u8; 32]; let mut rest = &mut bytes[..];
            std::io::Write::write_fmt(&mut rest, format_args!("{}",
                native_framework::native_binder_process::calling_pid())).expect("fixed decimal PID capacity");
            let length = 32 - rest.len();
            let pid = units(std::str::from_utf8(&bytes[..length]).expect("ASCII PID"))?;
            let message = concat(&[&units("Hanging failed, since caller ")?, &pid,
                &units(" did not provide a ShellCallback!")?])?;
            writers.output()?.borrowed().println(Some(&message))?;
            writers.output()?.flush()?;
            Ok(1)
        },
        Err(failure) => Err(failure),
    }
}
fn execute(context: &ManagedCrashBridgeContext, invocation: &Invocation) -> Result<(), CallbackFailure> {
    let selected = invocation.args.as_ref().and_then(|args| args.first())
        .and_then(Option::as_ref).map_or(false, |name| same(name, "hang"));
    if !selected {
        // Existing published BBinder's unsupported command result. No other AMS
        // Shell command/help/dump is silently implemented or acknowledged successful.
        if let Some(result) = &invocation.result {
            unsafe { native_activity_manager_hang_send_result(result.as_native().cast_mut(), -1); }
        }
        return Ok(());
    }
    let mut writers = Writers { invocation, output: None, error: None,
        output_stream: None, error_stream: None };
    // Include failures raised inside this original RemoteException catch in the outer
    // BasicShellCommandHandler Throwable catch, just like an onCommand call frame.
    let command = (|| {
        match run_hang(context, invocation, &mut writers) {
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => {
                let text = throwable::callback_failure_to_string(&failure)?;
                let message = concat(&[&units("Remote exception: ")?, &text])?;
                writers.output()?.borrowed().println(Some(&message))?;
                Ok(-1)
            },
            result => result,
        }
    })();
    let body = (|| {
        match command {
            Ok(result) => Ok(result),
            Err(failure) => {
                // BasicShellCommandHandler's Throwable catch precedes finally flush.
                let writer = writers.error()?;
                writer.borrowed().println(Some(&[]))?;
                writer.borrowed().println(Some(&units("Exception occurred while executing 'hang':")?))?;
                writer.print_stack(&failure)?;
                Ok(-1)
            },
        }
    })();
    // An unchecked flush failure replaces an earlier printing/body failure exactly as finally.
    writers.flush()?;
    let result = body?;
    // Original ShellCommand sends only after BasicShellCommandHandler.exec returned normally.
    if let Some(receiver) = &invocation.result {
        unsafe { native_activity_manager_hang_send_result(receiver.as_native().cast_mut(), result); }
    }
    Ok(())
}
fn close_quietly(descriptor: &Option<Arc<ParcelFileDescriptor>>) -> Result<(), CallbackFailure> {
    if let Some(descriptor) = descriptor {
        if let Err(failure) = descriptor.close() {
            if throwable::catch_membership(&failure) != Some(throwable::CatchMembership::IOException) {
                return Err(failure);
            }
        }
    }
    Ok(())
}
fn shell(context: &ManagedCrashBridgeContext, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>, has_reply: bool) -> Result<(), CallbackFailure> {
    let invocation = read_invocation(data)?;
    let body = if invocation.output.is_some() { execute(context, &invocation) } else { Ok(()) };
    // Original Binder.onTransact finally: ordered closes; an unchecked failure skips the
    // remaining suffix. No added unconditional Drop-close or rollback is introduced.
    let suffix = (|| {
        close_quietly(&invocation.input)?;
        close_quietly(&invocation.output)?;
        close_quietly(&invocation.error)?;
        if has_reply {
            proxy::write_no_exception(reply).map_err(native_binder_death::failure::status_to_callback_failure)
        } else {
            // Original Binder.onTransact has no reply header in this branch. The
            // temporary transport Parcel is not an original reply/permission to write one.
            native_framework::native_strictmode_runtime::clear_gathered_violations();
            Ok(())
        }
    })();
    suffix.and(body)
}

/// Same original JavaBBinder receiver; C++ retains the Binder/borrowed Parcels and finishes
/// the actual platform dispatch span after this synchronous owner call.
/// # Safety
/// context is this published AMS Binder's live original context; data/reply/session are its
/// actual borrowed dispatch objects. C++ retains the same Binder and Parcels through this
/// complete synchronous call and platform completion. No pointer/parcel borrow may escape.
// ABI-INTEROP: JavaBBinder, BBinder::onTransact
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_hang_receiver(context: *const c_void,
    data: *const c_void, reply: *mut c_void, session: *mut c_void,
    shell_command: bool, valid_interface: bool, has_reply: bool, transaction: i32) -> i32 {
    use native_framework::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
    let context = &*context.cast::<ManagedCrashBridgeContext>();
    let data = BorrowedParcel::from_raw(data.cast_mut().cast()).expect("same request");
    let mut reply = BorrowedParcel::from_raw(reply.cast()).expect("same reply");
    let result = if shell_command { shell(context, &data, &mut reply, has_reply) } else { (|| {
        if !valid_interface {
            return Err(throwable::security_message(Some(&units("Binder invocation to an incorrect interface")?)));
        }
        let who = proxy::read_strong_binder(&data);
        let allow_restart = proxy::read_int(&data) != 0;
        native_framework::native_parcel_owner::enforce_no_data_avail(&data)?;
        super::hang::hang(context, who, allow_restart)?;
        proxy::write_no_exception(&mut reply).map_err(native_binder_death::failure::status_to_callback_failure)
    })() };
    let Err(failure) = result else { return 0; };
    let failure = super::render_thread::on_transact_failure(failure, transaction);
    let original = native_framework::native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
    if recovery::native_framework_binder_dispatch_owner_mode(session) == 2 {
        let handled = recovery::native_framework_binder_dispatch_owner_report_oneway_exception(session, &original, false);
            return if handled { 0 } else { binder::StatusCode::UNKNOWN_TRANSACTION as i32 };
    }
    let result = recovery::recover_original_sync_failure(session, failure, &mut reply);
    let result = match result { Ok(result) => Ok(result),
        Err(failure) => recovery::escape_original_sync_failure(session, failure) };
    match result {
        Ok(OriginalSyncReply::Written) => 0,
        Ok(OriginalSyncReply::Escaped(status)) => status as i32,
        Err(_) => binder::StatusCode::INVALID_OPERATION as i32,
    }
}
