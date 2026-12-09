// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Bundle.java
// Copyright (C) 2007 The Android Open Source Project

//! Original BaseBundle class-static defusing policy. This lives only in the
//! original shared Framework Bundle owner, never in a client or service copy.
use std::sync::atomic::{AtomicBool,Ordering};

// Original private static volatile boolean sShouldDefuse=false. This is NOT
// Bundle's per-instance FLAG_DEFUSABLE and is not inferred from a Context.
static SHOULD_DEFUSE:AtomicBool=AtomicBool::new(false);

/// Original BaseBundle.setShouldDefuse(boolean), used by SystemServer before
/// its services start. The final graph must call this same Framework owner.
pub fn set_should_defuse(value:bool){SHOULD_DEFUSE.store(value,Ordering::SeqCst);}

/// Reads the same original volatile class policy at its actual catch point.
pub fn should_defuse()->bool{SHOULD_DEFUSE.load(Ordering::SeqCst)}

/// Tests the actual top-level Throwable declaration, not a Binder wire status,
/// diagnostic spelling or nested cause. Only the original BadParcelable and
/// BadTypeParcelable constructors issue this immutable exception category.
pub fn is_bad_parcelable(failure:&native_handler_runtime::CallbackFailure)->bool{
    let Some(readout)=native_throwable_sdk::borrowed_readout(failure) else{return false;};
    let Some(root)=(unsafe{readout.root()}) else{return false;};
    unsafe{root.description.as_ref()}.and_then(|description|description.parcel_exception_code())==Some(-2)
}
