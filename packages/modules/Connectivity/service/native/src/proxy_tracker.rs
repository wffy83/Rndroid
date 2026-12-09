// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProxyTracker's constructor-side PacProxyManager registration. ProxyInfo changes and
//! Settings.Global loadGlobalProxy belong to later original calls, not this constructor.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::{Context as NativeApplicationContext, PacProxyManager as NativeContextPacProxyManager};
use native_settings_int_sdk::NativeSettingsIntClient;
use native_handler_runtime::{CallbackFailure, Handler};
use native_pac_proxy_manager_client::PacProxyInstalledListener;
use std::io;

/// Original ProxyTracker retains the Context, connectivity Handler, Pac manager and the
/// listener whose Binder identity is registered in PacProxyService's RemoteCallbackList.
pub struct ProxyTracker {
    _context: NativeApplicationContext,
    _handler: Handler,
    _pac_manager: NativeContextPacProxyManager,
    _listener: PacProxyInstalledListener,
}

impl ProxyTracker {
    /// Reads the same Global settings as `loadGlobalProxy`.  The empty initial state needs no
    /// ProxyInfo or PAC operation; a configured proxy cannot be acknowledged without those
    /// original value/broadcast consumers.
    pub fn load_global_proxy(&self, settings: &NativeSettingsIntClient)
        -> Result<(), CallbackFailure> {
        let deprecated = settings.global_string("http_proxy")?;
        if let Some(value) = deprecated.as_deref().filter(|value| !value.is_empty()) {
            // Java String.split(":") drops every trailing empty field. An all-colon
            // value has zero parts; "host:" retains only host and selects port 8080.
            let mut parts: Vec<&str> = value.split(':').collect();
            while parts.last() == Some(&"") { parts.pop(); }
            if !parts.is_empty() && (parts.len() == 1 ||
                native_decimal_parse::i32_from_utf16(
                    &parts[1].to_utf16_vec()).is_some()) {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "ProxyTracker configured deprecated HTTP proxy requires ProxyInfo/broadcast")));
            }
        }
        let host = settings.global_string("global_http_proxy_host")?;
        let _port = settings.global("global_http_proxy_port", 0)?;
        let _exclusions = settings.global_string("global_http_proxy_exclusion_list")?;
        let pac = settings.global_string("global_proxy_pac_url")?;
        if host.as_deref().map_or(false, |value| !value.is_empty())
            || pac.as_deref().map_or(false, |value| !value.is_empty()) {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "ProxyTracker configured global proxy requires ProxyInfo/PAC callback")));
        }
        Ok(())
    }

    /// `mPacProxyManager.addPacProxyInstalledListener(mHandler::post, listener)` is synchronous.
    /// `pac_manager` must be the result of this same Context's getSystemService call, not a new
    /// service-local listener table. A Binder/permission failure leaves no ProxyTracker field.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
        pac_manager: NativeContextPacProxyManager,
        pac_changed_event: i32,
    ) -> Result<Self, CallbackFailure> {
        let listener = PacProxyInstalledListener::new(handler.clone(), pac_changed_event);
        pac_manager.add_pac_proxy_installed_listener(&listener)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Self {
            _context: context,
            _handler: handler,
            _pac_manager: pac_manager,
            _listener: listener,
        })
    }
}
