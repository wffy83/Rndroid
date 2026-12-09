// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Fragment.java
// Copyright (C) 2010 The Android Open Source Project

//! Original Fragment fields and perform lifecycle, used by XML-created fragments.
//! The manager owns these actual objects; callbacks never execute under its lock.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::{ActivityFactory2Binding, InflatedViewBinding, InflatedViewReference, LayoutInflater};
use native_system_resources_client::XmlParserSdkView;
use crate::native_view::object_abi::ConstructorContext;
use std::sync::{Arc, Mutex, Weak};

/// Original FragmentHostCallback projection within the same Framework artifact.
/// It is not an APP ABI or a replacement Context/Activity authority.
pub trait Host: Send + Sync {
    /// Returns the same original host Handler, retaining its bound queue.
    fn handler(&self)->native_handler_runtime::Handler;
    /// Instantiates the named original declaring Fragment through this host's
    /// paired Activity constructor, preserving its allocation and failures.
    /// # Safety
    /// Use the actual host constructor Context and declaring name under their
    /// original caller contract. Retain the complete owner and independent code
    /// through construction, failure readout and foreign release RETURN.
    unsafe fn instantiate_fragment(&self,name:&[u16],context:&ConstructorContext)->Result<Arc<Fragment>,CallbackFailure>;
    /// Same actual Activity Context, rooted for this original synchronous call.
    fn context(&self) -> Result<ConstructorContext, CallbackFailure>;
    /// Original HostCallbacks.getTargetSdk, including the real Context getter.
    fn target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// Same Activity.getLayoutInflater and the original target-SDK clone branch.
    fn layout_inflater(&self) -> Result<Arc<LayoutInflater>, CallbackFailure>;
    /// Original onAttachFragment virtual, not an implicit manager registration.
    fn attach_fragment(&self, fragment: &Arc<Fragment>) -> Result<(), CallbackFailure>;
    /// Original FragmentContainer.onFindViewById for transaction-hosted views.
    fn find_container(&self, id: i32) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Original HostCallbacks.onInvalidateOptionsMenu, invoked on the Activity owner.
    fn invalidate_options_menu(&self) -> Result<(), CallbackFailure>;
    /// Original host class-loader selection for the saved View hierarchy.
    fn view_state_creator(&self) -> Option<&'static dyn crate::native_abs_saved_state::SavedStateCreator>;
    /// Original LoaderManager lookup; a missing entry still allocates the host map.
    fn start_loaders(&self, who: &[u16], start: bool) -> Result<(), CallbackFailure>;
    /// Original host LoaderManager inactivation lookup for this same nullable
    /// Fragment who; a missing entry performs no manager action.
    fn inactivate_fragment(&self,who:Option<&[u16]>)->Result<(),CallbackFailure>;
}

/// Only declaring class overrides are supplied by the resident SDK facet. An
/// absent method executes Fragment's actual superclass body, not a success stub.
pub trait Callbacks: Send + Sync {
    /// Original options-menu lifecycle override on the actual Fragment.
    /// # Safety
    /// Retain the original Fragment and each menu argument on their owner Looper.
    #[allow(private_interfaces, reason = "Menu owners stay within Framework")]
    unsafe fn options_menu(&self, fragment: &Arc<Fragment>, event: super::menu::MenuEvent<'_>)
        -> Result<(), CallbackFailure>;
    /// Original selected-item override for an options or context menu.
    /// # Safety
    /// Retain the original Fragment, item and menu on their owner Looper.
    #[allow(private_interfaces, reason = "MenuItem owner stays within Framework")]
    unsafe fn menu_item_selected(&self, fragment: &Arc<Fragment>, item: &Arc<crate::native_menu::MenuItem>,
        context: bool) -> Result<bool, CallbackFailure>;
    /// Original onTrimMemory override before child-manager dispatch.
    /// # Safety
    /// Same rooted Fragment and original lifecycle caller through callback RETURN.
    unsafe fn trim_memory(&self, fragment:&Arc<Fragment>, level:i32)->Result<(),CallbackFailure>;
    /// Independent SAME physical Fragment and declaring fields/code.
    /// Source capture never loans the MAIN payload.
    fn source(&self, fragment: &Arc<Fragment>)
        -> Result<SourceLease, CallbackFailure>;
    /// Concrete immutable class name issued by its real constructor.
    fn class_name(&self) -> &[u16];
    /// Original onInflate virtual. AttributeSet remains the same parser object.
    /// # Safety
    /// Retain the actual declaring Fragment, Context/XML and independent code
    /// on the original inflater caller through callback, failure and release.
    /// No owner field guard may span source acquisition or virtual dispatch.
    unsafe fn inflate(&self, fragment: &Arc<Fragment>, context: &ConstructorContext,
        attributes: &XmlParserSdkView) -> Result<(), CallbackFailure>;
    /// Original onAttach(Context), including the same Activity Context argument.
    /// # Safety
    /// Keep the complete Fragment and same host Context sources through this
    /// original synchronous callback, super-call check and failure release,
    /// without owner field guards spanning declaring callbacks.
    unsafe fn attach(&self, fragment: &Arc<Fragment>, context: &ConstructorContext)
        -> Result<(), CallbackFailure>;
    /// Original named lifecycle callback, dispatched by the exact SDK slot.
    /// # Safety
    /// Retain the complete declaring receiver/code and any original saved Bundle
    /// through dispatch, failure readout and foreign release RETURN. Preserve the
    /// original callback caller contract and release field guards before dispatch.
    unsafe fn lifecycle(&self, fragment: &Arc<Fragment>, event: Event,
        saved: Option<&native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure>;
    /// Original nullable onCreateView, not an automatically allocated empty View.
    /// # Safety
    /// Same receiver, inflater and nullable saved Bundle remain independently
    /// rooted through the original callback and result adoption.
    /// Invoke on the original callback owner without holding field guards.
    unsafe fn create_view(&self, fragment: &Arc<Fragment>, inflater: &Arc<LayoutInflater>,
        container: Option<&crate::native_view::ViewReference>,
        saved: Option<&native_bundle_object_client::Bundle>)
        -> Result<Option<InflatedViewReference>, CallbackFailure>;
    /// Original onViewCreated is a distinct callback after the actual View assignment.
    /// # Safety
    /// Keep the same already-assigned View, complete Fragment and nullable saved
    /// state sources through the original callback and foreign release RETURN,
    /// without a field guard spanning declaring code.
    unsafe fn view_created(&self, fragment: &Arc<Fragment>, view: &InflatedViewReference,
        saved: Option<&native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure>;
    /// Original onHiddenChanged after the Fragment View and menu state are updated.
    /// # Safety
    /// Call with the same Fragment retained on its host Looper.
    unsafe fn hidden_changed(&self, fragment: &Arc<Fragment>, hidden: bool) -> Result<(), CallbackFailure>;
}

/// Internal perform-stage discriminator; this is never transported as a new
/// Android operation or used to replace the public named lifecycle API slots.
#[derive(Clone, Copy)]
pub enum Event {
    /// Original onCreate(savedInstanceState) phase.
    Create,
    /// Original onActivityCreated(savedInstanceState) phase.
    ActivityCreated,
    /// Original onViewStateRestored(savedInstanceState) phase.
    ViewStateRestored,
    /// Original onStart phase.
    Start,
    /// Original onResume phase.
    Resume,
    /// Original onPause phase.
    Pause,
    /// Original onStop phase.
    Stop,
    /// Original onDestroyView phase.
    DestroyView,
    /// Original onDestroy phase.
    Destroy,
    /// Original onDetach phase.
    Detach
}
impl Event {
    fn method(self) -> &'static str { match self {
        Self::Create => "onCreate", Self::ActivityCreated => "onActivityCreated",
        Self::ViewStateRestored => "onViewStateRestored", Self::Start => "onStart",
        Self::Resume => "onResume", Self::Pause => "onPause", Self::Stop => "onStop",
        Self::DestroyView => "onDestroyView", Self::Destroy => "onDestroy", Self::Detach => "onDetach",
    } }
}

pub(in crate::native_fragment) struct Fields {
    pub state: i32,
    pub index: i32,
    pub who: Option<Vec<u16>>,
    pub added: bool,
    pub removing: bool,
    pub from_layout: bool,
    pub in_layout: bool,
    pub restored: bool,
    pub fragment_id: i32,
    pub container_id: i32,
    pub tag: Option<native_core_oj::native_java_lang_string::value::SharedUtf16>,
    pub hidden: bool,
    pub hidden_changed: bool,
    pub has_menu: bool,
    pub menu_visible: bool,
    pub detached: bool,
    pub retain_instance: bool,
    pub retaining: bool,
    pub called: bool,
    pub created: bool,
    pub performed_create_view: bool,
    pub loaders_started: bool,
    pub checked_loader: bool,
    pub host: Option<Weak<dyn Host>>,
    pub manager: Option<Weak<crate::native_fragment::FragmentManager>>,
    pub container: Option<crate::native_view::ViewBinding>,
    pub saved: Option<native_bundle_object_client::Bundle>,
    pub view: Option<InflatedViewBinding>,
    inflater: Option<FragmentInflater>,
    pub child_manager:Option<Arc<crate::native_fragment::FragmentManager>>,
    pub child_non_config: Option<Arc<crate::native_fragment::FragmentNonConfiguration>>,
    pub animation_info:Option<AnimationInfo>,
}

struct FragmentInflater {
    inflater: Arc<LayoutInflater>,
    factory: Option<ActivityFactory2Binding>,
}

impl Drop for FragmentInflater {
    fn drop(&mut self) {
        if let Some(factory) = &self.factory {
            self.inflater.remove_private_factory(factory);
        }
    }
}
pub(in crate::native_fragment) struct AnimationInfo{
    pub return_default:bool,pub reenter_default:bool,pub shared_return_default:bool,
    pub allow_enter_overlap:Option<bool>,pub allow_return_overlap:Option<bool>,
}
impl AnimationInfo{
    fn new()->Self{Self{return_default:true,reenter_default:true,shared_return_default:true,
        allow_enter_overlap:None,allow_return_overlap:None}}
}

/// One original Fragment allocation. APP fields/class code live in its resident
/// callback facet; an inward host edge does not keep Activity->manager->Activity.
pub struct Fragment {
    pub(in crate::native_fragment) fields: Mutex<Fields>,
    pub(super) callbacks: Arc<dyn Callbacks>,
}
impl Fragment {
    pub(super) unsafe fn inflate(self:&Arc<Self>,context:&ConstructorContext,attributes:&XmlParserSdkView)
        ->Result<(),CallbackFailure>{self.callbacks.inflate(self,context,attributes)}
    pub(super) fn child(&self)->Option<Arc<crate::native_fragment::FragmentManager>>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_manager.clone()
    }
    pub(super) fn is_retaining(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retaining
    }
    pub(super) fn declared_class(&self) -> &[u16] { self.callbacks.class_name() }

    pub(super) fn rooted_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        binding.map(|view| view.view_binding().rooted()).transpose()
    }

    pub(super) fn save_fragment_basic_state(&self)
        -> Result<Option<crate::native_bundle_object::BundleReference>, CallbackFailure> {
        // The current declaring Fragment callbacks inherit onSaveInstanceState's empty body.
        let manager = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .manager.as_ref().and_then(Weak::upgrade);
        if manager.is_some_and(|manager| !manager.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).lifecycle_callbacks.is_empty()) {
            return Err(crate::native_fragment::loader_boundary("FragmentManager onFragmentSaveInstanceState listeners"));
        }
        let child_state = self.child().map(|child| child.save_all_state()).transpose()?.flatten();
        let mut output = None;
        if let Some(child_state) = child_state {
            let bundle = crate::native_bundle_object::BundleReference::new();
            bundle.put_parcelable(Some(super::saved_state::STATE_KEY), Some(child_state))?;
            output = Some(bundle);
        }
        if let Some(view) = self.rooted_view()? {
            let states = Arc::new(Mutex::new(crate::native_sparse_array::SparseArray::new()));
            unsafe { view.allocation()?.dispatch_save_instance_state(Some(&states))?; }
            let count = states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size();
            if count != 0 {
                output.get_or_insert_with(crate::native_bundle_object::BundleReference::new)
                    .put_sparse_saved_states(Some(super::saved_state::VIEW_STATE_KEY), Some(states))?;
            }
        }
        Ok(output)
    }

    fn restore_child_fragment_state(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (saved, non_config) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.saved.clone(), fields.child_non_config.clone())
        };
        if let Some(saved) = saved {
            let bundle = unsafe { crate::native_bundle_object::BundleReference::from_owner_reference(saved.as_owner_reference()) };
            if let Some(state) = crate::native_fragment::FragmentManager::read_saved_state(&bundle)? {
                let child = if let Some(child) = self.child() { child } else { self.instantiate_child_manager()? };
                child.restore_saved_parcelable(&state, non_config.as_deref())?;
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .child_non_config.take();
                drop(retired);
                child.dispatch_create()?;
            }
        }
        Ok(())
    }

    fn restore_saved_view_state(&self) -> Result<(), CallbackFailure> {
        let saved = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).saved.clone();
        let Some(saved) = saved else { return Ok(()); };
        let Some(view) = self.rooted_view()? else { return Ok(()); };
        let creator = self.host()?.view_state_creator()
            .ok_or_else(|| crate::native_fragment::loader_boundary("Fragment host saved View state creator"))?;
        let bundle = unsafe { crate::native_bundle_object::BundleReference::from_owner_reference(saved.as_owner_reference()) };
        if let Some(states) = bundle.get_sparse_saved_states(super::saved_state::VIEW_STATE_KEY, creator)? {
            unsafe { view.allocation()?.dispatch_restore_instance_state(Some(&states))?; }
        }
        Ok(())
    }
    pub(super) fn note_state_not_saved(&self)->Result<(),CallbackFailure>{
        if let Some(child)=self.child(){child.note_state_not_saved()?;}Ok(())
    }
    pub(super) fn dispatch_added_mode(&self,method:&'static str)->Result<(),CallbackFailure>{
        // The selected QsbFragment inherits both original empty callbacks.
        if let Some(child)=self.child(){child.dispatch_added_mode(method)?;}Ok(())
    }
    pub(super) fn perform_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        // QsbFragment inherits Fragment's empty onConfigurationChanged callback.
        if let Some(child) = self.child() { child.dispatch_configuration_changed(configuration)?; }
        Ok(())
    }
    pub(super) fn perform_trim_memory(self:&Arc<Self>,level:i32)->Result<(),CallbackFailure>{
        unsafe { self.callbacks.trim_memory(self,level)?; }
        if let Some(child)=self.child(){child.dispatch_trim_memory(level)?;} Ok(())
    }
    fn child_manager(self:&Arc<Self>)->Result<Arc<crate::native_fragment::FragmentManager>,CallbackFailure>{
        if let Some(child)=self.child(){return Ok(child);}
        let child = self.instantiate_child_manager()?;
        let state=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state;
        if state>=5{child.dispatch_resume()?;}else if state>=4{child.dispatch_start()?;}
        else if state>=2{child.dispatch_activity_created()?;}else if state>=1{child.dispatch_create()?;}
        Ok(child)
    }
    fn instantiate_child_manager(self: &Arc<Self>) -> Result<Arc<crate::native_fragment::FragmentManager>, CallbackFailure> {
        let child = crate::native_fragment::FragmentManager::new();
        // Original assignment precedes attachController and its target-SDK read.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_manager = Some(child.clone());
        child.attach_child(&self.host()?, self)?;
        Ok(child)
    }
    fn layout_inflater(self:&Arc<Self>)->Result<Arc<LayoutInflater>,CallbackFailure>{
        let host=self.host()?;
        let inflater=host.layout_inflater()?;
        // onUseFragmentManagerInflaterFactory evaluates the same getter again.
        let factory = if host.target_sdk()? >= 21 {
            let child=self.child_manager()?;
            let factory = child.private_factory()?;
            inflater.set_private_factory(factory.clone());
            Some(factory)
        } else { None };
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inflater.replace(FragmentInflater { inflater: inflater.clone(), factory });
        drop(retired);
        Ok(inflater)
    }
    /// Original constructor defaults, before onInflate/attach/create. The actual
    /// declaring instance is already allocated but no derived callback runs here.
    pub fn new(callbacks: Arc<dyn Callbacks>) -> Arc<Self> {
        Arc::new(Self { callbacks, fields: Mutex::new(Fields {
            state: 0, index: -1, who: None, added: false, removing: false,
            from_layout: false, in_layout: false, restored: false,
            fragment_id: 0, container_id: 0, tag: None, hidden: false, hidden_changed: false,
            has_menu: false, menu_visible: true,
            detached: false, retain_instance: false, retaining: false, called: false, created: false,
            performed_create_view: false, loaders_started: false, checked_loader: false,
            host: None, manager: None, container: None, saved: None, view: None,
            inflater: None, child_manager: None, child_non_config: None, animation_info: None,
        }) })
    }
    pub(in crate::native_fragment) fn callback_source(self: &Arc<Self>)
        -> Result<SourceLease, CallbackFailure> {
        self.callbacks.source(self)
    }
    fn host(&self) -> Result<Arc<dyn Host>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .host.as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                &"Fragment not attached to Activity".to_utf16_vec())))
    }
    /// Original getContext null before attachment/after detach. No current-APP lookup.
    pub fn context(&self) -> Result<Option<ConstructorContext>, CallbackFailure> {
        let host = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .host.as_ref().and_then(Weak::upgrade);
        host.map(|host| host.context()).transpose()
    }
    /// Original Fragment.toString uses the concrete allocation's short class/hash
    /// and original index/id/tag, not a callback envelope's address.
    pub fn diagnostic_text(&self) -> Vec<u16> {
        let name = self.callbacks.class_name();
        let short = name.iter().rposition(|value| *value == u16::from(b'.'))
            .map_or(name, |index| &name[index + 1..]);
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut result = short.to_vec();
        result.extend(format!("{{{:x}", (self as *const Self as usize) as u32).encode_utf16());
        if fields.index >= 0 { result.extend(format!(" #{}", fields.index).encode_utf16()); }
        if fields.fragment_id != 0 { result.extend(format!(" id=0x{:x}", fields.fragment_id).encode_utf16()); }
        if let Some(tag) = &fields.tag { result.push(u16::from(b' ')); result.extend(tag.as_slice()); }
        result.push(u16::from(b'}'));
        result
    }
    fn check_super(&self, event: Event) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called { return Ok(()); }
        let mut message = "Fragment ".to_utf16_vec();
        message.extend(self.diagnostic_text());
        message.extend(format!(" did not call through to super.{}()", event.method()).encode_utf16());
        Err(super_not_called(&message))
    }
    fn callback(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        let saved = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.called = false;
            fields.saved.clone()
        };
        unsafe { self.callbacks.lifecycle(self, event, saved.as_ref()) }?;
        if matches!(event, Event::Create) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created = true;
        }
        if matches!(event,Event::Detach){
            let retired=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflater.take();drop(retired);
        }
        self.check_super(event)
    }
    /// Original superclass callback. Start/Destroy perform the original host
    /// Loader lookup even when it returns no manager; there is no fake Loader.
    pub fn super_lifecycle(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        let loader = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.called = true;
            match event {
                Event::Start if !fields.loaders_started => {
                    fields.loaders_started = true;
                    if !fields.checked_loader {
                        fields.checked_loader = true;
                        Some((fields.who.clone(), true))
                    } else { None }
                },
                Event::Destroy if !fields.checked_loader => {
                    fields.checked_loader = true;
                    Some((fields.who.clone(), fields.loaders_started))
                },
                _ => None,
            }
        };
        if let Some((who, start)) = loader {
            self.host()?.start_loaders(who.as_deref().unwrap_or(&[]), start)?;
        }
        if matches!(event,Event::Create){
            let context=self.context()?;
            let version=match context{Some(context)=>unsafe{crate::native_view::constructor_context::arguments(&context)}?.context.application_target_sdk()?,None=>0};
            if version>=24{
                self.restore_child_fragment_state()?;
                if let Some(child)=self.child(){
                    let state=child.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_state;
                    if state<1{child.dispatch_create()?;}
                }
            }
        }
        Ok(())
    }
    /// Called only on the original serialized hierarchy owner. No field lock
    /// spans APP callbacks, Resources, inflater construction or native release.
    /// # Safety
    /// Retain the complete Fragment and any present host, View or saved-state
    /// sources through the original lifecycle callbacks, failure readout and
    /// foreign release RETURN on that same serialized hierarchy owner.
    pub unsafe fn move_to(self: &Arc<Self>, next: i32) -> Result<(), CallbackFailure> {
        let (state, from_layout, in_layout) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.state, fields.from_layout, fields.in_layout)
        };
        if state <= next {
            if from_layout && !in_layout { return Ok(()); }
            if state == 0 && next > 0 {
                let host = self.host()?;
                let context = host.context()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called = false;
                self.callbacks.attach(self, &context)?;
                if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called {
                    return Err(self.super_attach_failure());
                }
                host.attach_fragment(self)?;
                self.note_state_not_saved()?;
                let created = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !fields.created { fields.state = 1; }
                    fields.created
                };
                if created {
                    self.restore_child_fragment_state()?;
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 1;
                } else {
                    self.callback(Event::Create)?;
                    // performCreate has its own getContext/getApplicationInfo read.
                    let context = self.context()?;
                    let version = match context {
                        Some(context) => crate::native_view::constructor_context::arguments(&context)?
                            .context.application_target_sdk()?,
                        None => 0,
                    };
                    if version < 24 { self.restore_child_fragment_state()?; }
                }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retaining = false;
            }
            if next >= 1 && state <= 1 { self.ensure_inflated_view()?; }
            if state < 2 && next > 1 {
                if !from_layout {
                    self.create_transaction_view()?;
                }
                self.note_state_not_saved()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 2;
                self.callback(Event::ActivityCreated)?;
                if let Some(child)=self.child(){child.dispatch_activity_created()?;}
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_some() {
                    self.restore_saved_view_state()?;
                    self.callback(Event::ViewStateRestored)?;
                }
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).saved.take();
                drop(retired);
            }
            if state < 3 && next > 2 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 3;
            }
            if state < 4 && next > 3 {
                if let Some(child)=self.child(){child.note_state_not_saved()?;child.exec_pending_actions()?;}
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 4;
                self.callback(Event::Start)?;
                if let Some(child)=self.child(){child.dispatch_start()?;}
            }
            if state < 5 && next > 4 {
                if let Some(child)=self.child(){child.note_state_not_saved()?;child.exec_pending_actions()?;}
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 5;
                self.callback(Event::Resume)?;
                if let Some(child)=self.child(){child.dispatch_resume()?;child.exec_pending_actions()?;}
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).saved.take();
                drop(retired);
            }
        } else {
            if state >= 5 && next < 5 {
                if let Some(child)=self.child(){child.dispatch_pause()?;}
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 4;
                self.callback(Event::Pause)?;
            }
            if state >= 4 && next < 4 {
                if let Some(child)=self.child(){child.dispatch_stop()?;}
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 3;
                self.callback(Event::Stop)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).loaders_started = false;
            }
            if state >= 2 && next < 2 {
                if let Some(child)=self.child(){child.dispatch_destroy_view()?;}
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = 1;
                self.callback(Event::DestroyView)?;
                let (view, container) = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.performed_create_view = false;
                    fields.in_layout = false;
                    (fields.view.take(), fields.container.take())
                };
                if let (Some(container), Some(view)) = (container, view) {
                    let container = container.rooted()?;
                    let child = view.view_binding().rooted()?;
                    let group = container.allocation()?.inherited_group()
                        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                    group.remove_view(Some(child.allocation()?), Some(&container), Some(&child))?;
                }
            }
            if state >= 1 && next < 1 {
                let retaining = self.is_retaining();
                if !retaining {
                    if let Some(child) = self.child() { child.dispatch_destroy()?; }
                }
                {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.state = 0;
                    if !retaining { fields.created = false; }
                }
                if !retaining {
                    self.callback(Event::Destroy)?;
                    // Remove the child's inflater factory before the manager's final release.
                    let (inflater, child) = {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        (fields.inflater.take(), fields.child_manager.take())
                    };
                    drop(inflater);
                    drop(child);
                }
                self.callback(Event::Detach)?;
                if retaining {
                    if let Some(child) = self.child() { child.dispatch_destroy()?; }
                }
                let (inflater, child) = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.host = None;
                    fields.manager = None;
                    (fields.inflater.take(), fields.child_manager.take())
                };
                drop(inflater);
                drop(child);
            }
        }
        Ok(())
    }
    unsafe fn ensure_inflated_view(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let saved = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.from_layout || fields.performed_create_view { return Ok(()); }
            fields.saved.clone()
        };
        let inflater = self.layout_inflater()?;
        self.note_state_not_saved()?;
        // mPerformedCreateView precedes the actual callback; failure preserves it.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).performed_create_view = true;
        let view = self.callbacks.create_view(self, &inflater, None, saved.as_ref())?;
        let binding = view.as_ref().map(|view| view.inward_binding()).transpose()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view = binding;
        if let Some(view) = &view {
            let native=crate::native_view::ViewReference::from_borrowed_reference(view.borrowed_reference())
                .ok_or_else(||crate::native_fragment::loader_boundary("Fragment original inflated View"))?;
            native.view().set_save_from_parent_enabled(false)?;
            let hidden = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hidden;
            if hidden { native.view().set_visibility(8)?; }
            self.callbacks.view_created(self, view, saved.as_ref())?;
        }
        Ok(())
    }

    unsafe fn create_transaction_view(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (container_id, restored, saved) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.performed_create_view { return Ok(()); }
            (fields.container_id, fields.restored, fields.saved.clone())
        };
        let container = if container_id == 0 { None } else {
            if container_id == -1 {
                let mut message = "Cannot create fragment ".to_utf16_vec();
                message.extend(self.diagnostic_text());
                message.extend(" for a container view with no id".encode_utf16());
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            let manager = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .manager.as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let container = manager.find_transaction_container(container_id)?;
            if container.is_none() && !restored {
                let message = format!("No view found for id 0x{container_id:x} for fragment ");
                let mut message = message.to_utf16_vec();
                message.extend(self.diagnostic_text());
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            container
        };
        let group = container.as_ref().map(|value| {
            value.allocation()?.inherited_group()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
        }).transpose()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.container = container.as_ref().map(crate::native_view::ViewReference::inward_binding);
        }
        let inflater = self.layout_inflater()?;
        self.note_state_not_saved()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .performed_create_view = true;
        let view = self.callbacks.create_view(self, &inflater, container.as_ref(), saved.as_ref())?;
        let binding = view.as_ref().map(|view| view.inward_binding()).transpose()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view = binding;
        if let Some(view) = view {
            let child = crate::native_view::ViewReference::acquire_from_reference(view.borrowed_reference())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            child.view().set_save_from_parent_enabled(false)?;
            if let Some(group) = group {
                group.add_view_default(Some(child.allocation()?))?;
            }
            let hidden = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hidden;
            if hidden { child.view().set_visibility(8)?; }
            self.callbacks.view_created(self, &view, saved.as_ref())?;
        }
        Ok(())
    }

    pub(super) fn init_state(&self){
        let (who,tag,child,child_non_config,host)={
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.index= -1;let who=fields.who.take();fields.added=false;fields.removing=false;
            fields.from_layout=false;fields.in_layout=false;fields.restored=false;
            let child=fields.child_manager.take();
            let child_non_config=fields.child_non_config.take();
            let host=fields.host.take();
            fields.fragment_id=0;fields.container_id=0;let tag=fields.tag.take();
            fields.hidden=false;fields.hidden_changed=false;fields.detached=false;fields.retaining=false;fields.manager=None;
            fields.loaders_started=false;fields.checked_loader=false;(who,tag,child,child_non_config,host)
        };drop(who);drop(tag);drop(child);drop(child_non_config);drop(host);
    }
    fn super_attach_failure(&self) -> CallbackFailure {
        let mut message = "Fragment ".to_utf16_vec();
        message.extend(self.diagnostic_text());
        message.extend(" did not call through to super.onAttach()".encode_utf16());
        super_not_called(&message)
    }
    /// Original superclass onAttach(Context)/onAttach(Activity) final flag.
    pub fn super_attach(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called = true;
    }
    /// Original inherited onInflate(Context,attrs,saved) for the reached QSB
    /// declaration. Only actual nonzero Transition resources need that owner;
    /// the null/default values and the lazy AnimationInfo remain real fields.
    /// # Safety
    /// The same allocated Fragment and borrowed Context/XML sources remain live
    /// on the original inflater caller through TypedArray access, failure and
    /// release. No field guard may span Context/Resources operations.
    pub unsafe fn super_inflate(&self,context:&ConstructorContext,attributes:&XmlParserSdkView)
        ->Result<(),CallbackFailure>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called=true;
        let active=crate::native_view::constructor_context::arguments(context)?;
        let theme=active.context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=native_system_resources_client::XmlResourceParser::from_sdk_view(attributes.clone())
            .map_err(|_|crate::native_fragment::loader_boundary("Fragment same XmlBlock attributes"))?;
        let mut values=theme.obtain_styled_attributes_xml_classified(&mut parser,&crate::native_fragment::r::FRAGMENT,0,0)?;
        let transition=|index|->Result<(),CallbackFailure>{
            let id=values.get_resource_id_classified(index,0)?;
            if id!=0&&id!=crate::native_fragment::r::TRANSITION_NO_TRANSITION as i32{
                return Err(crate::native_fragment::loader_boundary("Fragment selected TransitionInflater.inflateTransition"));
            }
            Ok(())
        };
        // getReturn/getReenter/getSharedReturn resolve the default sentinel to
        // the null current enter/exit value, so loadTransition does NOT read
        // their attributes. Their setters still commit null in AnimationInfo.
        transition(crate::native_fragment::r::FRAGMENT_FRAGMENTENTERTRANSITION)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_info.get_or_insert_with(AnimationInfo::new).return_default=false;
        transition(crate::native_fragment::r::FRAGMENT_FRAGMENTEXITTRANSITION)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_info.as_mut().expect("return setter allocated").reenter_default=false;
        transition(crate::native_fragment::r::FRAGMENT_FRAGMENTSHAREDELEMENTENTERTRANSITION)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_info.as_mut().expect("return setter allocated").shared_return_default=false;
        let enter=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_info.as_ref().and_then(|value|value.allow_enter_overlap);
        if enter.is_none(){
            let value=values.get_boolean_classified(crate::native_fragment::r::FRAGMENT_FRAGMENTALLOWENTERTRANSITIONOVERLAP,true)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .animation_info.as_mut().expect("return setter allocated").allow_enter_overlap=Some(value);
        }
        let returned=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_info.as_ref().and_then(|value|value.allow_return_overlap);
        if returned.is_none(){
            let value=values.get_boolean_classified(crate::native_fragment::r::FRAGMENT_FRAGMENTALLOWRETURNTRANSITIONOVERLAP,true)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .animation_info.as_mut().expect("return setter allocated").allow_return_overlap=Some(value);
        }
        values.recycle_classified()?;
        // Same attached Activity is non-null on this XML path. The deprecated
        // Activity overload is the real Fragment body and sets mCalled again.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called=false;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).called=true;
        Ok(())
    }
}

fn super_not_called(message: &[u16]) -> CallbackFailure {
    crate::native_os_exceptions::super_not_called_exception::SuperNotCalledException::with_message(
        Some(&message))
        .map(|exception| exception.into_failure())
        .unwrap_or_else(|failure| failure)
}
