// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account's immutable API allocation. The existing `Account` is the service wire value;
//! an APP keeps this original Framework allocation, including UTF-16 String contents.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::Arc;

/// Original final Account fields. accessId is not part of equals/hashCode.
pub struct AccountObject {
    name: Arc<Vec<u16>>,
    kind: Arc<Vec<u16>>,
    access_id: Option<Arc<Vec<u16>>>,
}

fn copy(value: &[u16]) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(value.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.extend_from_slice(value);
    Ok(Arc::new(result))
}

fn empty_argument(field: &str, value: Option<&[u16]>) -> CallbackFailure {
    let mut text: Vec<u16> = format!("the {field} must not be empty: ")
        .to_utf16_vec();
    match value {
        Some(value) => text.extend_from_slice(value),
        None => text.extend("null".encode_utf16()),
    }
    native_throwable_sdk::illegal_argument_message(Some(&text))
}

impl AccountObject {
    /// Account(String,String); validation precedes publishing either final field.
    pub fn new(name: Option<&[u16]>, kind: Option<&[u16]>) -> Result<Arc<Self>, CallbackFailure> {
        let name = match name {
            Some(value) if !value.is_empty() => value,
            _ => return Err(empty_argument("name", name)),
        };
        let kind = match kind {
            Some(value) if !value.is_empty() => value,
            _ => return Err(empty_argument("type", kind)),
        };
        Ok(Arc::new(Self {
            name: copy(name)?,
            kind: copy(kind)?,
            access_id: None,
        }))
    }

    /// Existing service/cache wire results become API objects in this same Account owner.
    /// The wire's accessId side effect remains at its original Parcel creator, not here.
    pub fn from_wire(value: &crate::native_account_framework_values::Account) -> Arc<Self> {
        Arc::new(Self {
            name: Arc::new(value.name.to_utf16_vec()),
            kind: Arc::new(value.account_type.to_utf16_vec()),
            access_id: value.access_id.as_ref().map(|access| Arc::new(access.to_utf16_vec())),
        })
    }

    /// Same immutable final name String used by in-Framework consumers.
    pub fn name(&self) -> &Arc<Vec<u16>> {
        &self.name
    }
    /// Same immutable final type String used by in-Framework consumers.
    pub fn account_type(&self) -> &Arc<Vec<u16>> {
        &self.kind
    }

    /// Projects the existing Account fields for the Framework SyncRequest, without
    /// running Account.CREATOR's first-access effect in the sending process.
    pub(crate) unsafe fn sync_value(handle: *const c_void)
        -> Result<crate::native_account_framework_values::Account, CallbackFailure> {
        let account = &*handle.cast::<Arc<Self>>();
        let text = |units: &Vec<u16>| String::from_utf16(units).map_err(CallbackFailure::new);
        Ok(crate::native_account_framework_values::Account {
            name: text(&account.name)?,
            account_type: text(&account.kind)?,
            access_id: account.access_id.as_deref().map(text).transpose()?,
        })
    }
}

/// Original Account.writeToParcel writes the same three fields, including nullable accessId.
/// Access notification belongs to the actual receiving CREATOR, not this write or retention.
/// # Safety
/// Account and original Parcel are live through the complete synchronous operation.
// API: M:android.accounts.Account#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_account_value_write_to_parcel(value: *const c_void,
    parcel: *mut c_void) -> *mut c_void {
    let value = &*value.cast::<Arc<AccountObject>>();
    let result = (|| {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(
                binder::StatusCode::UNEXPECTED_NULL.into()))?;
        for text in [Some(value.name.as_slice()), Some(value.kind.as_slice()),
            value.access_id.as_deref().map(Vec::as_slice)] {
            native_binder_death::proxy::write_string16(&mut parcel, text)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
impl PartialEq for AccountObject {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.kind == other.kind
    }
}
impl Eq for AccountObject {}

/// Transfers one retention of this actual Account allocation to the API SDK.
pub fn into_handle(account: Arc<AccountObject>) -> *mut c_void {
    Box::into_raw(Box::new(account)).cast()
}

/// Original public Account constructor. A failing call leaves output untouched.
/// # Safety
/// Each nonnull input borrows its declared UTF-16 range; output is an exclusive slot.
// API: C:android.accounts.Account#<init>(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_account_value_new(
    name: *const u16,
    name_len: usize,
    kind: *const u16,
    kind_len: usize,
    output: *mut *mut c_void,
) -> *mut c_void {
    let name = (!name.is_null()).then(|| std::slice::from_raw_parts(name, name_len));
    let kind = (!kind.is_null()).then(|| std::slice::from_raw_parts(kind, kind_len));
    match AccountObject::new(name, kind) {
        Ok(value) => {
            output.write(into_handle(value));
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

/// Retains the same immutable Account object.
/// # Safety
/// value is a live Account API owner handle; the returned retention is released once.
// API: C:android.accounts.Account#<init>(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_account_value_retain(value: *const c_void) -> *mut c_void {
    into_handle((*value.cast::<Arc<AccountObject>>()).clone())
}

/// Releases one API retention without mutating either Account final field.
/// # Safety
/// value is one live owned Account handle, consumed by this call exactly once.
// API: C:android.accounts.Account#<init>(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_account_value_release(value: *mut c_void) {
    drop(Box::from_raw(value.cast::<Arc<AccountObject>>()));
}

/// Borrows the original final name or type String for one synchronous SDK read.
/// # Safety
/// value remains live; callback borrows the selected UTF-16 range only until return.
// API: F:android.accounts.Account#name, F:android.accounts.Account#type
#[no_mangle]
pub unsafe extern "C" fn native_account_value_field(
    value: *const c_void,
    kind: bool,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
) {
    let value = &*value.cast::<Arc<AccountObject>>();
    let field = if kind { &value.kind } else { &value.name };
    receive(output, field.as_ptr(), field.len());
}

/// Original Account.equals: identity fast path, then both final String values; null is false.
/// # Safety
/// left and a nonnull right are borrowed live Account API owner handles.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_account_value_equals(
    left: *const c_void,
    right: *const c_void,
) -> bool {
    if right.is_null() {
        return false;
    }
    let left = &*left.cast::<Arc<AccountObject>>();
    let right = &*right.cast::<Arc<AccountObject>>();
    Arc::ptr_eq(left, right) || left == right
}
