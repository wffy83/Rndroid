// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/RemoteAnimationRunnerCompat.java
// Copyright (C) 2018 The Android Open Source Project

//! Original RemoteAnimationRunnerCompat.wrap cold object. The runner is the
//! same logical object; this cold path does not publish finish-runnable entries.
//! Positive transition target wrapping/rotation is outside this cold batch.
use native_application_abi::Reference;
use native_binder_constructor_sdk::LogicalBinder;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct WrapperFields{_runner:LogicalBinder}
/// Constructs the original anonymous remote-transition wrapper around this same
/// logical runner, retaining its independent image through final release RETURN.
pub fn wrap(runner:&LogicalBinder)->Result<LogicalBinder,CallbackFailure>{unsafe{
    let fields=Arc::new(WrapperFields{_runner:runner.clone()});
    let object=Reference::from_raw_parts(Arc::into_raw(fields).cast(),retain,release);
    let declaration=native_binder_constructor_abi::Declaration{object,source_root:None};
    native_remote_transition_client::new_stub(&declaration,"com.android.systemui.shared.system.RemoteAnimationRunnerCompat$1")
}}
// API: C:android.window.IRemoteTransition.Stub#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::<WrapperFields>::increment_strong_count(data.cast());}
// API: C:android.window.IRemoteTransition.Stub#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::<WrapperFields>::from_raw(data.cast()));}
