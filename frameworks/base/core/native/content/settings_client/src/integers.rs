// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' original scalar reads/writes over the retained resolver and provider holders.
//! This is a stateless C facade, not a new holder, cache or settings authority.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

#[derive(Clone)]
pub struct NativeSettingsIntClient(native_settings_int_sdk::NativeSettingsIntClient);
impl std::ops::Deref for NativeSettingsIntClient {
    type Target = native_settings_int_sdk::NativeSettingsIntClient;
    fn deref(&self) -> &Self::Target { &self.0 }
}

/// ZenModeHelper.SettingsObserver's fixed Global setting over the original Settings reader.
/// The NMS owner supplies its original Context resolver, ContentService and Handler-backed
/// observer at the original `observe()` call. No observer or resolver is copied into Settings.
#[derive(Clone)]
pub struct NativeZenSettingsObserverClient {
    settings: NativeSettingsIntClient,
}

/// NotificationMessagingUtil's fixed Secure setting on this Context's retained Settings owner.
/// The utility owns its per-user SparseArray and main-Looper ContentObserver; this view owns
/// neither an observer nor a second resolver/provider holder.
#[derive(Clone)]
pub struct NativeMessagingSettingsObserverClient {
    settings: NativeSettingsIntClient,
}

impl NativeMessagingSettingsObserverClient {
    /// `Settings.Secure.getUriFor(Settings.Secure.SMS_DEFAULT_APPLICATION)`.
    pub fn sms_default_application_uri(&self) -> Result<ContentUri, ContentError> {
        ContentUri::parse("content://settings/secure/sms_default_application")
    }

    /// `ContentResolver.registerContentObserver(uri, false, observer)` on the original Context
    /// resolver. The caller supplies and retains its already constructed main-Looper observer;
    /// the resolver's default user and caller target SDK preserve the original overload.
    /// No automatic unregister happens when this lightweight view is dropped.
    pub fn register(
        &self,
        resolver: &NativeContentResolver,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        default_user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError> {
        resolver.register_retained_content_observer(
            service,
            &self.sms_default_application_uri()?,
            false,
            observer,
            default_user_id,
            target_sdk,
        )
    }

    /// Read at the utility's cache miss or a matching URI callback, using the callback's userId
    /// unchanged. `None` is retained so that a null SparseArray entry still triggers a later read.
    pub fn sms_default_application_for_user(&self, user_id: i32)
        -> Result<Option<String>, CallbackFailure> {
        self.settings.secure_string_for_user(SECURE_SMS_DEFAULT_APPLICATION, user_id)
    }
}

impl NativeZenSettingsObserverClient {
    /// `Settings.Global.getUriFor(Settings.Global.ZEN_MODE)` is a static URI operation.
    pub fn zen_mode_uri(&self) -> Result<ContentUri, ContentError> {
        ContentUri::parse("content://settings/global/zen_mode")
    }

    /// `ContentResolver.registerContentObserver(uri, false, this)` on the original Context
    /// resolver. The caller retains the same observer object even if ContentService ignores or
    /// fails registration; dropping this view must not silently unregister it.
    pub fn register(
        &self,
        resolver: &NativeContentResolver,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        default_user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError> {
        resolver.register_retained_content_observer(
            service,
            &self.zen_mode_uri()?,
            false,
            observer,
            default_user_id,
            target_sdk,
        )
    }

    /// Explicit original ContentResolver unregister, only if the Zen owner actually releases
    /// its retained SettingsObserver. There is intentionally no RAII auto-unregister.
    pub fn unregister(
        &self,
        resolver: &NativeContentResolver,
        service: &Arc<dyn ContentObserverServiceEndpoint>,
        observer: &Arc<dyn ContentObserverTransport>,
    ) -> Result<(), ContentError> {
        resolver.unregister_retained_content_observer(service, observer)
    }

    /// `getZenModeSetting()` at a matching onChange URI, not at observe's `update(null)`.
    pub fn zen_mode_setting(&self) -> Result<i32, CallbackFailure> {
        self.settings.global("zen_mode", 0)
    }

    /// `setZenModeSetting(mZenMode)` only after the owner compares a changed value.
    pub fn put_zen_mode_setting(&self, value: i32) -> Result<bool, CallbackFailure> {
        self.settings.global_put_int("zen_mode", value)
    }
}

impl NativeSettingsIntClient {
    /// Wraps the caller's actual ContentResolver for the original Settings static
    /// reads. Table holders remain in the shared NameValueCache; no Context,
    /// attribution or user substitution occurs at this language-only constructor.
    pub fn from_resolver(resolver: NativeContentResolver) -> Self {
        Self::new(Arc::new(NativeSystemServerSettingsClient { resolver }))
    }

    /// PermissionPolicy's Settings.Secure.getIntForUser without a default.
    /// Missing and invalid text follow the original SettingNotFoundException branch.
    pub fn permission_policy_setup_complete(&self, user: i32) -> Result<Option<bool>, CallbackFailure> {
        let value = self.same_owner().read_name_value_typed(CALL_GET_SECURE, "user_setup_complete", user)
            .map_err(ContentError::into_callback_failure)?;
        Ok(value.and_then(|value| native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()))
            .map(|value| value != 0))
    }

    /// Settings.System.getConfiguration on this same resolver and shared table holders.
    /// Writes remain in original order, so a later provider/locale failure keeps font fields.
    pub fn get_configuration(&self, output: &mut crate::native_configuration::Configuration)
        -> Result<(), CallbackFailure> {
        let owner = self.same_owner();
        let resolver = unsafe { ContentResolverClient::from_owned(
            owner.resolver.clone().into_c_reference()) };
        let user = resolver.context_user_id().map_err(ContentError::into_callback_failure)?;
        output.font_scale = owner.read_name_value_typed(CALL_GET_SYSTEM, "font_scale", user)
            .map_err(ContentError::into_callback_failure)?
            .and_then(|value| native_float_client::parse(&value).ok()).unwrap_or(1.0);
        if output.font_scale < 0.0 { output.font_scale = 1.0; }
        output.font_weight_adjustment = self.secure_for_user("font_weight_adjustment", 0, user)?;
        let locales = owner.read_name_value_typed(CALL_GET_SYSTEM, "system_locales", user)
            .map_err(ContentError::into_callback_failure)?;
        if let Some(locales) = locales {
            output.set_locales(native_locale_list_client::LocaleList::for_language_tags(Some(&locales))?)
                .map_err(|detail| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, detail)))?;
        }
        // updateSettingsIfEmpty=false: null leaves the incoming list untouched, no write.
        Ok(())
    }

    /// Retains this Settings owner for NotificationMessagingUtil's original observer/read path.
    pub fn notification_messaging(&self) -> NativeMessagingSettingsObserverClient {
        NativeMessagingSettingsObserverClient { settings: self.clone() }
    }

    /// Retains this Settings owner for ZenModeHelper's one original SettingsObserver.
    pub fn zen_mode_observer(&self) -> NativeZenSettingsObserverClient {
        NativeZenSettingsObserverClient { settings: self.clone() }
    }

    fn same_owner(&self) -> Arc<NativeSystemServerSettingsClient> {
        let owner = self.reference.as_ptr().cast::<NativeSystemServerSettingsClient>();
        // Reference already holds one strong owner count. Each typed Policy view
        // needs its own Arc count so either view may outlive this scalar facade.
        unsafe {
            Arc::increment_strong_count(owner);
            Arc::from_raw(owner)
        }
    }

    /// Policy.init's shortcut controller uses this scalar facade's same resolver
    /// and provider holders, not another Settings process cache.
    pub fn accessibility_shortcut(&self) -> NativeAccessibilityShortcutSettingsClient {
        NativeAccessibilityShortcutSettingsClient { client: self.same_owner() }
    }

    /// Policy.init's SettingsObserver shares the exact same owner/resolver.
    pub fn policy(&self) -> NativePolicySettingsClient {
        NativePolicySettingsClient { client: self.same_owner() }
    }

    /// WMS' fixed observer-URI view of this same resolver and provider-holder owner.
    pub fn window_manager_observers(&self) -> NativeWindowManagerSettingsClient {
        NativeWindowManagerSettingsClient::new(self.reference.clone())
    }

    /// DisplayRotation and DisplayPolicy use this same resolver/provider-holder owner.
    pub fn wm_display_settings(&self) -> NativeWmDisplaySettingsClient {
        NativeWmDisplaySettingsClient::new(self.reference.clone())
    }

    /// UiModeManagerService reads Settings.Secure.CONTRAST_LEVEL for its current user.
    /// This view reuses the same ContentResolver and retained provider holder.
    pub fn ui_mode_settings(&self) -> NativeUiModeSettingsClient {
        NativeUiModeSettingsClient::new(self.reference.clone())
    }

    /// Confirms that this process-shared Settings reader uses the caller's original
    /// Context ContentResolver, rather than a second provider holder or attribution.
    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        // `reference` retains this exact Arc until Self is dropped.
        let client = unsafe {
            &*self
                .reference
                .as_ptr()
                .cast::<NativeSystemServerSettingsClient>()
        };
        client.resolver.same_instance(resolver)
    }

    pub(super) fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        unsafe extern "C" fn put_secure_string(
            context: *const c_void, name: *const u8, name_length: usize,
            value_present: bool, value: *const u8, value_length: usize,
            user: i32, output: *mut bool,
        ) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, name_length));
            let value = value_present.then(|| std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(value, value_length)));
            match (*context.cast::<NativeSystemServerSettingsClient>())
                .write_secure_nullable_string_for_user(name, value, user)
            {
                Ok(written) => { *output = written; std::ptr::null_mut() }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        unsafe extern "C" fn put_global_string(
            context: *const c_void, name: *const u8, name_length: usize,
            value: *const u8, value_length: usize, output: *mut bool,
        ) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, name_length));
            let value = std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, value_length));
            match (*context.cast::<NativeSystemServerSettingsClient>()).write_global_string(name, value) {
                Ok(written) => { *output = written; std::ptr::null_mut() }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        unsafe extern "C" fn put_secure_int(
            context: *const c_void, name: *const u8, length: usize,
            value: i32, user: i32, output: *mut bool,
        ) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            match (*context.cast::<NativeSystemServerSettingsClient>())
                .write_secure_string_for_user(name, &value.to_string(), user)
            {
                Ok(written) => { *output = written; std::ptr::null_mut() }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        unsafe extern "C" fn retain(context: *const c_void) {
            Arc::increment_strong_count(context.cast::<NativeSystemServerSettingsClient>());
        }
        unsafe extern "C" fn release(context: *const c_void) {
            Arc::decrement_strong_count(context.cast::<NativeSystemServerSettingsClient>());
        }
        unsafe extern "C" fn get(
            context: *const c_void,
            table: u8,
            name: *const u8,
            length: usize,
            fallback: i32,
            user: i32,
            output: *mut i32,
        ) -> *mut c_void {
            let method = match table {
                0 => CALL_GET_SYSTEM,
                1 => CALL_GET_SECURE,
                2 => CALL_GET_GLOBAL,
                _ => unreachable!("Settings namespace"),
            };
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            match (*context.cast::<NativeSystemServerSettingsClient>())
                .read_name_value_typed(method, name, user)
            {
                Ok(value) => {
                    *output = value
                        .and_then(|text| {
                            native_decimal_parse::i32_from_utf16(
                                &text.to_utf16_vec(),
                            )
                        })
                        .unwrap_or(fallback);
                    std::ptr::null_mut()
                }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        unsafe extern "C" fn get_float(
            context: *const c_void,
            name: *const u8,
            length: usize,
            fallback: f32,
            output: *mut f32,
        ) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            match (*context.cast::<NativeSystemServerSettingsClient>())
                .read_name_value_typed(CALL_GET_GLOBAL, name, SYSTEM_USER_ID)
            {
                Ok(value) => {
                    // Settings.parseFloatSettingWithDefault catches NumberFormatException, but
                    // not a provider failure. Float.parseFloat runs in libcore's shared owner.
                    *output = value
                        .and_then(|text| native_float_client::parse(&text).ok())
                        .unwrap_or(fallback);
                    std::ptr::null_mut()
                }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        unsafe extern "C" fn get_string(
            context: *const c_void,
            table: u8,
            name: *const u8,
            length: usize,
            user: i32,
            receive: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize),
            output: *mut c_void,
        ) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            let method = match table {
                1 => CALL_GET_SECURE,
                2 => CALL_GET_GLOBAL,
                _ => unreachable!("Settings string namespace"),
            };
            match (*context.cast::<NativeSystemServerSettingsClient>())
                .read_name_value_typed(method, name, user)
            {
                Ok(Some(value)) => {
                    receive(output, true, value.as_ptr(), value.len());
                    std::ptr::null_mut()
                }
                Ok(None) => {
                    receive(output, false, std::ptr::null(), 0);
                    std::ptr::null_mut()
                }
                Err(error) => error.into_callback_failure().into_owned_handle(),
            }
        }
        Self(native_settings_int_sdk::NativeSettingsIntClient {
            reference: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(client).cast(), retain, release,
            )) },
            get,
            get_float,
            put_secure_int,
            put_global_string,
            get_string,
            put_secure_string,
        })
    }

    /// Stateless SDK view of this exact Settings owner, without another holder or cache.
    pub fn as_sdk(&self) -> native_settings_int_sdk::NativeSettingsIntClient { self.0.clone() }
}
