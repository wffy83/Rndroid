// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C client of the process-shared Framework FGS policy.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_fgs_type_policy_client;
#[cfg(not(native_framework_libcore))]
extern crate native_fgs_type_policy_abi;

use crate::native_fgs_type_policy_abi::*;
pub use crate::native_fgs_type_policy_abi::{
    CHANGE_ENABLED, CONFIG_BOOL, PERMISSION_OP, PREFLIGHT, RAW_OP, ROLE_HOLDER, USB_ACCESSORY,
    USB_DEVICE,
};
use std::{ffi::c_void, sync::Arc};
pub struct Caller<'a> {
    pub uid: i32,
    pub pid: i32,
    pub package: &'a str,
    pub allow_while_in_use: bool,
}
/// Only facts from the original Context/CompatChanges/DeviceConfig. No policy is implemented here.
pub trait Context: Send + Sync {
    fn query(
        &self,
        caller: &Caller<'_>,
        operation: i32,
        number: i64,
        name: &str,
    ) -> Result<i64, String>;
}
pub trait CustomPermission: Send + Sync {
    fn check(&self, caller: &Caller<'_>) -> Result<bool, String>;
}
pub struct CheckedPolicy {
    pub code: i32,
    pub kind: i32,
    pub foreground_only: bool,
    pub permissions: String,
}
#[cfg(native_framework_libcore)]
use crate::native_fgs_type_policy::native_fgs_policy_check;
#[cfg(native_framework_libcore)]
use crate::native_fgs_type_policy::native_fgs_policy_set_custom;
extern "C" {
    #[cfg(not(native_framework_libcore))] fn native_fgs_policy_check(
        kind: i32,
        fallback: i32,
        request: *const Request,
        calls: *const Calls,
        context: *mut c_void,
        result: ResultCallback,
    );
    #[cfg(not(native_framework_libcore))] fn native_fgs_policy_set_custom(
        kind: i32,
        context: *mut c_void,
        check: CustomCheck,
        release: Release,
    ) -> bool;
    fn native_fgs_policy_update_flag(
        flag: Text,
        request: *const Request,
        calls: *const Calls,
        context: *mut c_void,
    ) -> bool;
}
struct Invocation<'a> {
    source: &'a dyn Context,
    error: Option<String>,
    result: Option<CheckedPolicy>,
}
unsafe fn caller<'a>(request: *const Request) -> Caller<'a> {
    let r = &*request;
    Caller {
        uid: r.uid,
        pid: r.pid,
        package: r.package.get(),
        allow_while_in_use: r.allow_while_in_use,
    }
}
unsafe extern "C" fn query(
    ctx: *mut c_void,
    req: *const Request,
    op: i32,
    number: i64,
    name: Text,
) -> i64 {
    let call = &mut *ctx.cast::<Invocation>();
    match call.source.query(&caller(req), op, number, name.get()) {
        Ok(value) => value,
        Err(error) => {
            call.error = Some(error);
            QUERY_ERROR
        }
    }
}
unsafe extern "C" fn error(ctx: *mut c_void, message: Text) {
    (*ctx.cast::<Invocation>()).error = Some(message.get().to_owned());
}
static CALLS: Calls = Calls { query, error };
unsafe extern "C" fn result(
    ctx: *mut c_void,
    code: i32,
    kind: i32,
    foreground_only: bool,
    names: Text,
) {
    (*ctx.cast::<Invocation>()).result = Some(CheckedPolicy {
        code,
        kind,
        foreground_only,
        permissions: names.get().to_owned(),
    });
}
fn request(caller: &Caller<'_>) -> Request {
    Request {
        uid: caller.uid,
        pid: caller.pid,
        package: Text::new(caller.package),
        allow_while_in_use: caller.allow_while_in_use,
    }
}
pub fn check(
    source: &dyn Context,
    caller: Caller<'_>,
    kind: i32,
    fallback: i32,
) -> Result<CheckedPolicy, String> {
    let mut call = Invocation {
        source,
        error: None,
        result: None,
    };
    unsafe {
        native_fgs_policy_check(
            kind,
            fallback,
            &request(&caller),
            &CALLS,
            (&mut call as *mut Invocation).cast(),
            result,
        );
    }
    if let Some(error) = call.error {
        return Err(error);
    }
    let result = call.result.expect("synchronous FGS policy result");
    assert_ne!(result.code, -1, "FGS failure without original error");
    Ok(result)
}
unsafe extern "C" fn custom(
    ctx: *mut c_void,
    req: *const Request,
    calls: *const Calls,
    output: *mut c_void,
) -> i64 {
    match (*ctx.cast::<Arc<dyn CustomPermission>>()).check(&caller(req)) {
        Ok(value) => i64::from(value),
        Err(message) => {
            ((*calls).error)(output, Text::new(&message));
            QUERY_ERROR
        }
    }
}
unsafe extern "C" fn release(ctx: *mut c_void) {
    drop(Box::from_raw(ctx.cast::<Arc<dyn CustomPermission>>()));
}
pub fn set_custom(kind: i32, permission: Option<Arc<dyn CustomPermission>>) -> bool {
    let ctx = permission.map_or(std::ptr::null_mut(), |p| Box::into_raw(Box::new(p)).cast());
    unsafe { native_fgs_policy_set_custom(kind, ctx, custom, release) }
}
pub fn update_flag(source: &dyn Context, caller: Caller<'_>, flag: &str) -> Result<(), String> {
    let mut call = Invocation {
        source,
        error: None,
        result: None,
    };
    let ok = unsafe {
        native_fgs_policy_update_flag(
            Text::new(flag),
            &request(&caller),
            &CALLS,
            (&mut call as *mut Invocation).cast(),
        )
    };
    if ok {
        Ok(())
    } else {
        Err(call
            .error
            .expect("FGS flag error must retain original cause"))
    }
}
