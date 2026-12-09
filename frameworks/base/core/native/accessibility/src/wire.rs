// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityManager's original Binder descriptor, transactions and callbacks.
use binder::binder_impl::{Binder, BorrowedParcel, IBinderInternal, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;

#[cfg(native_framework_libcore)]
const DESCRIPTOR: &[u16] = crate::native_view::declaration_name!("android.view.accessibility.IAccessibilityManager");

#[cfg(native_framework_libcore)]
#[derive(Clone, PartialEq, Eq)]
pub struct WindowAttributes {
    pub title: Option<Vec<u16>>,
    pub locales: crate::native_locale_list_client::LocaleList,
}

#[cfg(native_framework_libcore)]
impl WindowAttributes {
    pub fn read_from_parcel(data: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let title = crate::native_text_utils::parcel::read_char_sequence(data)?
            .map(|text| text.text().to_utf16()).transpose()?;
        let locales = crate::native_locale_list::parcel::read_typed(Some(data))?
            .unwrap_or_else(crate::native_locale_list_client::LocaleList::empty);
        Ok(Self { title, locales })
    }
}

#[cfg(native_framework_libcore)]
pub(super) fn add_interaction_connection(service: &SpIBinder, window: &SpIBinder,
    leash: &SpIBinder, connection: &SpIBinder, package: Option<&[u16]>, user: i32,
) -> binder::Result<i32> {
    let reply = native_binder_death::proxy::transact_with_descriptor_typed(
        service, DESCRIPTOR, FIRST_CALL_TRANSACTION + 6, 0, true, |mut data| {
            data.write(window)?;
            data.write(leash)?;
            data.write(connection)?;
            native_binder_death::proxy::write_string16(&mut data, package)?;
            data.write(&user).map_err(Status::from)
        })?;
    let mut reply = reply.parcel.expect("synchronous AccessibilityManager reply");
    let data = reply.borrowed();
    crate::native_parcel_owner::read_original_sync_exception(&data)?;
    data.read().map_err(Status::from)
}

#[cfg(native_framework_libcore)]
pub(super) fn remove_interaction_connection(service: &SpIBinder, window: &SpIBinder)
    -> binder::Result<()> {
    let reply = native_binder_death::proxy::transact_with_descriptor_typed(
        service, DESCRIPTOR, FIRST_CALL_TRANSACTION + 7, 0, true, |mut data| {
            data.write(window).map_err(Status::from)
        })?;
    let mut reply = reply.parcel.expect("synchronous AccessibilityManager reply");
    crate::native_parcel_owner::read_original_sync_exception(&reply.borrowed())
}

#[cfg(native_framework_libcore)]
pub(super) fn enabled_service_matches(service: &SpIBinder, user: i32, target: &[u16])
    -> binder::Result<bool> {
    const FEEDBACK_ALL_MASK: i32 = -1;
    let reply = native_binder_death::proxy::transact_with_descriptor_typed(
        service, DESCRIPTOR, FIRST_CALL_TRANSACTION + 5, 0, true, |mut data| {
            data.write(&FEEDBACK_ALL_MASK)?;
            data.write(&user).map_err(Status::from)
        })?;
    let mut reply = reply.parcel.expect("synchronous AccessibilityManager reply");
    let data = reply.borrowed();
    crate::native_parcel_owner::read_original_sync_exception(&data)?;
    super::service_info::contains_service_id(&data, target)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
}

#[cfg(native_framework_libcore)]
pub(super) fn set_window_attributes(service: &SpIBinder, display: i32, window: i32, user: i32,
    attributes: &WindowAttributes,
) -> binder::Result<()> {
    use native_binder_failure_sdk::{callback_failure_to_status, status_to_callback_failure, transact_with_descriptor};
    transact_with_descriptor(service, DESCRIPTOR, FIRST_CALL_TRANSACTION + 30, FLAG_ONEWAY, false,
        |mut data| {
            for value in [display, window, user, 1] {
                data.write(&value).map_err(|status| status_to_callback_failure(status.into()))?;
            }
            let title = attributes.title.clone().map(crate::native_spannable::PlainText::from_owned);
            crate::native_text_utils::parcel::write_char_sequence(title.as_ref(), &mut data, 0)?;
            crate::native_locale_list::parcel::write_typed(Some(&attributes.locales), Some(&mut data), 0)
        }).map(|_| ()).map_err(|error| callback_failure_to_status(error.failure))
}

#[derive(Clone, Copy)]
pub enum Event { State(i32), Services(i64), Relevant(i32), Focus(i32, i32) }
pub trait Client: Interface { fn event(&self, event: Event) -> binder::Result<()>; }
declare_binder_interface! {
    Client["android.view.accessibility.IAccessibilityManagerClient"] {
        native: BnClient(client_transact), proxy: BpClient {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_client,
    }
}
impl Client for Binder<BnClient> {
    fn event(&self, event: Event) -> binder::Result<()> { self.0.event(event) }
}
impl Client for BpClient {
    fn event(&self, event: Event) -> binder::Result<()> {
        let offset = match event { Event::State(_) => 0, Event::Services(_) => 1,
            Event::Relevant(_) => 2, Event::Focus(_, _) => 3 };
        self.binder.transact(FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, |mut data| {
            match event {
                Event::State(value) | Event::Relevant(value) => data.write(&value),
                Event::Services(value) => data.write(&value),
                Event::Focus(width, color) => { data.write(&width)?; data.write(&color) }
            }
        })?;
        Ok(())
    }
}
fn client_transact(service: &dyn Client, code: TransactionCode, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use native_binder_death::proxy::{read_int, read_long};
    let Some(entry) = client_endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let event = match code.checked_sub(FIRST_CALL_TRANSACTION) {
            Some(0) => Event::State(read_int(data)), Some(1) => Event::Services(read_long(data)),
            Some(2) => Event::Relevant(read_int(data)),
            Some(3) => Event::Focus(read_int(data), read_int(data)),
            _ => unreachable!("selected IAccessibilityManagerClient transaction"),
        };
        crate::native_parcel_owner::enforce_no_data_avail(data)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        service.event(event)
    })();
    if let Err(error) = result {
        let checked_remote = native_binder_death::is_remote_aidl_exception_status(&error);
        let failure = native_binder_failure_sdk::status_to_callback_failure(error);
        // Retain the original opaque carrier even when no Throwable readout is available.
        // Only the actual shared ingress mode selects Binder's one-way catch boundary.
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, checked_remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        return recover_client_failure(&mut dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}

fn client_endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("setState", "AIDL::java::IAccessibilityManagerClient::setState::server"),
        1 => ("notifyServicesStateChanged",
            "AIDL::java::IAccessibilityManagerClient::notifyServicesStateChanged::server"),
        2 => ("setRelevantEventTypes",
            "AIDL::java::IAccessibilityManagerClient::setRelevantEventTypes::server"),
        3 => ("setFocusAppearance", "AIDL::java::IAccessibilityManagerClient::setFocusAppearance::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.view.accessibility.AccessibilityManager$1",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn configure_client(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        client_endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
#[cfg(target_os = "android")]
fn recover_client_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
            dispatch.platform_session(), failure)
    } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        // The same ingress owner retains the failure through its NDK finally.
        // Do not run trace/observer completion here on this escaped path.
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_client_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply);
    Ok(())
}

pub trait Service: Interface {
    #[cfg(native_framework_libcore)]
    fn send_event(&self, event: Option<&super::event::AccessibilityEvent>, user: i32) -> binder::Result<()>;
    fn add_client(&self, client: SpIBinder, user: i32) -> binder::Result<i64>;
    fn remove_client(&self, client: &SpIBinder, user: i32) -> binder::Result<bool>;
    fn timeout(&self) -> binder::Result<i64>;
    fn focus_width(&self) -> binder::Result<i32>;
    fn focus_color(&self) -> binder::Result<i32>;
}
declare_binder_interface! {
    Service["android.view.accessibility.IAccessibilityManager"] {
        native: BnService(service_transact), proxy: BpService,
    }
}
impl Service for Binder<BnService> {
    #[cfg(native_framework_libcore)]
    fn send_event(&self, event: Option<&super::event::AccessibilityEvent>, user: i32) -> binder::Result<()> {
        self.0.send_event(event, user)
    }
    fn add_client(&self, client: SpIBinder, user: i32) -> binder::Result<i64> { self.0.add_client(client, user) }
    fn remove_client(&self, client: &SpIBinder, user: i32) -> binder::Result<bool> { self.0.remove_client(client, user) }
    fn timeout(&self) -> binder::Result<i64> { self.0.timeout() }
    fn focus_width(&self) -> binder::Result<i32> { self.0.focus_width() }
    fn focus_color(&self) -> binder::Result<i32> { self.0.focus_color() }
}
impl Service for BpService {
    #[cfg(native_framework_libcore)]
    fn send_event(&self, event: Option<&super::event::AccessibilityEvent>, user: i32) -> binder::Result<()> {
        let mut parcel_error = None;
        let result = self.binder.transact(FIRST_CALL_TRANSACTION + 1, FLAG_ONEWAY, |mut parcel| {
            parcel.write(&i32::from(event.is_some()))?;
            if let Some(event) = event {
                if let Err(error) = event.write_to_parcel(&mut parcel, 0) {
                    parcel_error = Some(error);
                    return Err(StatusCode::FAILED_TRANSACTION);
                }
            }
            parcel.write(&user)
        });
        if let Some(error) = parcel_error {
            return Err(native_binder_failure_sdk::callback_failure_to_status(error));
        }
        result?;
        Ok(())
    }
    fn add_client(&self, client: SpIBinder, user: i32) -> binder::Result<i64> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 2, 0, |mut data| {
            data.write(&client)?; data.write(&user)
        })?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(reply.read()?) } else { Err(status) }
    }
    fn remove_client(&self, client: &SpIBinder, user: i32) -> binder::Result<bool> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 3, 0, |mut data| {
            data.write(client)?;
            data.write(&user)
        })?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(reply.read::<i32>()? != 0) } else { Err(status) }
    }
    fn timeout(&self) -> binder::Result<i64> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 18, 0, |_| Ok(()))?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(reply.read()?) } else { Err(status) }
    }
    fn focus_width(&self) -> binder::Result<i32> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 24, 0, |_| Ok(()))?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(reply.read()?) } else { Err(status) }
    }
    fn focus_color(&self) -> binder::Result<i32> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 25, 0, |_| Ok(()))?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(reply.read()?) } else { Err(status) }
    }
}
fn service_transact(service: &dyn Service, code: TransactionCode, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let result = match code.checked_sub(FIRST_CALL_TRANSACTION) {
        #[cfg(native_framework_libcore)]
        Some(1) => {
            let event = if data.read::<i32>()? == 0 { None } else {
                Some(super::event::AccessibilityEvent::read_from_parcel(data)
                    .map_err(|_| StatusCode::BAD_VALUE)?)
            };
            let user = data.read()?;
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            return service.send_event(event.as_ref(), user).map_err(|error| {
                let status = error.transaction_error();
                if status == StatusCode::OK { StatusCode::UNKNOWN_TRANSACTION } else { status }
            });
        }
        Some(2) => {
            let client = data.read()?; let user = data.read()?;
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            service.add_client(client, user)
        }
        Some(3) => {
            let client = data.read()?;
            let user = data.read()?;
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            match service.remove_client(&client, user) {
                Ok(removed) => {
                    reply.write(&Status::ok())?;
                    return reply.write(&i32::from(removed));
                }
                Err(error) => return reply.write(&error),
            }
        }
        Some(offset @ (18 | 24 | 25)) => {
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            match offset { 18 => service.timeout(), 24 => service.focus_width().map(i64::from),
                _ => service.focus_color().map(i64::from) }
        }
        _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
    };
    match result {
        Err(error) => reply.write(&error),
        Ok(value) => {
            reply.write(&Status::ok())?;
            if code == FIRST_CALL_TRANSACTION + 24 || code == FIRST_CALL_TRANSACTION + 25 {
                reply.write(&(value as i32))
            } else { reply.write(&value) }
        }
    }
}
