// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native UsbPort and reference-product UsbDeviceManager owners.
//!
//! This retains the original `UsbPortAidl` authority plus the AIDL Gadget/UEvent/android.fg state
//! path that produces the complete sticky USB_STATE broadcast consumed by BatteryStats. USB host,
//! accessory, permission UI and notification branches remain outside this reached product path.

#![allow(missing_docs)]

mod device_manager;
mod gadget_bridge;

pub use device_manager::NativeUsbDeviceManager;

use android_hardware_usb::aidl::android::hardware::usb::IUsb::IUsb;
use android_hardware_usb::aidl::android::hardware::usb::IUsbCallback::{
    BnUsbCallback, IUsbCallback,
};
use android_hardware_usb::aidl::android::hardware::usb::PortDataRole::PortDataRole;
use android_hardware_usb::aidl::android::hardware::usb::PortRole::PortRole;
use android_hardware_usb::aidl::android::hardware::usb::PortStatus::PortStatus;
use android_hardware_usb::aidl::android::hardware::usb::Status::Status;
use binder::{BinderFeatures, DeathRecipient, IBinder, Interface, SpIBinder, Strong};
use native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const USB_AIDL_SERVICE: &str = "android.hardware.usb.IUsb/default";
const USB_HAL_V2_0: i32 = 20;
const USB_HAL_V1_3: i32 = 13;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn binder_error(message: impl Into<String>) -> binder::Status {
    binder::Status::new_service_specific_error_str(1, Some(message.into()))
}

#[derive(Clone)]
struct PortSnapshot {
    name: String,
    host_connected: bool,
}

enum Event {
    Ports(Vec<PortSnapshot>),
}

struct Connection {
    proxy: Strong<dyn IUsb>,
    binder: SpIBinder,
    death: DeathRecipient,
}

#[derive(Default)]
struct State {
    system_ready: bool,
    connecting: bool,
    reconnect_pending: bool,
    transaction_id: i64,
    connection: Option<Connection>,
    ports: Vec<PortSnapshot>,
}

struct Inner {
    state: Mutex<State>,
    callback: Mutex<Option<Strong<dyn IUsbCallback>>>,
    handler: TypedHandler<Event>,
    device_listener: Mutex<Option<Weak<dyn UsbPortHostStateListener>>>,
}

trait UsbPortHostStateListener: Send + Sync {
    fn host_state_changed(&self, host_connected: bool);
}

struct Dispatcher {
    inner: Weak<Inner>,
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        match event {
            Event::Ports(ports) => {
                let host_connected = ports.iter().any(|port| port.host_connected);
                lock(&inner.state).ports = ports;
                if let Some(listener) = lock(&inner.device_listener)
                    .as_ref()
                    .and_then(Weak::upgrade)
                {
                    listener.host_state_changed(host_connected);
                }
            }
        }
    }
}

struct HalCallback {
    inner: Weak<Inner>,
}

impl Interface for HalCallback {}

impl HalCallback {
    fn unsupported(&self, callback: &str) -> binder::Result<()> {
        Err(binder_error(format!(
            "USB HAL callback {callback} is outside the matched port-query path"
        )))
    }
}

impl IUsbCallback for HalCallback {
    fn notifyPortStatusChange(&self, current: &[PortStatus], result: Status) -> binder::Result<()> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        if result != Status::SUCCESS {
            log::error!("USB AIDL port status enquiry failed: {result:?}");
            return Ok(());
        }
        // UsbPortAidl deliberately ignores constructor-time callbacks until UsbService receives
        // PHASE_ACTIVITY_MANAGER_READY. DPMS phase 480 therefore observes the initial empty map.
        if !lock(&inner.state).system_ready {
            return Ok(());
        }
        let ports = current
            .iter()
            .map(|port| PortSnapshot {
                name: port.portName.clone(),
                host_connected: port.currentDataRole == PortDataRole::HOST,
            })
            .collect();
        inner
            .handler
            .send(Event::Ports(ports), MessageOptions::default())
            .map_err(|error| {
                binder_error(format!("USB android.fg Handler rejected ports: {error}"))
            })
    }

    fn notifyRoleSwitchStatus(
        &self,
        _port_name: &str,
        _new_role: &PortRole,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyRoleSwitchStatus")
    }

    fn notifyEnableUsbDataStatus(
        &self,
        _port_name: &str,
        _enable: bool,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyEnableUsbDataStatus")
    }

    fn notifyEnableUsbDataWhileDockedStatus(
        &self,
        _port_name: &str,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyEnableUsbDataWhileDockedStatus")
    }

    fn notifyContaminantEnabledStatus(
        &self,
        _port_name: &str,
        _enable: bool,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyContaminantEnabledStatus")
    }

    fn notifyQueryPortStatus(
        &self,
        _port_name: &str,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        // This completion accompanies the one query issued by this slice. Port state itself is
        // delivered only by notifyPortStatusChange, exactly as in UsbPortAidl.
        Ok(())
    }

    fn notifyLimitPowerTransferStatus(
        &self,
        _port_name: &str,
        _limit: bool,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyLimitPowerTransferStatus")
    }

    fn notifyResetUsbPortStatus(
        &self,
        _port_name: &str,
        _result: Status,
        _transaction_id: i64,
    ) -> binder::Result<()> {
        self.unsupported("notifyResetUsbPortStatus")
    }
}

pub struct NativeUsbPortCurrentPathOwner {
    inner: Arc<Inner>,
}

impl NativeUsbPortCurrentPathOwner {
    pub fn new(fg_handler: &Handler) -> Arc<Self> {
        let inner = Arc::new_cyclic(|weak| Inner {
            state: Mutex::new(State::default()),
            callback: Mutex::new(None),
            device_listener: Mutex::new(None),
            handler: fg_handler
                .create_handler(false, false)
                .typed(Arc::new(Dispatcher {
                    inner: weak.clone(),
                })),
        });
        let callback = BnUsbCallback::new_binder(
            HalCallback {
                inner: Arc::downgrade(&inner),
            },
            BinderFeatures::default(),
        );
        *lock(&inner.callback) = Some(callback);
        Arc::new(Self { inner })
    }

    pub fn attach_device_manager(
        &self,
        device: &Arc<NativeUsbDeviceManager>,
    ) -> Result<(), String> {
        let listener: Arc<dyn UsbPortHostStateListener> = device.clone();
        let mut slot = lock(&self.inner.device_listener);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err(
                "USB DeviceManager was attached to UsbPortManager more than once".to_owned(),
            );
        }
        *slot = Some(Arc::downgrade(&listener));
        Ok(())
    }

    /// Original UsbPortAidl constructor connection. This is intended for the existing
    /// SystemServerInitThreadPool task used by UsbService.Lifecycle.onStart.
    pub fn connect(self: &Arc<Self>) -> Result<(), String> {
        loop {
            {
                let mut state = lock(&self.inner.state);
                if state.connection.is_some() || state.connecting {
                    return Ok(());
                }
                state.connecting = true;
            }

            let result = self.connect_once();
            let (retry_after_connect_death, stale_connection) = {
                let mut state = lock(&self.inner.state);
                state.connecting = false;
                let retry = std::mem::take(&mut state.reconnect_pending);
                let stale_connection = retry.then(|| state.connection.take()).flatten();
                (retry, stale_connection)
            };
            if let Some(connection) = stale_connection {
                unlink_connection(connection);
            }
            if retry_after_connect_death {
                if let Err(error) = result {
                    log::error!("USB AIDL connection failed while its Binder died: {error}");
                }
                continue;
            }
            return result;
        }
    }

    fn connect_once(self: &Arc<Self>) -> Result<(), String> {
        let declared = match binder::is_declared(USB_AIDL_SERVICE) {
            Ok(declared) => declared,
            Err(error) => {
                log::error!("checking declared USB AIDL service failed: {error}");
                return Ok(());
            }
        };
        if !declared {
            log::info!("USB AIDL service is not declared; UsbPort manager remains unavailable");
            return Ok(());
        }
        let proxy = match binder::wait_for_interface::<dyn IUsb>(USB_AIDL_SERVICE) {
            Ok(proxy) => proxy,
            Err(error) => {
                log::error!("waiting for USB AIDL service failed: {error}");
                return Ok(());
            }
        };
        let callback = lock(&self.inner.callback)
            .clone()
            .ok_or_else(|| "USB HAL callback was not retained".to_owned())?;
        let weak = Arc::downgrade(self);
        let mut death = DeathRecipient::new(move || {
            if let Some(owner) = weak.upgrade() {
                owner.service_died();
            }
        });
        let mut binder = proxy.as_binder();
        let link_error = binder
            .link_to_death(&mut death)
            .err()
            .map(|error| format!("linking USB HAL death failed: {error}"));
        // `UsbPortAidl.connectToProxy` assigns mProxy immediately after lookup and retains it if
        // callback registration or the initial query throws. Publish the same owner connection
        // before those calls; their RemoteException-equivalent failures are logged, not promoted
        // into a fatal SystemService start error.
        lock(&self.inner.state).connection = Some(Connection {
            proxy: proxy.clone(),
            binder,
            death,
        });
        if let Some(error) = link_error {
            log::error!("{error}");
            return Ok(());
        }
        if let Err(error) = proxy.setCallback(&callback) {
            log::error!("registering USB HAL callback failed: {error}");
            return Ok(());
        }
        let transaction_id = {
            let mut state = lock(&self.inner.state);
            state.transaction_id = state.transaction_id.saturating_add(1);
            state.transaction_id
        };
        if let Err(error) = proxy.queryPortStatus(transaction_id) {
            log::error!("querying constructor USB port status failed: {error}");
        }
        Ok(())
    }

    fn service_died(self: &Arc<Self>) {
        let (old, reconnect_now) = {
            let mut state = lock(&self.inner.state);
            let old = state.connection.take();
            if state.connecting {
                state.reconnect_pending = true;
                (old, false)
            } else {
                (old, true)
            }
        };
        if let Some(connection) = old {
            unlink_connection(connection);
        }
        log::error!("USB AIDL HAL service died; reconnecting through UsbPort owner");
        if reconnect_now {
            if let Err(error) = self.connect() {
                log::error!("USB AIDL HAL reconnect failed: {error}");
            }
        }
    }

    /// UsbService phase 550: make subsequent callbacks visible and issue the second port query.
    pub fn system_ready(&self) -> Result<(), String> {
        let (proxy, transaction_id) = {
            let mut state = lock(&self.inner.state);
            if state.system_ready {
                return Err("USB port owner became system-ready more than once".to_owned());
            }
            state.system_ready = true;
            let Some(connection) = &state.connection else {
                return Ok(());
            };
            let proxy = connection.proxy.clone();
            state.transaction_id = state.transaction_id.saturating_add(1);
            (proxy, state.transaction_id)
        };
        if let Err(error) = proxy.queryPortStatus(transaction_id) {
            // UsbPortManager.systemReady catches this RemoteException and continues the phase.
            log::error!("querying system-ready USB port status failed: {error}");
        }
        Ok(())
    }

    /// Exact DPMS phase-480 branch for the sealed user0/no-owner state. A missing HAL makes
    /// `canUsbDataSignalingBeDisabled` false. A present V2 HAL and the pre-ready empty port map
    /// make `enableUsbDataSignal(true)` succeed without issuing an enableUsbData transaction.
    pub fn apply_enabled_for_matched_path(&self) -> Result<(), String> {
        let state = lock(&self.inner.state);
        let hal_version = if state.connection.is_some() {
            USB_HAL_V2_0
        } else {
            -1
        };
        if hal_version < USB_HAL_V1_3 {
            return Ok(());
        }
        if !state.ports.is_empty() {
            return Err(format!(
                "DPMS USB boot path expected no ports before phase 550, observed {:?}",
                state
                    .ports
                    .iter()
                    .map(|port| port.name.as_str())
                    .collect::<Vec<_>>()
            ));
        }
        Ok(())
    }
}

impl Drop for NativeUsbPortCurrentPathOwner {
    fn drop(&mut self) {
        if let Some(connection) = lock(&self.inner.state).connection.take() {
            unlink_connection(connection);
        }
    }
}

fn unlink_connection(mut connection: Connection) {
    let _ = connection.binder.unlink_to_death(&mut connection.death);
}
