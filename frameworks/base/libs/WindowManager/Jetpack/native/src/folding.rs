// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Window common folding producers, not Framework/device-state authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{data_producer::{Callbacks, Consumer}, resource_ids};
use native_framework::{native_application_client::Application, native_context_content_sdk::{
    ContentResolver, ContentUri, NativeContentObserverTransport}, native_handler_runtime::{CallbackFailure, Looper},
    native_system_resources_client::Resources, native_throwable_sdk};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

fn resource(error: native_framework::native_system_resources_client::ResourceReadError) -> CallbackFailure {
    error.into_callback_failure()
}
pub(crate) struct RawFoldingFeatureProducer {
    uri: ContentUri,
    resolver: ContentResolver,
    sdk_resolver: native_framework::native_content_resolver_sdk::ContentResolverClient,
    context: native_framework::native_application_abi::Context,
    resource_feature: String,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    registered: Mutex<bool>,
    callbacks: Callbacks<String>,
}
impl RawFoldingFeatureProducer {
    pub(crate) fn new(application: &Application, context: &native_framework::native_application_abi::Context)
        -> Result<Arc<Self>, CallbackFailure> {
        // Uri instance field initialization precedes the original constructor body.
        let uri = ContentUri::parse("content://settings/global/display_features")
            .map_err(|error| error.into_callback_failure())?;
        let sdk_resolver = application.content_resolver()?;
        let resolver = ContentResolver::from_sdk_reference(&sdk_resolver);
        let handler = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Constructing the observer precedes the Resources read and has no
        // registration side effect. Its inward
        // dispatch is weak; the published folding producer roots this object for
        // every escaping observer or accepted Handler notification.
        let callbacks = Callbacks::new();
        let binding = Arc::new(Mutex::new(Weak::<Self>::new()));
        let dispatch = binding.clone();
        let transport = NativeContentObserverTransport::new_fallible_handler(handler, Arc::new(move |change| {
            let owner = dispatch.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::NotConnected, "Original folding producer retired")))?;
            // Original ContentObserver collection overload invokes this Uri
            // override once per element, including duplicate matching Uris.
            for uri in change.uris {
                if uri == owner.uri { owner.callbacks.notify(&owner.feature_string()?)?; }
            }
            Ok(())
        })).map_err(|error| error.into_callback_failure())?;
        let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resource_feature = resources.string(resource_ids::CONFIG_DISPLAY_FEATURES).map_err(resource)?;
        let owner = Arc::new(Self { uri, resolver, sdk_resolver, context: context.clone(), resource_feature,
            observer: Mutex::new(Some(transport)), registered: Mutex::new(false), callbacks });
        *binding.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&owner);
        Ok(owner)
    }
    fn feature_string(&self) -> Result<String, CallbackFailure> {
        // getString delegates to the original resolver's Context user. This
        // retained table is that same attached Context, not a copied user cache.
        let user = unsafe { (self.context.user_id)(self.context.object.as_ptr()) };
        let setting = native_settings_app_sdk::read_app(&self.sdk_resolver, 0, user, "display_features")
            .map_err(|error| error.into_callback_failure())?;
        Ok(setting.filter(|value| !value.is_empty()).unwrap_or_else(|| self.resource_feature.clone()))
    }
    pub(crate) fn current(&self) -> Result<String, CallbackFailure> { self.feature_string() }
    pub(crate) fn add(&self, callback: Arc<Consumer<String>>) -> Result<(), CallbackFailure> {
        self.callbacks.add(callback.clone());
        callback(&self.current()?)?;
        self.listeners_changed()
    }
    fn listeners_changed(&self) -> Result<(), CallbackFailure> {
        let wanted = self.callbacks.has_listeners();
        let changed = {
            let mut registered = self.registered.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if wanted == *registered { false } else { *registered = wanted; true }
        };
        if !changed { return Ok(()); }
        let observer = self.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("constructor completed same observer").clone();
        // mRegisteredObservers changes BEFORE the original register/unregister;
        // failures do not roll back that field or synthesize a retry.
        if wanted { self.resolver.register_content_observer(&self.uri, false, observer) }
        else { self.resolver.unregister_content_observer(&observer) }
            .map_err(|error| error.into_callback_failure())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommonFoldingFeature { pub(crate) kind: i32, pub(crate) state: i32, pub(crate) bounds: [i32; 4] }
pub(crate) trait DeviceStateRegistration: Send + Sync {
    // Original Context-cached DeviceStateManager and main Executor, evaluated
    // only after the actual nonempty resource map has been built.
    fn register(&self, callback: Arc<DeviceStateFoldingFeatureProducer>) -> Result<(), CallbackFailure>;
}
struct DeviceState { state: i32, base: i32 }
pub(crate) struct DeviceStateFoldingFeatureProducer {
    raw: Arc<RawFoldingFeatureProducer>,
    map: BTreeMap<i32, i32>,
    state: Mutex<DeviceState>,
    callbacks: Callbacks<Vec<CommonFoldingFeature>>,
    raw_callback: Mutex<Option<Arc<Consumer<String>>>>,
}
impl DeviceStateFoldingFeatureProducer {
    pub(crate) fn new(raw: Arc<RawFoldingFeatureProducer>, resources: &Resources,
        registration: &dyn DeviceStateRegistration) -> Result<Arc<Self>, CallbackFailure> {
        let pairs = resources.string_array_classified(resource_ids::CONFIG_DEVICE_STATE_POSTURES).map_err(resource)?;
        let mut map = BTreeMap::new();
        for pair in pairs {
            let pair = pair.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut parts: Vec<_> = pair.split(':').collect();
            // String.split(":") discards trailing empties except the zero-width
            // no-match empty String case, which is invalid here either way.
            while parts.last() == Some(&"") { parts.pop(); }
            if parts.len() != 2 { continue; }
            let parse = |value: &str| { let units: Vec<_> = value.to_utf16_vec();
                native_integer_client::parse_int(Some(&units)) };
            let state = match parse(parts[0]) { Ok(value) => value, Err(error) => {
                if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::NumberFormat) { continue; }
                return Err(error);
            }};
            let posture = match parse(parts[1]) { Ok(value) => value, Err(error) => {
                if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::NumberFormat) { continue; }
                return Err(error);
            }};
            map.insert(state, posture);
        }
        let owner = Arc::new(Self { raw, map, state: Mutex::new(DeviceState { state: -1, base: -1 }),
            callbacks: Callbacks::new(), raw_callback: Mutex::new(None) });
        let weak: Weak<Self> = Arc::downgrade(&owner);
        *owner.raw_callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(move |text| {
            let owner = weak.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "Original device-state folding producer retired")))?;
            owner.notify(text)
        }));
        if !owner.map.is_empty() { registration.register(owner.clone())?; }
        Ok(owner)
    }
    fn hinge_state(&self) -> Option<i32> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let posture = *self.map.get(&state.state)?;
        Some(if posture == 1000 { self.map.get(&state.base).copied().unwrap_or(-1) } else { posture })
    }
    pub(crate) fn current(&self) -> Result<Option<Vec<CommonFoldingFeature>>, CallbackFailure> {
        // The raw Global read occurs even when the device state is invalid.
        let text = self.raw.current()?;
        self.hinge_state().map(|state| parse_features(&text, state)).transpose()
    }
    pub(crate) fn add(&self, callback: Arc<Consumer<Vec<CommonFoldingFeature>>>) -> Result<(), CallbackFailure> {
        self.callbacks.add(callback.clone());
        if let Some(value) = self.current()? { callback(&value)?; }
        let raw = self.raw_callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("same method-reference callback").clone();
        self.raw.add(raw)
    }
    fn notify(&self, text: &str) -> Result<(), CallbackFailure> {
        let Some(state) = self.hinge_state() else { return Ok(()); };
        self.callbacks.notify(&parse_features(text, state)?)
    }
    pub(crate) fn on_state_changed(&self, value: i32) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = value;
        self.notify(&self.raw.current()?)
    }
    pub(crate) fn on_base_state_changed(&self, value: i32) -> Result<(), CallbackFailure> {
        let uses_base = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.base = value;
            self.map.get(&state.state) == Some(&1000)
        };
        if uses_base { self.notify(&self.raw.current()?)?; }
        Ok(())
    }
}

impl native_framework::native_device_state_framework::DeviceStateCallback for DeviceStateFoldingFeatureProducer {
    fn on_state_changed(&self, state: i32) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.on_state_changed(state).map_err(|failure| Box::new(failure) as _)
    }
    fn on_base_state_changed(&self, state: i32) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.on_base_state_changed(state).map_err(|failure| Box::new(failure) as _)
    }
}

fn parse_features(text: &str, fallback: i32) -> Result<Vec<CommonFoldingFeature>, CallbackFailure> {
    // Original regex/type/Rect parser remains confined to Window common. Each
    // malformed description is the original caught IAE; producer failures escape.
    let mut result = Vec::new();
    for text in text.split(';') {
        let Some((kind, remainder)) = text.split_once("-[") else { continue; };
        let kind = match kind { "fold" => 1, "hinge" => 2, _ => continue };
        let Some((bounds, state)) = remainder.split_once(']') else { continue; };
        let state = match state { "" | "-" => fallback, "flat" | "-flat" => 3,
            "half-opened" | "-half-opened" => 2, _ => continue };
        if !matches!(state, -1 | 2 | 3) { continue; }
        let parts: Vec<_> = bounds.split(',').collect();
        if parts.len() != 4 { continue; }
        let mut rectangle = [0; 4];
        let mut valid = true;
        for (index, part) in parts.iter().enumerate() {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) { valid = false; break; }
            let units: Vec<_> = part.to_utf16_vec();
            match native_integer_client::parse_int(Some(&units)) {
                Ok(value) => rectangle[index] = value,
                Err(error) => {
                    if !native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_text_abi::CatchMembership::NumberFormat) { return Err(error); }
                    valid = false; break;
                }
            }
        }
        if !valid || rectangle == [0; 4]
            || (rectangle[0] == rectangle[2] && rectangle[1] == rectangle[3]) { continue; }
        result.push(CommonFoldingFeature { kind, state, bounds: rectangle });
    }
    Ok(result)
}
