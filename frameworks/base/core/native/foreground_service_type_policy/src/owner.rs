// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ForegroundServiceTypePolicy.java
// Copyright (C) 2022 The Android Open Source Project

//! One process-shared Android-14 ForegroundServiceTypePolicy, in its original Framework owner.
#![allow(missing_docs)]
use crate::native_fgs_type_policy_abi::*;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
mod policies;
use policies::{Permission, Specification};
struct Custom {
    context: *mut c_void,
    check: CustomCheck,
    release: Release,
}
unsafe impl Send for Custom {}
unsafe impl Sync for Custom {}
impl Drop for Custom {
    fn drop(&mut self) {
        unsafe { (self.release)(self.context) }
    }
}
struct Policy {
    spec: Specification,
    enforce: AtomicBool,
    custom: Mutex<Option<Arc<Custom>>>,
}
static DEFAULT: Mutex<Option<Arc<Vec<Policy>>>> = Mutex::new(None);
fn policies() -> Arc<Vec<Policy>> {
    let mut slot = DEFAULT.lock().unwrap_or_else(|e| e.into_inner());
    slot.get_or_insert_with(|| {
        Arc::new(
            policies::specifications()
                .into_iter()
                .map(|spec| {
                    let enforce = AtomicBool::new(spec.flag.is_some());
                    Policy {
                        spec,
                        enforce,
                        custom: Mutex::new(None),
                    }
                })
                .collect(),
        )
    })
    .clone()
}
struct Invocation<'a> {
    request: &'a Request,
    calls: &'a Calls,
    context: *mut c_void,
}
impl Invocation<'_> {
    fn query(&self, kind: i32, number: i64, text: &str) -> Result<i64, ()> {
        let result = unsafe {
            (self.calls.query)(self.context, self.request, kind, number, Text::new(text))
        };
        if result == QUERY_ERROR {
            Err(())
        } else {
            Ok(result)
        }
    }
    fn permission(&self, permission: &Permission) -> Result<bool, ()> {
        let allow = self.request.allow_while_in_use;
        match permission {
            Permission::Regular(name) => {
                // PermissionChecker preflight is first, including hard/soft denial distinction.
                let result = self.query(PREFLIGHT, 0, name)?;
                if result == 2 {
                    return Ok(false);
                } // PERMISSION_HARD_DENIED
                let op = self.query(PERMISSION_OP, 0, name)?;
                if op == -1 {
                    return Ok(result == 0);
                }
                Ok(match self.query(RAW_OP, op, "")? {
                    0 => true,
                    3 => result == 0,
                    4 => {
                        self.query(CONFIG_BOOL, 1, "fgs_type_fg_perm_enforcement_flag")? == 0
                            || allow
                    }
                    1 => allow && result == 1,
                    _ => false,
                })
            }
            Permission::AppOp(op, _) => {
                let mode = self.query(RAW_OP, i64::from(*op), "")?;
                Ok(mode == 0 || (allow && mode == 4))
            }
            Permission::Role(role) => Ok(self.query(ROLE_HOLDER, 0, role)? != 0),
            Permission::UsbDevice => Ok(self.query(USB_DEVICE, 0, "")? != 0),
            Permission::UsbAccessory => Ok(self.query(USB_ACCESSORY, 0, "")? != 0),
        }
    }
    fn changed(&self, id: i64) -> Result<bool, ()> {
        Ok(id != 0 && self.query(CHANGE_ENABLED, id, "")? != 0)
    }
    fn check(&self, policy: &Policy) -> Result<i32, ()> {
        if self.changed(policy.spec.disabled)? {
            return Ok(3);
        }
        let mut granted = true;
        for permission in policy.spec.all {
            if !self.permission(permission)? {
                granted = false;
                break;
            }
        }
        if granted {
            let mut check_custom = true;
            if let Some(any) = policy.spec.any {
                granted = false;
                for permission in any {
                    if self.permission(permission)? {
                        granted = true;
                        break;
                    }
                }
                if granted {
                    check_custom = false;
                }
            }
            if check_custom {
                // Only retain the callback reference under the synchronization primitive.
                // No policy/global lock is held over Context/AMS callbacks or release.
                let custom = policy
                    .custom
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(custom) = custom {
                    let value = unsafe {
                        (custom.check)(custom.context, self.request, self.calls, self.context)
                    };
                    if value == QUERY_ERROR {
                        return Err(());
                    }
                    granted = value != 0;
                }
            }
        }
        if !granted {
            return Ok(
                if policy.enforce.load(Ordering::Acquire) && self.changed(254662522)? {
                    5
                } else {
                    4
                },
            );
        }
        Ok(if self.changed(policy.spec.deprecated)? {
            2
        } else {
            1
        })
    }
}
/// Synchronous original lookup/check; caller retains request, operations and result storage.
/// # Safety
/// Request, calls, context and all borrowed text remain valid through synchronous completion.
/// Callbacks must not unwind; error callbacks retain their own copies of borrowed text.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_fgs_policy_check(
    kind: i32,
    fallback: i32,
    request: *const Request,
    calls: *const Calls,
    context: *mut c_void,
    result: ResultCallback,
) {
    let owner = policies();
    let policy = owner
        .iter()
        .find(|p| p.spec.kind == kind)
        .or_else(|| owner.iter().find(|p| p.spec.kind == fallback));
    let Some(policy) = policy else {
        ( (*calls).error)(context, Text::new(&format!("Invalid default fgs type {fallback}")));
        result(context, -1, fallback, false, Text::new(""));
        return;
    };
    let invocation = Invocation {
        request: &*request,
        calls: &*calls,
        context,
    };
    let code = invocation.check(policy).unwrap_or(-1);
    result(
        context,
        code,
        policy.spec.kind,
        policy.spec.foreground_only,
        Text::new(&policy.spec.permission_string()),
    );
}
/// Installs the original custom checker. Null removes it; replacement releases old owner outside lock.
/// # Safety
/// A non-null context is transferred with valid thread-safe check/release functions; both remain
/// loaded until release. Check borrows each invocation and may not retain its request or calls.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_fgs_policy_set_custom(
    kind: i32,
    context: *mut c_void,
    check: CustomCheck,
    release: Release,
) -> bool {
    let incoming = (!context.is_null()).then(|| {
        Arc::new(Custom {
            context,
            check,
            release,
        })
    });
    let owner = policies();
    if let Some(policy) = owner.iter().find(|p| p.spec.kind == kind) {
        let old = std::mem::replace(
            &mut *policy.custom.lock().unwrap_or_else(|e| e.into_inner()),
            incoming,
        );
        drop(old);
        true
    } else {
        false
    }
}
/// The original per-flag refresh; query DeviceConfig only if this policy owns that flag.
/// # Safety
/// Flag bytes, request, calls and context remain valid through this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_fgs_policy_update_flag(
    flag: Text,
    request: *const Request,
    calls: *const Calls,
    context: *mut c_void,
) -> bool {
    let owner = policies();
    if let Some(policy) = owner.iter().find(|p| p.spec.flag == Some(flag.get())) {
        let invocation = Invocation {
            request: &*request,
            calls: &*calls,
            context,
        };
        let Ok(value) = invocation.query(CONFIG_BOOL, 1, flag.get()) else { return false; };
        policy.enforce.store(value != 0, Ordering::Release);
    }
    true
}
