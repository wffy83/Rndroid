// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IStatusBar interface projection for platform Rust owners. AIDL owns
//! transaction IDs, field ordering and method metadata; Framework owns Binder
//! dispatch, while the actual SystemUI receiver owns all UI state.
#![allow(non_snake_case)] // Names are the original generated Java AIDL facet.
use binder::binder_impl::{Binder, BorrowedParcel, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::binder_wire::status_bar as wire;
use crate::native_status_bar_icon::{StatusBarIconReference,
    arrays::{AppearanceRegions, Letterboxes}};

declare_binder_interface! {
    IStatusBar[wire::DESCRIPTOR] {
        native: BnStatusBar(on_transact), proxy: BpStatusBar {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}

// These are interface projections, not a second transaction implementation.
// Both remote and local dispatch use the selected methods of the original AST.
macro_rules! forward {
    ($(fn $name:ident($($argument:ident: $kind:ty),*) => ($($borrow:expr),*);)*) => {
        /// Original interface and same typed local Binder, with no separate UI state.
        pub trait IStatusBar: Interface {
            $(/// Original selected AIDL method.
              fn $name(&self, $($argument: $kind),*) -> Result<(), CallbackFailure>;)*
        }
        impl IStatusBar for Binder<BnStatusBar> {
            $(fn $name(&self, $($argument: $kind),*) -> Result<(), CallbackFailure> {
                self.0.$name($($argument),*)
            })*
        }
        impl IStatusBar for BpStatusBar {
            $(fn $name(&self, $($argument: $kind),*) -> Result<(), CallbackFailure> {
                wire::proxy::$name(&self.binder, $($borrow),*)
                    .map_err(|failure| failure.failure)
            })*
        }
        struct Receiver<'a>(&'a dyn IStatusBar);
        impl wire::IStatusBar for Receiver<'_> {
            $(fn $name(&self, $($argument: $kind),*) -> Result<(), CallbackFailure> {
                self.0.$name($($argument),*)
            })*
        }
    };
}
forward! {
    fn setIcon(slot: Option<Vec<u16>>, icon: Option<StatusBarIconReference>)
        => (slot.as_deref(), icon.as_ref());
    fn removeIcon(slot: Option<Vec<u16>>) => (slot.as_deref());
    fn disable(displayId: i32, state1: i32, state2: i32) => (displayId, state1, state2);
    fn setImeWindowStatus(displayId: i32, token: Option<SpIBinder>, vis: i32,
        backDisposition: i32, showImeSwitcher: bool)
        => (displayId, token.as_ref(), vis, backDisposition, showImeSwitcher);
    fn setWindowState(display: i32, window: i32, state: i32) => (display, window, state);
    fn appTransitionPending(display: i32) => (display);
    fn appTransitionCancelled(display: i32) => (display);
    fn appTransitionStarting(display: i32, startTime: i64, duration: i64)
        => (display, startTime, duration);
    fn appTransitionFinished(display: i32) => (display);
    fn setTopAppHidesStatusBar(hides: bool) => (hides);
    fn onProposedRotationChanged(rotation: i32, valid: bool) => (rotation, valid);
    fn onSystemBarAttributesChanged(displayId: i32, appearance: i32,
        appearanceRegions: Option<AppearanceRegions>, navbarColorManagedByIme: bool,
        behavior: i32, requestedVisibleTypes: i32, packageName: Option<Vec<u16>>,
        letterboxDetails: Option<Letterboxes>)
        => (displayId, appearance, appearanceRegions.as_ref(), navbarColorManagedByIme,
            behavior, requestedVisibleTypes, packageName.as_deref(), letterboxDetails.as_ref());
    fn abortTransient(display: i32, types: i32) => (display, types);
    fn setBiometicContextListener(listener: Option<SpIBinder>) => (listener.as_ref());
    fn setUdfpsRefreshRateCallback(callback: Option<SpIBinder>) => (callback.as_ref());
    fn showGlobalActionsMenu() => ();
    fn showRecentApps(triggeredFromAltTab: bool) => (triggeredFromAltTab);
    fn hideRecentApps(triggeredFromAltTab: bool, triggeredFromHomeKey: bool)
        => (triggeredFromAltTab, triggeredFromHomeKey);
    fn toggleRecentApps() => ();
    fn preloadRecentApps() => ();
    fn cancelPreloadRecentApps() => ();
}

/// Same Java Stub.asInterface semantics: retain a genuine local interface,
/// otherwise create its proxy without imposing NDK Binder-class association.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IStatusBar>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IStatusBar>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpStatusBar::from_binder(binder)?)))
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method = wire::methods().into_iter().find(|method| method.code == code)?;
    // SAFETY: this original AIDL module emits pointers to static UTF-8 string
    // literals. The returned metadata contains no borrowed or allocated strings.
    let (name, trace) = unsafe {
        (std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.name.data, method.name.length)),
         std::str::from_utf8_unchecked(std::slice::from_raw_parts(method.trace.data, method.trace.length)))
    };
    Some(Endpoint { binder_class: "com.android.internal.statusbar.IStatusBar$Stub",
        method_name: name, transaction_code: code as i32, trace_name: Some(trace) })
}

fn on_transact(service: &dyn IStatusBar, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    match wire::on_transact(&Receiver(service), code, data, reply) {
        Ok(true) => { dispatch.finish(data, reply); Ok(()) },
        Ok(false) => Err(StatusCode::UNKNOWN_TRANSACTION),
        Err(original) => crate::native_statusbar_interfaces::recover(&mut dispatch, original, data, reply),
    }
}

// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
