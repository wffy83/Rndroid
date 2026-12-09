// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original default LOGCAT_LOGGER and error output; never Debug-print the violation carrier.
//! Native stacks use the mature libunwindstack formatter, retaining Binder stack boundaries.
use super::vm::{
    NativeStrictModeRegistrationKind, NativeStrictModeVmViolation, NativeStrictModeVmViolationKind,
};
use super::{
    NativeFrameView, NativeStrictModeStackTrace, NativeStrictModeViolation,
    NativeStrictModeViolationKind,
};
use std::ffi::{c_void, CStr};
use std::fmt::Write;

extern "C" {
    fn native_strictmode_format_frame(
        index: usize,
        frame: *const NativeFrameView,
        arch: u32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn inet_ntop(
        family: i32,
        source: *const c_void,
        destination: *mut libc::c_char,
        size: libc::socklen_t,
    ) -> *const libc::c_char;
}

pub(super) fn error(message: &str) {
    crate::native_log_output::error(crate::native_log_output::MAIN, "StrictMode", message);
}

fn heading(class: &str, detail: Option<&str>) -> String {
    let mut text = format!("android.os.strictmode.{class}");
    if let Some(detail) = detail {
        text.push_str(": ");
        text.push_str(detail);
    }
    text.push('\n');
    text
}

fn append_stack(text: &mut String, stack: &NativeStrictModeStackTrace) -> Result<(), super::NativeStrictModeError> {
    append_frames(text, stack.frames()?, 0);
    Ok(())
}

pub(super) fn append_frames(text: &mut String, frames: &[super::NativeStrictModeStackFrame], arch: u32) {
    for (index, frame) in frames.iter().enumerate() {
        let mut view = NativeFrameView::empty();
        view.relative_pc = frame.relative_pc;
        view.function_offset = frame.function_offset;
        if let Some(name) = &frame.map_name {
            view.map_name = name.as_ptr();
            view.map_name_length = name.len();
            view.map_name_present = 1;
        }
        if let Some(name) = &frame.function_name {
            view.function_name = name.as_ptr();
            view.function_name_length = name.len();
            view.function_name_present = 1;
        }
        append_frame(text, index, &view, arch);
    }
}

pub(super) fn append_frame(text: &mut String, index: usize, view: &NativeFrameView, arch: u32) {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
        (*context.cast::<String>()).push_str(&String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)));
    }
    unsafe { native_strictmode_format_frame(index, view, arch, (text as *mut String).cast(), receive); }
    text.push('\n');
}

fn log_default(duration: i32, stack: String) {
    let prefix = if duration == -1 {
        "StrictMode policy violation:".to_owned()
    } else {
        format!("StrictMode policy violation; ~duration={duration} ms:")
    };
    crate::native_log_output::debug_record(
        crate::native_log_output::MAIN,
        "StrictMode",
        &format!("{prefix} {stack}"),
    );
}

pub(super) fn thread_violation(violation: &NativeStrictModeViolation) -> Result<(), super::NativeStrictModeError> {
    log_default(violation.duration_millis, thread_report(violation)?.0);
    Ok(())
}

pub(super) fn thread_heading(violation: &NativeStrictModeViolation) -> (String, Option<String>) {
    use NativeStrictModeViolationKind::*;
    let (class, detail) = match &violation.kind {
        DiskRead => ("DiskReadViolation", None),
        DiskWrite => ("DiskWriteViolation", None),
        Network => ("NetworkViolation", None),
        CustomSlowCall(detail) => ("CustomViolation", Some(detail.as_str())),
        ResourceMismatch(detail) => ("ResourceMismatchViolation", Some(detail.as_str())),
        UnbufferedIo => ("UnbufferedIoViolation", None),
        ExplicitGc => ("ExplicitGcViolation", None),
    };
    (heading(class, detail), detail.map(str::to_owned))
}

pub(super) fn thread_report(violation: &NativeStrictModeViolation) -> Result<(String, Option<String>), super::NativeStrictModeError> {
    let (mut text, detail) = thread_heading(violation);
    append_stack(&mut text, &violation.stack)?;
    for stack in &violation.binder_stack {
        text.push_str("# via Binder call with stack:\n");
        append_stack(&mut text, stack)?;
    }
    Ok((text, detail))
}

fn numeric_address(address: &[u8]) -> Option<String> {
    // InetAddress.getByAddress collapses IPv4-mapped IPv6 addresses before getHostAddress().
    let address =
        if address.len() == 16 && address[..10] == [0; 10] && address[10..12] == [0xff, 0xff] {
            &address[12..]
        } else {
            address
        };
    let family = match address.len() {
        4 => libc::AF_INET,
        16 => libc::AF_INET6,
        _ => return None,
    };
    let mut output = [0 as libc::c_char; 46];
    let result = unsafe {
        inet_ntop(
            family,
            address.as_ptr().cast(),
            output.as_mut_ptr(),
            output.len() as libc::socklen_t,
        )
    };
    if result.is_null() {
        None
    } else {
        Some(
            unsafe { CStr::from_ptr(output.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

pub(super) fn vm_violation(violation: &NativeStrictModeVmViolation) -> Result<(), super::NativeStrictModeError> {
    let prefix = if violation.duration_millis == -1 { "StrictMode policy violation:".to_owned() }
        else { format!("StrictMode policy violation; ~duration={} ms:", violation.duration_millis) };
    let mut text: Vec<u16> = format!("{prefix} ").encode_utf16().collect();
    text.extend(vm_report(violation)?.0);
    crate::native_log_output::debug_nullable(crate::native_log_output::MAIN,
        Some(&"StrictMode".encode_utf16().collect::<Vec<_>>()), Some(&text))
        .map(|_| ()).map_err(super::NativeStrictModeError::ReportFailure)
}

pub(super) fn vm_heading(violation: &NativeStrictModeVmViolation) -> Result<(Vec<u16>, Option<Vec<u16>>), super::NativeStrictModeError> {
    use NativeStrictModeVmViolationKind::*;
    if let ClosableObjectLeaked { detail, .. } = &violation.kind {
        let mut text: Vec<u16> = "android.os.strictmode.LeakedClosableViolation: ".encode_utf16().collect();
        text.extend_from_slice(detail.as_utf16());
        text.push(10);
        return Ok((text, Some(detail.as_utf16().to_vec())));
    }
    let (class, detail) = match &violation.kind {
        SqliteObjectLeaked { detail } => ("SqliteObjectLeakedViolation", Some(detail.clone())),
        ClosableObjectLeaked { .. } => unreachable!("handled exact UTF-16 message above"),
        RegistrationLeaked { kind } => (match kind {
                NativeStrictModeRegistrationKind::IntentReceiver => "IntentReceiverLeakedViolation",
            NativeStrictModeRegistrationKind::ServiceConnection => "ServiceConnectionLeakedViolation",
        }, None),
        FileUriExposed { uri, location } => ("FileUriExposedViolation",
            Some(format!("{uri} exposed beyond app through {location}"))),
        ContentUriWithoutPermission { uri, location } => ("ContentUriWithoutPermissionViolation",
            Some(format!("{uri} exposed beyond app through {location} without permission grant flags; did you forget FLAG_GRANT_READ_URI_PERMISSION?"))),
        CleartextNetwork { uid, destination_address, first_packet } => {
            let mut message = format!("Detected cleartext network traffic from UID {uid}");
            if let Some(address) = destination_address.as_deref().and_then(numeric_address) {
                write!(message, " to /{address}").expect("String formatting");
            }
            message.push_str(crate::native_hex_dump::dump_hex_string(first_packet.as_deref())
                .map_err(super::NativeStrictModeError::ReportFailure)?.trim_matches(|c| c <= '\u{20}'));
            message.push(' ');
            ("CleartextNetworkViolation", Some(message))
        }
        UntaggedSocket => ("UntaggedSocketViolation", Some(
            "Untagged socket detected; use TrafficStats.setTrafficStatsTag() to track all network usage".to_owned())),
        ImplicitDirectBoot => ("ImplicitDirectBootViolation", Some(
            "Implicitly relying on automatic Direct Boot filtering; request explicit filtering with PackageManager.MATCH_DIRECT_BOOT flags".to_owned())),
        CredentialProtectedWhileLocked { path, user_id } => ("CredentialProtectedWhileLockedViolation",
            Some(format!("Accessed credential protected path {path} while user {user_id} was locked"))),
        IncorrectContextUse { detail, .. } => ("IncorrectContextUseViolation", Some(detail.clone())),
        UnsafeIntentLaunch { detail } => ("UnsafeIntentLaunchViolation", Some(detail.clone())),
    };
    Ok((heading(class, detail.as_deref()).encode_utf16().collect(),
        detail.map(|text| text.encode_utf16().collect())))
}

pub(super) fn vm_origin_heading(violation: &NativeStrictModeVmViolation) -> Vec<u16> {
    use NativeStrictModeVmViolationKind::*;
    match &violation.kind {
        ClosableObjectLeaked { allocation_message: Some(message), .. } => {
            let mut text: Vec<u16> = "Caused by: java.lang.Throwable: ".encode_utf16().collect();
            text.extend_from_slice(message.as_utf16());
            text.push(10);
            text
        },
        IncorrectContextUse { cause: Some(cause), .. } => format!("Caused by: {cause}\n").encode_utf16().collect(),
        _ => "# origin stack (Native capture; Throwable metadata unavailable):\n".encode_utf16().collect(),
    }
}

pub(super) fn vm_report(violation: &NativeStrictModeVmViolation) -> Result<(Vec<u16>, Option<Vec<u16>>), super::NativeStrictModeError> {
    let (mut text, detail) = vm_heading(violation)?;
    let mut stack = String::new();
    append_stack(&mut stack, &violation.stack)?;
    text.extend(stack.encode_utf16());
    if let Some(origin) = &violation.origin_stack {
        text.extend(vm_origin_heading(violation));
        let mut stack = String::new();
        append_stack(&mut stack, origin)?;
        text.extend(stack.encode_utf16());
    }
    // In particular, do not inspect transient unsafe_intent, tags, or the whole Debug carrier.
    Ok((text, detail))
}
