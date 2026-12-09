// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original View's Context declaration, separated only to keep View/Root/Back
//! declaration edges acyclic. It holds no state, cache, instance or constructor.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::Arc;
pub mod class_metadata;


/// Strong storage for the same allocating Context/component payload only.
/// This is deliberately not a Context API Reference or complete outward support:
/// parent, captured fields and other logical strong edges remain separate.
#[derive(Clone)]
pub struct ContextPayloadPin {
    _allocation: Arc<dyn Send + Sync>,
    component: Option<ContextComponentPin>,
}
impl ContextPayloadPin {
    /// # Safety
    /// The original Context issuer supplies the same actual allocating payload.
    /// The allocation already includes its original owner-thread/code retirement;
    /// no complete outward support may be stored in this resident payload.
    pub unsafe fn from_allocation<T: Send + Sync + 'static>(allocation: Arc<T>) -> Self {
        Self { _allocation: allocation, component: None }
    }
    /// # Safety
    /// The actual native Activity issuer supplies its same raw component
    /// payload and original release owner. This adds no complete Fields source.
    pub unsafe fn from_component<T: Send + Sync + 'static>(allocation: Arc<T>,
        identity: usize, release_owner: Arc<dyn ContextReleaseOwner>) -> Self {
        Self { _allocation: allocation, component: Some(ContextComponentPin { identity, release_owner }) }
    }
    /// # Safety
    /// This actual wrapper's inherited Context relation is precisely `origin`.
    /// No complete origin/source or outward carrier is stored in its payload.
    pub unsafe fn with_origin<T: Send + Sync + 'static>(allocation: Arc<T>, origin: &Self) -> Self {
        Self { _allocation: allocation, component: origin.component.clone() }
    }
    /// Actual component physical pin, independent of its outward Fields.
    /// This does not select a fields backend; only ContextSupport does.
    pub fn component_pin(&self) -> Option<ContextComponentPin> { self.component.clone() }
}

/// SAME first-issued component's physical pin/release owner only. It is not
/// complete Context support and cannot be used to invoke Android callbacks.
#[derive(Clone)]
pub struct ContextComponentPin {
    identity: usize,
    release_owner: Arc<dyn ContextReleaseOwner>,
}
impl ContextComponentPin {
    /// Constructor-issued original ActivityBase/component identity.
    pub fn identity(&self) -> usize { self.identity }
    /// # Safety
    /// `value` is the original component's resident Frame-owned relative
    /// support. The caller supplies the actual subject/owner/anchor pins and
    /// never stores this paired carrier in its own resident targets.
    pub unsafe fn pair_outward<T: Send + Sync + 'static>(&self, value: T) -> ContextSupported<T> {
        ContextSupported::for_component(value, &self.release_owner)
    }
}

/// Original component owner of deferred release. Implementations only clone
/// that component's existing owner-queue lease; this is not an Android call.
/// The returned fence owns `value` through the original component release RETURN.
pub trait ContextReleaseOwner: Send + Sync {
    /// Pair an outward-only resident value with the SAME original component's
    /// release fence. No original object, field or resident source may own this fence.
    fn keep_through_owner_return(&self, value: Arc<dyn std::any::Any + Send + Sync>)
        -> Box<dyn Send + Sync>;
}

/// Constructor-owned Window behind a physical Context relation: weak transport,
/// scalar identity and its MAIN release fence. No Window payload is held.
pub trait ContextOwnerDescriptor: Send + Sync {
    /// Same original owning allocation, issued once by its constructor.
    fn identity(&self) -> usize;
    /// Same Activity component recorded at this original Window constructor.
    fn component_identity(&self) -> usize;
    /// Pure same-owner MAIN transport promotion, with no source/APP access.
    fn capture_transport(&self) -> Result<Arc<dyn std::any::Any + Send + Sync>,
        native_application_abi::fields::PayloadCaptureStatus>;
    /// Deliver only an already-saved outward value through this exact Window's
    /// existing owner release fence. No source acquisition or Android call.
    fn keep_through_owner_return(&self, value: Arc<dyn std::any::Any + Send + Sync>)
        -> Box<dyn Send + Sync>;
}
/// Physical capture of one original owning Window, separate from its fields.
/// Plain Arc clones/weak transport promotion require no new snapshot-lock allocation.
#[derive(Clone)]
pub struct ContextOwnerPayloadPin {
    _payload: Arc<dyn std::any::Any + Send + Sync>,
    fields: Arc<dyn ContextOwnerDescriptor>,
}
impl ContextOwnerPayloadPin {
    /// # Safety
    /// SAME constructor-issued transport allocation and its original weak field
    /// descriptor. Neither argument is a complete outward source/Fields lease.
    pub unsafe fn new(payload: Arc<dyn std::any::Any + Send + Sync>, fields: Arc<dyn ContextOwnerDescriptor>) -> Self {
        Self { _payload: payload, fields }
    }
    /// Same original owner, never the identity of this temporary capture value.
    pub fn identity(&self) -> usize { self.fields.identity() }
    /// Same constructor-issued original outer component.
    pub fn component_identity(&self) -> usize { self.fields.component_identity() }
    /// Pair this actual Window's saved body with its own existing MAIN fence.
    /// # Safety
    /// The payload is this descriptor's same live transport. No complete
    /// carrier or fence is installed in the resident Window or its fields.
    pub unsafe fn pair_outward<T: Send + Sync + 'static>(&self, value: T) -> ContextSupported<T> {
        ContextSupported::with_release(value, |value| self.fields.keep_through_owner_return(value))
    }

}

/// Complete support for this actual Context API object in the selected finite
/// payload/support implementation. It is an outward value, never resident state.
#[derive(Clone)]
pub struct ContextSupport {
    // Extra physical pins retire while the canonical complete support is live.
    release_owner: Arc<dyn ContextReleaseOwner>,
    payload: ContextPayloadPin,
    component_identity: usize,
    reference: native_application_abi::SharedReference,
}
impl ContextSupport {
    /// # Safety
    /// The actual NEW first issuer has already completed this same component's
    /// support without the legacy Fields/rooted path. `reference` is its canonical
    /// Context API object; `release_owner` is that original component's owner queue.
    /// A payload pin or a V4/legacy source cannot satisfy this contract.
    pub unsafe fn from_component(payload: ContextPayloadPin, reference: Reference,
        component_identity: usize, release_owner: Arc<dyn ContextReleaseOwner>) -> Self {
        Self { payload, reference: native_application_abi::SharedReference::from_owned(reference), component_identity, release_owner }
    }
    /// Same actual outer Context allocation. This pin adds no outward fields.
    pub fn payload_pin(&self) -> ContextPayloadPin { self.payload.clone() }
    /// Canonical API receiver, preserving the allocating Context's identity.
    pub fn as_reference(&self) -> &Reference { self.reference.as_reference() }
    pub(crate) fn shared_reference(&self) -> SharedReference { self.reference.clone() }
    /// Exact first-issued component; wrappers keep this original owner identity.
    pub fn component_identity(&self) -> usize { self.component_identity }
    /// # Safety
    /// `payload` and `reference` describe this very wrapper's actual Context,
    /// whose original outward ContextLease retains this exact `self` origin.
    /// The complete support must not be installed in the resident wrapper/base.
    pub unsafe fn with_context(&self, payload: ContextPayloadPin, reference: Reference) -> Self {
        Self { payload, reference: native_application_abi::SharedReference::from_owned(reference),
            component_identity: self.component_identity,
            release_owner: self.release_owner.clone() }
    }
    /// Keep resident Frame-owned metadata and its target pins through the same
    /// original MAIN release. Workers create only Arc/Box here, never Rc.
    /// No bare value Arc or fence source is returned or exposed to a caller.
    pub fn pair_outward<T: Send + Sync + 'static>(&self, value: T) -> ContextSupported<T> {
        // The actual Context issuer has already supplied this release owner.
        unsafe { ContextSupported::for_component(value, &self.release_owner) }
    }
}

struct ContextSupportedValue<T> {
    value: Option<Arc<T>>,
    fence: Option<Box<dyn Send + Sync>>,
}
impl<T> Drop for ContextSupportedValue<T> {
    fn drop(&mut self) {
        // A MAIN consumer may run as soon as the fence retires. Retire EVERY
        // direct access pin first; the final bare value then belongs to its fence.
        drop(self.value.take());
        drop(self.fence.take());
    }
}
/// Paired outward carrier. API/CF/snapshots clone this whole value; they must not
/// retain a bare value Arc or revive it through a Weak of the internal value.
pub struct ContextSupported<T>(Arc<ContextSupportedValue<T>>);
impl<T: Send + Sync + 'static> ContextSupported<T> {
    /// Pair the first actual component support before any complete Context exists.
    /// # Safety
    /// `value` is resident Frame-owned target/support metadata for this exact
    /// component. The original owner queue is already published; no bare value
    /// Arc, complete carrier, or this fence is stored back in its resident targets.
    pub unsafe fn for_component(value: T, release_owner: &Arc<dyn ContextReleaseOwner>) -> Self {
        Self::with_release(value, |value| release_owner.keep_through_owner_return(value))
    }
    fn with_release(value: T, fence: impl FnOnce(Arc<dyn std::any::Any + Send + Sync>) -> Box<dyn Send + Sync>) -> Self {
        let value = Arc::new(value);
        let fence = fence(value.clone());
        Self(Arc::new(ContextSupportedValue { value: Some(value), fence: Some(fence) }))
    }
    /// Transport this already accepted complete pair through the existing
    /// Reference contract, without allocating another ownership wrapper.
    /// Same-pair clones share transport identity; a new pair remains distinct.
    /// The saved value behind a pending owner fence cannot recreate this pair.
    pub fn into_reference(self) -> Reference {
        // Existing Context/View constructor and getContext lifetime slots;
        // no exported C entry point or new accepting operation is introduced.
        // API: M:android.view.View#getContext(), C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
        unsafe extern "C" fn retain<T>(data: *const std::ffi::c_void) {
            Arc::increment_strong_count(data.cast::<ContextSupportedValue<T>>());
        }
        // API: M:android.view.View#getContext(), C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
        unsafe extern "C" fn release<T>(data: *const std::ffi::c_void) {
            drop(Arc::from_raw(data.cast::<ContextSupportedValue<T>>()));
        }
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.0).cast(), retain::<T>, release::<T>) }
    }
    /// Resident caches retain only this weak COMPLETE pair, never its bare value.
    pub fn inward_binding(&self) -> ContextSupportBinding<T> {
        ContextSupportBinding(Arc::downgrade(&self.0))
    }
}
/// Weak cache of one entire paired outward value. A pending MAIN retirement
/// does not permit resurrecting its internal value without the original fence.
pub struct ContextSupportBinding<T>(std::sync::Weak<ContextSupportedValue<T>>);
impl<T> Clone for ContextSupportBinding<T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl<T> ContextSupportBinding<T> {
    /// Promote only the already-complete same pair; no field callback is called.
    pub fn rooted(&self) -> Option<ContextSupported<T>> { self.0.upgrade().map(ContextSupported) }
}
impl<T> Clone for ContextSupported<T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl<T> std::ops::Deref for ContextSupported<T> {
    type Target = T;
    fn deref(&self) -> &T { self.0.value.as_deref().expect("live paired outward value") }
}

/// One declared class construction from this Context's SAME loaded image.
/// The returned Reference owns its object; its APP code is process-resident.
pub struct DeclaredViewResult {
    /// Actual original public View result, not a foreign Rust layout.
    pub object: Reference,
}

/// Finite declaring-image constructor metadata at LayoutInflater.createView,
/// distinct from Activity.onCreateView/Factory2. No class cache or Android state.
pub trait DeclaredViewConstructors: Send + Sync {
    /// # Safety
    /// Original synchronous inflater owner, with its actual Context and XmlBlock cursor.
    unsafe fn create_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView)
        -> Result<Option<DeclaredViewResult>, CallbackFailure>;
}

/// Actual Context operations evaluated by View, distinct from its configuration getter.
/// A virtual getResources may return null; later dereferences retain their own NPE point.
pub trait ViewContext: crate::native_view_configuration::ConfigurationContext + Send + Sync {
    /// Same constructor-issued Context facet used to create themed windows.
    fn dialog_window_context(&self) -> Result<Option<Arc<dyn crate::native_window::WindowContext>>, CallbackFailure> {
        Ok(None)
    }
    /// Typed storage pin for the actual outer component. None leaves this
    /// Context outside the selected payload/support backend; it does not mean
    /// that the original Context is null or has no lifetime obligations.
    fn context_payload_pin(&self) -> Result<Option<ContextPayloadPin>, CallbackFailure> {
        Ok(None)
    }
    /// Pure same-constructor physical capture for a key snapshot. No Fields,
    /// root acquisition, APP callback/borrow or CF construction is permitted.
    /// All errors remain scalar and any partial captures move outside locks.
    fn capture_context_payload(&self) -> Result<ContextPayloadPin,
        native_application_abi::fields::PayloadCaptureStatus> {
        Err(native_application_abi::fields::PayloadCaptureStatus::Unpaired)
    }
    /// Pure additional constructor-owned physical Context relation. The
    /// original DecorContext owns sameOldPhoneWindow, separately from Actor.
    /// It performs only weak transport promotion, no fields/root/APP borrow.
    /// Unknown contexts are explicitly unpaired; actual Actor declares None.
    fn capture_context_owner(&self) -> Result<Option<ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> {
        Err(native_application_abi::fields::PayloadCaptureStatus::Unpaired)
    }
    /// Complete SAME Context support issued by the selected first component
    /// constructor. None leaves this concrete Context outside the new backend;
    /// it never authorizes a fallback to a legacy source as completed support.
    fn context_support(&self) -> Result<Option<ContextSupport>, CallbackFailure> {
        Ok(None)
    }
    /// Original Context AUDIO_SERVICE getter for the same cached AudioManager.
    /// Unselected Context facets remain an explicit gap rather than a null manager.
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original Context AUDIO_SERVICE View facet is not paired")))
    }
    /// Same original SENSOR_SERVICE slot. Only the actual Sensor owner supplies
    /// its constructor for a cache miss; no full Sensor-owner dependency cycle.
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>;
    /// Original WINDOW_SERVICE on this receiver. Activity/Decor/WindowContext
    /// retain their own original local manager; legal null remains null.
fn window_manager_reference(&self)->Result<Option<Reference>,CallbackFailure>;
    /// Same original Context user, including signed UserHandle values.
    fn user_id(&self)->Result<i32,CallbackFailure>;
    /// Same incoming Context's original service fetchers. Returned references
    /// already include that Context's outward API lease, never an Application substitute.
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>;
    /// Original Context.getDisplay on this same actual wrapper/base, including
    /// its visual-context check and nullable canonical Display result.
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>;
    /// Original Context.getDisplayNoVerify, never a verified display or resource ID.
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>;
    /// Same receiver's original APPWIDGET_SERVICE fetcher and nullable canonical
    /// manager reference, retaining this Context rather than substituting Application.
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>;
    /// Original Context cached AutofillManager. A legal null service still
    /// constructs the original manager; its escaping reference retains this
    /// Context separately from the cache's inward fields.
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure>;
    /// TextClassificationManager.getSettings(this), without requesting a
    /// classifier, session or classification service.
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure>;
    /// Original Context.startActivity on this receiver or its actual wrapped base.
    ///
    /// # Safety
    /// The original Context and canonical Intent remain rooted during synchronous dispatch.
    unsafe fn start_activity(&self, intent: &Reference)
        -> Result<(), crate::native_activity::StartActivityError>;
    /// The original same Context.bindService/unbindService virtual calls. Only
    /// paired concrete Contexts implement these; no Application substitution.
    /// # Safety
    /// Keep this actual Context/component and the supplied canonical Intent and
    /// connection captures/code live through the original synchronous owner call,
    /// failure and release RETURN. Nullable arguments retain Android validation.
    unsafe fn bind_service(&self, _intent: Option<&Reference>,
        _connection: Option<&native_context_sdk::ServiceConnection>, _flags: i32)
        -> Result<bool, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original Context.bindService facet is unpaired")))
    }
    /// Original Context.unbindService using this receiver's dispatcher and the
    /// same connection identity; unknown/null connections keep their original errors.
    /// # Safety
    /// Retain this actual Context/component and any supplied connection's original
    /// captures/code through the synchronous owner call, CF and release RETURN.
    unsafe fn unbind_service(&self, _connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original Context.unbindService facet is unpaired")))
    }
    /// Original same Context.registerReceiver. Unselected Context facets must
    /// not inherit a fabricated registration or an Application substitute.
    fn register_receiver(&self, _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        _registration: native_context_sdk::ReceiverRegistrationSpec,
        _handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: original View Context.registerReceiver facet")))
    }
    /// Original Context.unregisterReceiver for the same receiver object and
    /// registration Context, preserving dispatcher lookup and unregister errors.
    /// Successful unregistration does not cancel already-held callback loans.
    fn unregister_receiver(&self, _receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: original View Context.unregisterReceiver facet")))
    }
    /// Finite same-object language declaration used by original APP instanceof.
    /// This does not perform Android class loading or call an APP getter.
    fn context_class(&self)->Result<class_metadata::ContextClass,CallbackFailure>{
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original Context declaring metadata is unpaired")))
    }
    /// Original ContextWrapper.getBaseContext on a proven wrapper. Returned
    /// reference and facet describe the same actual nullable base object.
    /// # Safety
    /// Original synchronous virtual owner and complete receiver source.
    unsafe fn wrapper_base_context(&self)->Result<Option<(Arc<dyn ViewContext>, SharedReference)>,CallbackFailure>{
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original ContextWrapper.getBaseContext projection is unpaired")))
    }
    /// Original nullable getApplicationContext, using the SAME allocating
    /// Context's API table and independently retained Application object.
    /// This is not a current-Application lookup or an ActivityContext cast.
    fn application_context_sdk(&self)->Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure>{
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original Context.getApplicationContext projection is unpaired")))
    }
    /// Original getSystemService(LAYOUT_INFLATER_SERVICE) on this exact Context.
    /// The returned opaque reference is issued by its existing cached inflater;
    /// no View owner interprets that other owner's allocation or caches a copy.
    /// # Safety
    /// This actual Context/component stays rooted on its synchronous owner.
    unsafe fn layout_inflater_reference(&self) -> Result<Reference, CallbackFailure>;
    /// Same Context.getSystemService(WallpaperManager.class). Theme wrappers
    /// delegate this service to their actual base, not to a substituted Activity.
    /// # Safety
    /// Same retained Context/component and its original synchronous getter owner.
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>;
    /// Same receiver's original Context service cache, not static getInstance.
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: original Context ACCESSIBILITY_SERVICE facet")))
    }
    /// Same Context class-loader's finite migrated constructor metadata. None
    /// leaves the existing unsupported unknown-class path explicit; it is not
    /// a null View or a substitute Android class-not-found result.
    /// # Safety
    /// Original inflater owner, with this Context/component/image rooted.
    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn DeclaredViewConstructors>>, CallbackFailure> { Ok(None) }
    /// Original virtual Context.getContentResolver on this SAME Context.
    /// Success transfers ONE existing resolver retention; adopt it once with
    /// the original ContentResolver SDK. It never acquires a provider here.
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure>;
    /// Original updateDisplay on this same Context, used after Root's real Display selection.
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// Retains the same Context. Its lease can be cloned and released on any thread.
    fn retained_context(&self) -> Result<SharedReference, CallbackFailure>;
    /// Original virtual Context.getBasePackageName at the real Root constructor.
    /// Preserve its nullable return and actual Context delegation; neither a View
    /// package/class name nor opPackageName is an equivalent constructor value.
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original virtual Context.getPackageName, preserving nullable UTF-16.
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original Context.getOpPackageName, not a packageName substitution.
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original virtual Context/Activity autofill ID allocator. Context's
    /// process counter and Activity's controller counter remain separate owners.
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure>;
    /// Original Context.getMainThreadHandler, not a new Handler or this View's H.
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure>;
    /// Same ContextImpl cached ApplicationPackageManager fields. The leaf
    /// reference carries no copied query/permission/property authority.
    fn package_manager(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure>;
    /// The same cached ApplicationPackageManager and its Context for component lookups.
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure>;
    /// Original non-cached Context service fetcher delegates on every call to
    /// the same IMM class's display-scoped instance map. The leaf lease avoids
    /// View -> full IMM -> View, while retaining that exact registered instance.
    /// This service lookup is also an original Binder-caller operation. Its
    /// actual outer Context virtual Resources getter must support that original
    /// thread contract, with the full same component/image retained. A main-only
    /// Rc callback capability alone is not an implementation of this operation.
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>,
            CallbackFailure>;
    /// Same original IMM getter, projected by its allocating owner into its SDK.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>;
    /// The same Context's classification used by a real XML theme wrapper's StrictMode call.
    fn is_configuration_context(&self) -> Result<bool, CallbackFailure>;
    /// Resources.selectDefaultTheme at the original getTheme point, including target-SDK read.
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure>;
    /// Original new ContextThemeWrapper(this, XML theme), with its own lazy Theme/cache.
    /// # Safety
    /// This same Context/component remains rooted on the actual synchronous inflater owner.
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32)
        -> Result<Arc<dyn ViewContext>, CallbackFailure>;
    /// StrictMode's real LayoutInflater constructor check on this same Context.
    /// # Safety
    /// Any bad-context virtual diagnostic runs on the original component owner.
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// A virtual APP getter is invoked on that component's original calling owner.
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// The same virtual Context.getTheme result at the original constructor/loader point.
    /// # Safety
    /// The actual component/image lease must remain live for this synchronous APP call.
    unsafe fn view_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure>;
    /// The original Context's ApplicationInfo targetSdkVersion.
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// ApplicationInfo.flags from the same attached Context, not selected PM metadata.
    fn application_flags(&self) -> Result<u32, CallbackFailure>;
    /// Original Checker ContextWrapper/Activity classification and nullable
    /// same ActivityInfo facts: outer None is not Activity; Some(None) is its
    /// null info; (hasOverride, enabled) reads the original activity flags.
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure>;
    /// Original getApplicationInfo().isOnBackInvokedCallbackEnabled on this
    /// same Context. The Checker decides whether this fallback is reached.
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Same Context.isRestricted constructor bit, evaluated before a font-resource load.
    fn is_restricted(&self) -> Result<bool, CallbackFailure>;
    /// Context.canLoadUnsafeResources keeps its package/op-package comparison and flags.
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure>;
    /// Original final Context.isAutofillCompatibilityEnabled reads the same
    /// virtual options object; a missing bind producer is not a default false.
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Original virtual Context.getContentCaptureOptions; the actual bind
    /// producer and inherited ContextWrapper slot determine nullable identity.
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure>;
    /// AccessibilityManager.getInstance(this).isEnabled at View.setFlags' first statement.
    /// # Safety
    /// Actual Context resource overrides remain on their original synchronous caller.
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Original inherited permission/user/Handler facade; an XML wrapper supplies
    /// its own resource callbacks to the same AccessibilityManager constructor.
    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure>;
}
