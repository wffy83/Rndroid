// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ITelephonyRegistry endpoint; same local interface and remote Binder authority.
use super::{Error, NativeTelephonyRegistryPermissionPolicyOwner, PhoneListen};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable};
use binder::unstable_api::AIBinder;
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_framework::native_context_abi::StatusRef;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_telephony_registry_manager::{DESCRIPTOR, ListenRequest, LocalRegistry, SubscriptionChange};
use native_framework::native_telephony_callback::DisplayInfo;
use std::{ffi::c_void, sync::{Arc, Once}};
struct Registry(Arc<NativeTelephonyRegistryPermissionPolicyOwner>);
type Complete = unsafe extern "C" fn(*mut c_void, StatusRef);
extern "C" { fn AIBinder_incStrong(pointer: *mut AIBinder); }
fn transaction_not_implemented(code: u32) -> Status {
    // This is a Native diagnostic, NOT the completed Android operation. A known unimplemented
    // transaction must not use UNKNOWN_TRANSACTION: the original unversioned proxy ignores
    // transact=false and can read the empty reply as success.
    let message = format!("Native TelephonyRegistry transaction {code} is not implemented; normal bootstrap remains incomplete");
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "TelephonyRegistry", &message);
    Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION, Some(message))
}
fn failure(error: Error) -> Status {
    let error = match error.downcast::<Status>() { Ok(status) => return *status, Err(error) => error };
    // Keep the actual producer object until its full shared exception readout is available.
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "TelephonyRegistry",
        &format!("Native exception readout incomplete: {error}"));
    unsafe extern "C" fn retain(pointer: *mut c_void) { Arc::increment_strong_count(pointer.cast::<Error>()); }
    unsafe extern "C" fn release(pointer: *mut c_void) { Arc::decrement_strong_count(pointer.cast::<Error>()); }
    let original = unsafe { binder::LocalException::from_owned(Arc::into_raw(Arc::new(error)).cast_mut().cast(),
        std::ptr::null(), retain, release) };
    Status::from(StatusCode::UNKNOWN_ERROR).with_local_exception(original)
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (name, trace) = match code {
        1 => ("addOnSubscriptionsChangedListener", "AIDL::java::ITelephonyRegistry::addOnSubscriptionsChangedListener::server"),
        3 => ("removeOnSubscriptionsChangedListener", "AIDL::java::ITelephonyRegistry::removeOnSubscriptionsChangedListener::server"),
        23 => ("notifySubscriptionInfoChanged", "AIDL::java::ITelephonyRegistry::notifySubscriptionInfoChanged::server"),
        28 => ("notifyDisplayInfoChanged", "AIDL::java::ITelephonyRegistry::notifyDisplayInfoChanged::server"),
        4 => ("listenWithEventList", "AIDL::java::ITelephonyRegistry::listenWithEventList::server"),
        30 => ("notifyActiveDataSubIdChanged", "AIDL::java::ITelephonyRegistry::notifyActiveDataSubIdChanged::server"),
        44 => ("addCarrierPrivilegesCallback", "AIDL::java::ITelephonyRegistry::addCarrierPrivilegesCallback::server"),
        45 => ("removeCarrierPrivilegesCallback", "AIDL::java::ITelephonyRegistry::removeCarrierPrivilegesCallback::server"),
        46 => ("notifyCarrierPrivilegesChanged", "AIDL::java::ITelephonyRegistry::notifyCarrierPrivilegesChanged::server"),
        47 => ("notifyCarrierServiceChanged", "AIDL::java::ITelephonyRegistry::notifyCarrierServiceChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.TelephonyRegistry", method_name: name,
        transaction_code: code as i32, trace_name: Some(trace) })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32, _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
struct ListenParcel {
    fine: bool, coarse: bool, sub: i32, package: Option<String>, feature: Option<String>,
    callback: Option<SpIBinder>, events: Option<Vec<i32>>, notify: bool,
}
enum Call { Listen(ListenParcel), ActiveData(i32),
    DisplayInfo(i32, i32, DisplayInfo),
    Subscriptions(bool, Option<String>, Option<String>, Option<SpIBinder>), SubscriptionNotify,
    Add(i32, SpIBinder, String, Option<String>), Remove(SpIBinder, String),
    Privileges(i32, Vec<String>, Vec<i32>), Service(i32, Option<String>, i32) }
impl Remotable for Registry {
    fn get_descriptor() -> &'static str { DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new(); static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header); CLASS = Some(class); });
        unsafe { CLASS.unwrap() }
    }
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> std::result::Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else {
            // API-34 original interface has 52 declared methods. An unimplemented known void
            // method must not return UNKNOWN_TRANSACTION and masquerade as success to its proxy.
            return if (1..=52).contains(&code) { reply.write(&transaction_not_implemented(code)) }
                else { Err(StatusCode::UNKNOWN_TRANSACTION) };
        };
        let mut dispatch = Transaction::enter(entry)?;
        let decoded = (|| { let call = match code {
            1 => Call::Subscriptions(true, data.read()?, data.read()?, data.read()?),
            3 => Call::Subscriptions(false, data.read()?, None, data.read()?),
            23 => Call::SubscriptionNotify,
            28 => {
                let phone = data.read()?;
                let sub_id = data.read()?;
                let present: i32 = data.read()?;
                if present == 0 { return Err(StatusCode::UNEXPECTED_NULL); }
                Call::DisplayInfo(phone, sub_id, DisplayInfo {
                    network_type: data.read()?, override_network_type: data.read()?,
                    is_roaming: data.read()?,
                })
            },
            4 => Call::Listen(ListenParcel { fine: data.read()?, coarse: data.read()?, sub: data.read()?,
                package: data.read()?, feature: data.read()?, callback: data.read()?, events: data.read()?, notify: data.read()? }),
            44 => Call::Add(data.read()?, data.read()?, data.read()?, data.read()?),
            30 => Call::ActiveData(data.read()?),
            45 => Call::Remove(data.read()?, data.read()?),
            46 => Call::Privileges(data.read()?, data.read()?, data.read()?),
            47 => Call::Service(data.read()?, data.read()?, data.read()?),
            _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
        };
        if code != 23 && data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); } Ok(call) })();
        let result = match decoded {
            Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
            Ok(call) => {
                let result = match call {
                    Call::Subscriptions(true, package, tag, callback) => self.0.add_subscriptions_listener(
                        package.as_deref(), tag.as_deref(), callback),
                    Call::Subscriptions(false, _, _, callback) => self.0.remove_subscriptions_listener(callback),
                    Call::SubscriptionNotify => self.0.notify_subscription_info_changed(),
                    Call::DisplayInfo(phone, sub_id, info) =>
                        self.0.notify_display_info_changed(phone, sub_id, info),
                    Call::Listen(call) => self.0.listen(PhoneListen { renounce_fine: call.fine,
                        renounce_coarse: call.coarse, sub_id: call.sub, package: call.package.as_deref(),
                        feature: call.feature.as_deref(), callback: call.callback,
                        events: call.events.as_deref(), notify_now: call.notify }),
                    Call::Add(phone, callback, package, tag) => self.0.add_carrier(phone, callback, package, tag),
                    Call::ActiveData(sub_id) => self.0.notify_active_data_sub_id_changed(sub_id),
                    Call::Remove(callback, package) => self.0.remove_carrier(&callback, &package),
                    Call::Privileges(phone, packages, uids) => self.0.notify_carrier_privileges_changed(phone, packages, uids),
                    Call::Service(phone, package, uid) => self.0.notify_carrier_service_changed(phone, package, uid),
                };
                match result { Ok(()) => reply.write(&Status::ok()),
                    Err(error) => dispatch.recover_service_failure(&failure(error), reply) }
            },
        };
        dispatch.finish(data, reply); result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
}
pub(super) fn create(owner: Arc<NativeTelephonyRegistryPermissionPolicyOwner>) -> SpIBinder {
    let binder = Binder::new(Registry(owner.clone())).as_binder();
    unsafe extern "C" fn release(pointer: *mut c_void) { drop(Box::from_raw(pointer.cast::<Arc<NativeTelephonyRegistryPermissionPolicyOwner>>())); }
    unsafe extern "C" fn listen(pointer: *mut c_void, request: *const ListenRequest, complete: Complete, output: *mut c_void) {
        let request = &*request;
        if !request.callback.is_null() { AIBinder_incStrong(request.callback.cast()); }
        let callback = binder::unstable_api::new_spibinder(request.callback.cast());
        let text = |pointer: *const u8, length: usize| (!pointer.is_null()).then(||
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(pointer, length)));
        let owner = &*pointer.cast::<Arc<NativeTelephonyRegistryPermissionPolicyOwner>>();
        let result = owner.listen(PhoneListen { renounce_fine: request.renounce_fine,
            renounce_coarse: request.renounce_coarse, sub_id: request.sub_id,
            package: text(request.package, request.package_len), feature: text(request.tag, request.tag_len),
            callback, events: (!request.events.is_null()).then(|| std::slice::from_raw_parts(request.events, request.events_len)),
            notify_now: request.notify_now });
        match result { Ok(()) => complete(output, StatusRef::OK),
            Err(error) => complete(output, StatusRef::borrow(&failure(error))) }
    }
    unsafe extern "C" fn carrier(pointer: *mut c_void, add: bool, slot: i32, callback: *mut c_void,
        package: *const u8, package_len: usize, complete: Complete, output: *mut c_void) {
        AIBinder_incStrong(callback.cast());
        let callback = binder::unstable_api::new_spibinder(callback.cast()).expect("original non-null wrapper");
        let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, package_len));
        let owner = &*pointer.cast::<Arc<NativeTelephonyRegistryPermissionPolicyOwner>>();
        let result = if add { owner.add_carrier(slot, callback, package.to_owned(), None) }
            else { owner.remove_carrier(&callback, package) };
        match result { Ok(()) => complete(output, StatusRef::OK),
            Err(error) => complete(output, StatusRef::borrow(&failure(error))) }
    }
    unsafe extern "C" fn subscriptions(pointer: *mut c_void, request: *const SubscriptionChange,
        complete: Complete, output: *mut c_void) {
        let request = &*request;
        if !request.callback.is_null() { AIBinder_incStrong(request.callback.cast()); }
        let callback = binder::unstable_api::new_spibinder(request.callback.cast());
        let text = |pointer: *const u8, length: usize| (!pointer.is_null()).then(||
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(pointer, length)));
        let owner = &*pointer.cast::<Arc<NativeTelephonyRegistryPermissionPolicyOwner>>();
        let result = if request.add {
            owner.add_subscriptions_listener(text(request.package, request.package_len),
                text(request.tag, request.tag_len), callback)
        } else { owner.remove_subscriptions_listener(callback) };
        match result { Ok(()) => complete(output, StatusRef::OK),
            Err(error) => complete(output, StatusRef::borrow(&failure(error))) }
    }
    unsafe extern "C" fn display_info(pointer: *mut c_void, phone: i32, sub_id: i32,
        info: *const DisplayInfo, complete: Complete, output: *mut c_void) {
        let owner = &*pointer.cast::<Arc<NativeTelephonyRegistryPermissionPolicyOwner>>();
        let result = owner.notify_display_info_changed(phone, sub_id, *info);
        match result { Ok(()) => complete(output, StatusRef::OK),
            Err(error) => complete(output, StatusRef::borrow(&failure(error))) }
    }
    static TABLE: LocalRegistry = LocalRegistry { listen, carrier, subscriptions, display_info };
    assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
        Box::into_raw(Box::new(owner)).cast(), (&TABLE as *const LocalRegistry).cast(), release) });
    binder
}
