// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PhoneLayoutInflater construction and same-object Factory2 ownership.
//! Framework XML/View construction is separate; a real APP callback is never a default View.
use native_application_abi::{Reference, SharedReference};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::MainQueueLocalLease;
use native_system_resources_client::XmlParserSdkView;
use crate::native_view::ViewContext;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

mod xml_inflate;
mod sdk;

/// Original Factory2.onCreateView's arguments and nullable result. The implementation is the
/// actual APP component: no Any downcast, Send/Sync promise, queue hop or fabricated View.
pub trait Factory2 {
    /// Original synchronous Factory2 call with the same parser and nullable parent/result.
    fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &XmlParserSdkView) -> Result<Option<InflatedViewReference>, CallbackFailure>;
}

/// The original owned View result. Executable APP code is process-resident;
/// this wrapper owns only the same physical SDK object.
#[derive(Clone)]
pub struct InflatedViewReference { object: Reference }
impl InflatedViewReference {
    /// # Safety
    /// object is the actual callback's valid owned SDK return.
    pub unsafe fn new(object: Reference) -> Result<Self, CallbackFailure> {
        let view = crate::native_view::ViewReference::acquire_from_reference(&object)?
            .ok_or_else(|| CallbackFailure::new(UnpairedReturnedView))?;
        Ok(Self { object: view.as_reference() })
    }
    /// Borrow the existing physical Framework View without another acceptance.
    pub fn from_framework(view: &crate::native_view::ViewReference) -> Self {
        Self { object: view.as_reference() }
    }
    /// Borrow the owned same-View lease without creating another allocation.
    pub fn borrowed_reference(&self) -> &Reference { &self.object }

    /// Original inward member of the Activity/Window hierarchy. Foreign APP
    /// layouts are not cast into a Rust View or treated as a fake default View.
    /// # Safety
    /// This is the valid original SDK return from this same PhoneWindow's
    /// resident getDecorView implementation, kept alive throughout adoption.
    pub unsafe fn inward_binding(&self) -> Result<InflatedViewBinding, CallbackFailure> {
        let view = crate::native_view::ViewReference::from_borrowed_reference(&self.object)
            .ok_or_else(|| CallbackFailure::new(UnpairedReturnedView))?;
        Ok(InflatedViewBinding { view: view.inward_binding() })
    }

    /// Transfer the canonical same-View SDK lease, without a second envelope.
    pub fn into_reference(self) -> Reference { self.object }
}

/// Same original inward hierarchy member and physical allocation. No outward
/// component capability is stored back into its owner.
#[derive(Clone)]
pub struct InflatedViewBinding { view: crate::native_view::ViewBinding }
impl InflatedViewBinding {
    /// Re-roots the same actual object for a getter/callback/escape. Expired
    /// non-null ownership is an explicit failure, never a fabricated null.
    pub fn rooted(&self) -> Result<InflatedViewReference, CallbackFailure> {
        Ok(InflatedViewReference { object: self.view.rooted()?.as_reference() })
    }
    /// Same original resident View member for its allocating owner's field
    /// source publication. This performs no callback or outward admission.
    pub fn view_binding(&self) -> &crate::native_view::ViewBinding { &self.view }
}
#[derive(Debug)]
struct UnpairedReturnedView;
impl std::fmt::Display for UnpairedReturnedView {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original returned View is not a paired resident View SDK object")
    }
}
impl std::error::Error for UnpairedReturnedView {}

/// The inward Activity -> Inflater -> Activity GC edge is weak. This owner-local transport
/// never dereferences the foreign component on another thread, including last release.
#[derive(Clone)]
pub struct ActivityFactory2Binding(Weak<dyn Factory2Transport>);
impl ActivityFactory2Binding {
    /// Atomic retain of the original opaque capability; no foreign Rc is touched here.
    pub fn retain(&self) -> Result<Factory2Reference, CallbackFailure> {
        let factory = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityFactory))?;
        let source = factory.clone().retain_source()?;
        Ok(Factory2Reference { factory, _source: source })
    }
}

/// An outward/active callback lease. Its component is the factory-returned object, not a
/// base-only reference or a Record field that may still be null during attach/theme.
#[derive(Clone)]
pub struct Factory2Reference { factory: Arc<dyn Factory2Transport>, _source: Option<SharedReference> }

/// Owner-specific projection of an existing opaque main-local capability. Only reference
/// counts are shared; invoking the original Factory2 remains on its actual calling owner.
/// Activity's projection shares its one component capability with its Theme/Window callbacks.
pub trait Factory2Transport: Send + Sync {
    /// Original enclosing component fields for an outward/active factory.
    /// A local transport that already owns its complete state needs no extra root.
    fn retain_source(self: Arc<Self>) -> Result<Option<SharedReference>, CallbackFailure> { Ok(None) }
    /// # Safety
    /// The caller is the original owner thread of this factory's actual component.
    unsafe fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16],
        context: &crate::native_view::object_abi::ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<Option<InflatedViewReference>, CallbackFailure>;
}

struct LocalFactory2(MainQueueLocalLease<dyn Factory2>);
impl Factory2Transport for LocalFactory2 {
    unsafe fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16],
        context: &crate::native_view::object_abi::ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<Option<InflatedViewReference>, CallbackFailure> {
        self.0.borrow_on_owner().on_create_view(parent, name, context, attributes)
    }
}
impl Factory2Reference {
    /// # Safety
    /// Factory is the actual main-launch component, constructed on this original owner.
    /// The launch local and then the actual Record must retain this same capability; a
    /// separate Rc to the component does not keep an inward weak capability alive.
    pub unsafe fn new(factory: Rc<dyn Factory2>) -> Self {
        Self { factory: Arc::new(LocalFactory2(MainQueueLocalLease::from_main_rc(factory))), _source: None }
    }

    /// Same-platform Activity interface projection. The allocating Activity supplies its
    /// existing component capability, not a second Rc envelope or a copied factory instance.
    pub fn from_activity_transport(factory: Arc<dyn Factory2Transport>, source: SharedReference) -> Self {
        Self { factory, _source: Some(source) }
    }

    /// Original inflater member back-edge to that same Activity factory capability.
    pub fn inward_binding(&self) -> ActivityFactory2Binding {
        ActivityFactory2Binding(Arc::downgrade(&self.factory))
    }

    /// # Safety
    /// Invoke synchronously on the same original call thread. The transport adds no post,
    /// wrong-thread Android exception, copied callback state or implicit lifecycle action.
    pub unsafe fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16],
        context: &crate::native_view::object_abi::ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<Option<InflatedViewReference>, CallbackFailure> {
        self.factory.on_create_view(parent, name, context, attributes)
    }
}

/// Original optional Filter reference. This selected path has no non-null Filter producer
/// or Class consumer; retaining its field does not claim a native Class/filter implementation.
#[derive(Clone)]
pub struct FactoryFilterReference(MainQueueLocalLease<Reference>);

#[derive(Debug)]
struct ReleasedActivityFactory;
impl std::fmt::Display for ReleasedActivityFactory {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native Activity private factory lost its actual component lease")
    }
}
impl std::error::Error for ReleasedActivityFactory {}

struct Fields {
    factory: Option<Factory2Reference>,
    factory2: Option<Factory2Reference>,
    // Internal Activity -> inflater -> same Activity cycle is weak. An outward inflater
    // reference separately roots its Context, so no unrooted factory is callable.
    private_factory: Vec<ActivityFactory2Binding>,
    filter: Option<FactoryFilterReference>,
    #[allow(dead_code)] // Non-null Filter's actual Class-reader path remains unpaired.
    filter_map: Option<std::collections::HashMap<Vec<u16>, bool>>,
    #[allow(dead_code)] // The unselected public factory-setter path owns this original field.
    factory_set: bool,
    // Original transient constructor arguments, protected by the separate reentrant
    // mConstructorArgs monitor. Field guards do not span constructors or factories.
    constructor_context: Option<Arc<dyn crate::native_view::ViewContext>>,
    // Retain the original AttributeSet object in mConstructorArgs[1]. The
    // borrowed Cursor is passed only with its paired SDK view during the
    // synchronous owner call; storing it here would falsely make it Send.
    constructor_attributes: Option<SharedReference>,
    // This inflater's original nullable mTempValue, not AssetManager.mValue.
    // Reuse only its TypedValue language-field storage; pool reads may reenter.
    temp_value: Option<native_framework_resources::AssetManagerValue>,
}

/// One original inflater instance. Clone-in-context creates a distinct inflater, not a cache.
#[repr(transparent)]
pub struct LayoutInflater {
    storage: std::mem::ManuallyDrop<LayoutInflaterData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct LayoutInflaterData {
    // Same original mContext; only a Context-owned cache uses the inward
    // backedge. Independent inflaters and escaping references retain it.
    context: InflaterContext,
    fields: Mutex<Fields>,
    constructor_monitor: native_monitor_client::Monitor,
}

// Ordinary independent inflaters own their Context facet. A Context's own
// cached inflater instead has an inward backedge to that SAME allocation;
// LayoutInflaterReference acquires its independent Context/root before escape.
enum InflaterContext {
    Owned(Arc<dyn crate::native_view::ViewContext>),
    Cached(Weak<dyn crate::native_view::ViewContext>),
}
impl InflaterContext {
    fn rooted(&self) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        match self {
            Self::Owned(context) => Ok(context.clone()),
            Self::Cached(context) => context.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                    "NativeBoundary: cached LayoutInflater lost its owning Context"))),
        }
    }
}

impl std::ops::Deref for LayoutInflater {
    type Target = LayoutInflaterData;
    #[inline(always)]
    fn deref(&self) -> &LayoutInflaterData { &self.storage }
}
impl std::ops::DerefMut for LayoutInflater {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut LayoutInflaterData { &mut self.storage }
}
impl Drop for LayoutInflater {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

impl LayoutInflater {
    /// Original PhoneLayoutInflater(context); StrictMode precedes all constructor assignments.
    /// Android 14 initPrecompiledViews is explicitly false and performs no Dex/code-cache read.
    /// # Safety
    /// Invoke on the original Context owner if its diagnostic calls APP code.
    pub unsafe fn new(context: Arc<dyn ViewContext>) -> Result<Arc<Self>, CallbackFailure> {
        context.assert_layout_inflater_context()?;
        Ok(Arc::new(Self { storage: std::mem::ManuallyDrop::new(LayoutInflaterData { context: InflaterContext::Owned(context), fields: Mutex::new(Fields {
            factory: None, factory2: None, private_factory: Vec::new(), filter: None,
            filter_map: None, factory_set: false,
            constructor_context: None, constructor_attributes: None, temp_value: None,
        }), constructor_monitor: native_monitor_client::Monitor::new() }), }))
    }

    /// Original copy constructor: copy factory identities and reset factorySet. Its copied
    /// optional Filter gets a fresh result map, never the old inflater's filter-result cache.
    /// # Safety
    /// Invoke on the original inflater and target Context owner thread. The caller's
    /// hierarchy or outward lease must keep the original Context and every copied
    /// private factory alive; this inward clone does not promote their member roots.
    pub unsafe fn clone_in_context(&self, context: &Arc<dyn crate::native_view::ViewContext>)
        -> Result<Arc<Self>, CallbackFailure> {
        self.clone_with_context(context, InflaterContext::Owned(context.clone()))
    }

    /// Same cloneInContext, stored only in the owning Context's inflater cache.
    /// # Safety
    /// The Context itself owns this stable facet for the cache's lifetime.
    /// Independent escapes use reference(); a transient facade must use the
    /// ordinary clone_in_context, which retains that facade strongly.
    pub unsafe fn clone_for_context_cache(&self, context: &Arc<dyn crate::native_view::ViewContext>)
        -> Result<Arc<Self>, CallbackFailure> {
        self.clone_with_context(context, InflaterContext::Cached(Arc::downgrade(context)))
    }

    unsafe fn clone_with_context(&self, context: &Arc<dyn crate::native_view::ViewContext>, binding: InflaterContext)
        -> Result<Arc<Self>, CallbackFailure> {
        context.assert_layout_inflater_context()?;
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        // Copy the same original factory identities, not outward roots into an
        // inward member. Both current readers store this clone in a ViewStub or
        // ContextThemeWrapper belonging to that same hierarchy. Promoting here
        // would close Activity -> Decor -> Stub -> inflater -> Activity. An
        // escaped inflater's reference() independently retains every copied
        // factory, even when its new Context belongs to a different owner.
        let private_factory = fields.private_factory.clone();
        Ok(Arc::new(Self { storage: std::mem::ManuallyDrop::new(LayoutInflaterData { context: binding, fields: Mutex::new(Fields {
            factory: fields.factory.clone(), factory2: fields.factory2.clone(),
            private_factory,
            filter: fields.filter.clone(),
            filter_map: fields.filter.as_ref().map(|_| std::collections::HashMap::new()),
            factory_set: false,
            constructor_context: None, constructor_attributes: None, temp_value: None,
        }), constructor_monitor: native_monitor_client::Monitor::new() }), }))
    }

    /// The original private FactoryMerger order: newest Activity callback before prior ones.
    /// This registration does not invoke APP code or manufacture a View.
    pub fn set_private_factory(&self, activity: ActivityFactory2Binding) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .private_factory.insert(0, activity);
    }

    /// Removes the matching inward Fragment factory when its inflater member is retired.
    /// The caller still owns the corresponding factory binding during removal.
    pub fn remove_private_factory(&self, binding: &ActivityFactory2Binding) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = fields.private_factory.iter().position(|entry| entry.0.ptr_eq(&binding.0)) {
            fields.private_factory.remove(index);
        }
    }

    /// An outward reference retains the same actual Context, never an envelope copy.
    /// Retain transports only; no callback/Rc access occurs. Cloning and last off-thread drop
    /// use the existing capability and retirement, not a new main-thread Android restriction.
    pub fn reference(self: &Arc<Self>) -> Result<LayoutInflaterReference, CallbackFailure> {
        let context = self.context.rooted()?;
        let context_object = context.retained_context()?;
        let bindings = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .private_factory.clone();
        let mut private_factories = Vec::with_capacity(bindings.len());
        for binding in &bindings { private_factories.push(binding.retain()?); }
        Ok(LayoutInflaterReference { inflater: Arc::clone(self), context, context_object,
            _private_factories: private_factories })
    }

    /// Inward SDK member of this same Context/APP graph. The actual attached
    /// Frame Context allocation keeps the weak class facet usable without
    /// retaining its outer Application back into that Application's own graph.
    pub fn resident_reference(self: &Arc<Self>, context_allocation: Reference) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(LayoutInflaterResidentReference {
            inflater: self.clone(), _context_allocation: context_allocation,
        })).cast(), sdk::retain_resident, sdk::release_resident, native_application_abi::ReferenceClass::RESIDENT_LAYOUT_INFLATER) }
    }
}

struct LayoutInflaterResidentReference {
    inflater: Arc<LayoutInflater>,
    // Last: original Frame Context allocation or its SAME inward class facet.
    // View-owned facets rely on their actual enclosing Context field sources;
    // neither form holds an outward Activity/Application root back into itself.
    _context_allocation: Reference,
}

impl LayoutInflaterResidentReference {
    unsafe fn from_borrowed_reference(reference: &Reference) -> Option<&Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::RESIDENT_LAYOUT_INFLATER) { return None; }
        Some(&*reference.as_ptr().cast::<Self>())
    }
}

/// Rooted same-object inflater reference; weak internal GC edges remain valid while borrowed.
#[derive(Clone)]
pub struct LayoutInflaterReference {
    inflater: Arc<LayoutInflater>,
    context: Arc<dyn crate::native_view::ViewContext>,
    _private_factories: Vec<Factory2Reference>,
    // Last: all inflater/factory/facade releases return before the actual
    // Context/component/image root retires. This is not merely a Weak facade.
    context_object: SharedReference,
}

impl LayoutInflaterReference {
    /// Actual View-owned mInflater, projected from a rooted getter. Retain
    /// its SAME Context facet even when the View uses another Context, but
    /// do not store this outward component root back into the View's graph.
    pub fn view_resident_reference(&self)->Reference{
        // API: M:android.view.LayoutInflater#from(android.content.Context)
        unsafe extern "C" fn retain(data:*const std::ffi::c_void){
            Arc::increment_strong_count(data.cast::<Arc<dyn crate::native_view::ViewContext>>());
        }
        // API: M:android.view.LayoutInflater#from(android.content.Context)
        unsafe extern "C" fn release(data:*const std::ffi::c_void){
            drop(Arc::from_raw(data.cast::<Arc<dyn crate::native_view::ViewContext>>()));
        }
        let facet=unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(self.context.clone())).cast(),retain,release, native_application_abi::ReferenceClass::LAYOUT_INFLATER) };
        self.inflater.resident_reference(facet)
    }
    /// Borrows the same original inflater while both its Context and factories remain rooted.
    pub fn inflater(&self) -> &Arc<LayoutInflater> { &self.inflater }
    /// Actual Context identity, not a copied theme/configuration or a new Context.
    pub fn context(&self) -> &Arc<dyn crate::native_view::ViewContext> { &self.context }

    /// One owned opaque lease to this same inflater, actual Context and factories.
    /// APP clients do not inspect the platform allocation or copy constructor state.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(self.clone())).cast(),
            sdk::retain, sdk::release, native_application_abi::ReferenceClass::LAYOUT_INFLATER) }
    }

    /// # Safety
    /// The reference is valid and live for this synchronous call. Only the original
    /// owner-issued operations are interpreted; foreign SDK objects are rejected.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::LAYOUT_INFLATER) { return None; }
        Some((*reference.as_ptr().cast::<Self>()).clone())
    }

    /// Selected original private FactoryMerger: newest first, stop at the first non-null
    /// View. The same context/attributes/parent are borrowed; the first real failure escapes.
    /// # Safety
    /// Called on the original Activity owner thread, not from an arbitrary transport holder.
    pub unsafe fn create_from_private_factory(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16],
        context: &crate::native_view::object_abi::ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<Option<InflatedViewReference>, CallbackFailure> {
        // The escaped reference keeps the old factory alive, but does not freeze the original
        // mutable private-factory slot. A later setPrivateFactory changes this same inflater.
        let factories = self.inflater.fields.lock().unwrap_or_else(|error| error.into_inner())
            .private_factory.clone();
        for factory in &factories {
            let factory = factory.retain()?;
            if let Some(view) = factory.on_create_view(parent, name, context, attributes)? {
                return Ok(Some(view));
            }
        }
        Ok(None)
    }
}
