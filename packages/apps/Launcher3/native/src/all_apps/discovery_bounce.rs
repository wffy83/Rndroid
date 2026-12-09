// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DiscoveryBounce gates/delayed construction, actual inflated Animator,
//! View lifecycle and close. There is no APP animation evaluator or weak-target
//! policy: one constructor-created Wrapper has finite Native payload backing.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{abstract_floating_view::{AbstractFloatingView, FloatingViewCallbacks, FLOATING_VIEW},
    launcher::Launcher, launcher_state::LauncherState,
    statemanager::state_manager::{StateListener, StateListenerBody}};
use native_handler_runtime::{RunnableAction, CallbackFailure, CallbackToken, Handler};
use native_value_animator_client::{FloatProperty, InflatedAnimator};
use native_view_client::{ScopedViewResult, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult, ViewWeak};
use once_cell::unsync::OnceCell;
use std::{cell::RefCell,rc::{Rc,Weak}};

pub struct DiscoveryBounce{
    base:AbstractFloatingView,view:OnceCell<ViewWeak<DiscoveryBounce>>,
    activity:RefCell<Weak<Launcher>>,animation:RefCell<Option<InflatedAnimator>>,
    state_listener:RefCell<Option<Rc<StateListener>>>,
    // Only a language-mechanism backing anchor for this one original `new
    // VerticalProgressWrapper(...)` expression. ObjectAnimator target stays weak;
    // close/end never take this member. No full View/Activity root is stored.
    backing:RefCell<Option<Rc<VerticalProgressWrapper>>>,
}
static CLASS: ViewClass<DiscoveryBounce> = ViewClass::new();
static FLOATING_CALLBACKS: FloatingViewCallbacks = FloatingViewCallbacks {
    is_open: |result| with_result(result, |this, _| Ok(this.base.is_open())),
    matches_type: |result, mask| with_result(result, |_, _| Ok(mask & (1 << 6) != 0)),
    close: |result, animate| with_result(result, |this, view| {
        this.base.close(animate, |animate| this.handle_close(view, animate))
    }),
    can_handle_back: |result| with_result(result, |this, view| this.can_handle_back(view)),
    can_intercept_system_gesture_region: |result| with_result(result, |_, _| Ok(false)),
    intercept_touch: |result, _| with_result(result, |this, view| {
        this.handle_close(view, false)?;
        Ok(false)
    }),
    touch: |result, _| with_result(result, |_, _| Ok(false)),
};

struct DiscoveryCallbacks;
impl ViewOverrides<DiscoveryBounce> for DiscoveryCallbacks {
    const CALLBACKS: ViewCallbacks<DiscoveryBounce> = ViewCallbacks {
        on_attached_to_window: Some(attached),
        on_detached_from_window: Some(detached),
        ..ViewCallbacks::INHERITED
    };
}

impl DiscoveryBounce {
    const NAME: &'static str = "com.android.launcher3.allapps.DiscoveryBounce";

    pub fn show_for_home_if_needed(launcher:&Rc<Launcher>)->Result<(),CallbackFailure>{unsafe{
        Self::show_if_needed(launcher,true)
    }}
    unsafe fn show_if_needed(launcher:&Rc<Launcher>,with_delay:bool)->Result<(),CallbackFailure>{
        // Local prefs evaluation precedes the first gate. Its nullable result
        // is not dereferenced when the original state short-circuits first.
        let prefs=launcher.onboarding_prefs();
        if !launcher.is_in_state(LauncherState::Normal)?{return Ok(());}
        let prefs=prefs.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if prefs.get_boolean(crate::util::onboarding_prefs::HOME_BOUNCE_SEEN)?
            ||launcher.top_open_floating_view(crate::abstract_floating_view::TYPE_ALL)?.is_some(){return Ok(());}
        let users=launcher.base.user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if users.is_demo_user()?||crate::utilities::Utilities::is_running_in_test_harness()?{return Ok(());}
        if with_delay{
            let handler=Handler::new_current()?;
            let source = launcher.activity_source()?.rooted_shared()?;
            let delayed = Rc::new(Delayed { launcher: launcher.clone() });
            let _accepted = handler.post_delayed_local(delayed, CallbackToken::new(), 450, &source)?;
            return Ok(());
        }
        let _reached=prefs.increment_event_count(crate::util::onboarding_prefs::HOME_BOUNCE_COUNT)?;
        let bounce=Self::construct(launcher)?;
        with_result(&bounce,|body,view|{body.base.set_open(true);
            body.activity()?.drag_layer()?.rooted()?.view().add_view_default(Some(view))})
    }
    fn construct(launcher: &Rc<Launcher>) -> Result<ViewResult, CallbackFailure> {
        let context = launcher.base.constructor_context()?;
        let fields = Self {
            base: AbstractFloatingView::new(),
            view: OnceCell::new(),
            activity: RefCell::new(Weak::new()),
            animation: RefCell::new(None),
            state_listener: RefCell::new(None),
            backing: RefCell::new(None),
        };
        let declaration = CLASS.declare::<DiscoveryCallbacks>(fields, Self::NAME)
            .with_interfaces(&FLOATING_VIEW, &FLOATING_CALLBACKS);
        let result = native_linear_layout_client::LinearLayout::new_subclass(
            &context, None, &Self::NAME.to_utf16_vec(), declaration,
        )?;
        let view = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = view.fields();
        let original = view.downgrade()?;
        this.view.set(original.clone()).unwrap_or_else(|_| unreachable!("fresh DiscoveryBounce view"));
        // Original instance-field initializer precedes the constructor body's
        // mLauncher assignment/loadAnimator, and registers only at its last line.
        let listener=StateListener::new(BounceStateListener{view:original.clone()},launcher.activity_source()?);
        let old=this.state_listener.replace(Some(listener.clone()));drop(old);
        let old=this.activity.replace(Rc::downgrade(launcher));drop(old);
        let animation=native_value_animator_client::load_animator(&context,crate::r::ANIMATOR_DISCOVERY_BOUNCE)?;
        let old=this.animation.replace(animation);drop(old);
        // Original field assignment occurs even for a legal null Animator;
        // its following setTarget invocation is where null is dereferenced.
        let animation=this.animation.borrow().clone();
        let hotseat=launcher.hotseat().map(|hotseat|hotseat.rooted()).transpose()?;
        let layer=launcher.drag_layer()?.rooted()?;let bounds=layer.view().bounds()?;
        let wrapper=VerticalProgressWrapper::new(hotseat,bounds[3].wrapping_sub(bounds[1])as f32);
        let old=this.backing.replace(Some(wrapper.clone()));drop(old);
        let animation=animation.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animation.set_float_target(Some(&VerticalProgressWrapper::descriptor(&wrapper)))?;
        let close:Rc<dyn crate::anim::animator_listeners::EndConsumer>=Rc::new(CloseCallback{view:original});
        let end = crate::anim::animator_listeners::for_end_callback(close);
        animation.as_value_animator().add_listener(end)?;
        launcher.state_manager()?.add_state_listener(&listener)?;
        drop(view);
        Ok(result)
    }
    fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{self.activity.borrow().upgrade()
        .ok_or_else(||crate::boundary("DiscoveryBounce lost its actual Activity source"))}
    fn animation(&self)->Result<InflatedAnimator,CallbackFailure>{self.animation.borrow().clone()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn handle_close(&self,view:&View,_animate:bool)->Result<(),CallbackFailure>{
        if self.base.is_open(){
            self.base.set_open(false);
            let activity=self.activity()?;
            activity.drag_layer()?.rooted()?.view().remove_view(Some(view))?;
            let hotseat=activity.hotseat();
            let translation=activity.state_manager()?.state().hotseat_scale_and_translation(&activity)?[2];
            hotseat.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?.view().set_translation_y(translation)?;
            let listener=self.state_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            activity.state_manager()?.remove_state_listener(&listener)?;
        }Ok(())
    }
    pub fn can_handle_back(&self,view:&View)->Result<bool,CallbackFailure>{
        self.base.close(false,|animate|self.handle_close(view,animate))?;Ok(false)
    }
}
fn with_result<R>(
    result: &ScopedViewResult<'_>,
    call: impl FnOnce(&DiscoveryBounce, &View) -> Result<R, CallbackFailure>,
) -> Result<R, CallbackFailure> {
    let view = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    call(view.fields(), view.view())
}

fn with_view<R>(view: &ViewWeak<DiscoveryBounce>,
    call: impl FnOnce(&DiscoveryBounce, &View) -> Result<R, CallbackFailure>)
    -> Result<R, CallbackFailure> {
    let result = view.rooted()?;
    with_result(&result, call)
}

struct BounceStateListener{view:ViewWeak<DiscoveryBounce>}
impl StateListenerBody for BounceStateListener{
    fn start(&self,_same:&Rc<StateListener>,_state:LauncherState)->Result<(),CallbackFailure>{with_view(&self.view,|body,view|body.handle_close(view,false))}
}
struct CloseCallback{view:ViewWeak<DiscoveryBounce>}
impl crate::anim::animator_listeners::EndConsumer for CloseCallback{
    fn accept(&self,value:bool)->Result<(),CallbackFailure>{with_view(&self.view,|body,view|body.handle_close(view,value))}
}

fn attached(receiver: ViewCallback<'_, DiscoveryBounce>) -> Result<(), CallbackFailure> {
    let body = receiver.fields();
    receiver.view().on_attached_to_window_super()?;
    let root = body.view.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .upgrade(&receiver.owner())?;
    let activity = body.activity()?;
    let source = activity.application_context().source_binding();
    body.animation()?.as_value_animator().start(root.view().as_reference(), source)
}

fn detached(receiver: ViewCallback<'_, DiscoveryBounce>) -> Result<(), CallbackFailure> {
    receiver.view().on_detached_from_window_super()?;
    let animation = receiver.fields().animation()?.as_value_animator();
    if animation.is_running()? { animation.end()?; }
    Ok(())
}

// Strong sibling member in the same Launcher object group. A full outward
// View here would retain the Activity through its Context, including when the
// accepted 450ms callback constructs this bounce after onDestroy on a detached
// DragLayer. Property calls take their own physical root under the original
// animation/callback source; the resident wrapper keeps no Activity root.
struct VerticalProgressWrapper{view:Option<ViewMember>,limit:f32}
impl VerticalProgressWrapper{
    /// The original Hotseat stays held as a member of the bounce owner.
    fn new(view:Option<ViewResult>,limit:f32)->Rc<Self>{
        Rc::new(Self{view:view.map(|view|view.into_member()),limit})
    }
    fn view(&self) -> Result<ViewResult, CallbackFailure> {
        self.view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()
    }
    fn descriptor(same: &Rc<Self>) -> FloatProperty<'static> {
        static NAME:[u16;8]=[112,114,111,103,114,101,115,115];
        let weak = Rc::downgrade(same);
        FloatProperty::from_rc_target(Some(&NAME), Rc::as_ptr(same) as usize,
            move || Ok(weak.upgrade()),
            |target| Ok(1.0 + target.view()?.view().translation_y()? / target.limit),
            |target, value| target.view()?.view().set_translation_y(target.limit * (value - 1.0)))
    }
}
struct Delayed { launcher: Rc<Launcher> }

impl RunnableAction for Delayed {
    fn run(&self) -> Result<(), CallbackFailure> {
        unsafe { DiscoveryBounce::show_if_needed(&self.launcher, false) }
    }
}
