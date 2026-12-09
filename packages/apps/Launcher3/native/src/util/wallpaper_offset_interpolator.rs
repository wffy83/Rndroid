// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Workspace wallpaper scrolling, its UI-helper Handler and receiver.
//! Message.obj is the SAME nullable IBinder; every accepted message owns an
//! independent complete Activity source, not a typed payload or APP-only token.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{util::{looper_executor::Runnable,simple_broadcast_receiver::SimpleBroadcastReceiver},
    workspace::Workspace};
use native_activity_client::ActivitySource;
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure,Handler};
use native_message_client::{handler_with_dispatch, HandlerSubclass, Message};
use native_view_client::{OwnedView, TypedView, ViewWeak};
use native_wallpaper_manager_client::WallpaperManagerBinding;
use std::sync::{Arc,Mutex,Weak,atomic::{AtomicBool,AtomicI32,Ordering}};

const START:i32=1;const UPDATE:i32=2;const APPLY:i32=3;const PARALLAX:i32=4;const JUMP:i32=5;
const HANDLER_NAME:&str="com.android.launcher3.util.WallpaperOffsetInterpolator$OffsetHandler";
pub struct WallpaperOffsetClassFields{temp:[AtomicI32;2]}
impl WallpaperOffsetClassFields{
    pub fn new()->Self{Self{temp:[AtomicI32::new(0),AtomicI32::new(0)]}}
}
pub struct WallpaperOffsetInterpolator{
    // Original field initializer constructs the receiver before constructor assignments.
    receiver:SimpleBroadcastReceiver,
    workspace:Mutex<Option<ViewWeak<Workspace>>>,is_rtl:AtomicBool,
    handler:Mutex<Option<Handler>>,registered:Mutex<bool>,window_token:Mutex<Option<binder::SpIBinder>>,
    wallpaper_is_live:AtomicBool,locked:AtomicBool,num_screens:AtomicI32,
    application:InwardApplicationContext,
    same:Weak<Self>,
}
impl WallpaperOffsetInterpolator{
    pub fn new(workspace: &TypedView<'_, '_, Workspace>, application: &InwardApplicationContext,
        activity: ActivitySource)->Result<Arc<Self>,CallbackFailure>{
        let this=Arc::new_cyclic(|weak|Self{
            receiver:SimpleBroadcastReceiver::new_with_outward_reference(weak.clone(),
                Self::received_wallpaper_change,application.source_binding(),Self::outward),
            workspace:Mutex::new(None),is_rtl:AtomicBool::new(false),handler:Mutex::new(None),
            registered:Mutex::new(false),window_token:Mutex::new(None),wallpaper_is_live:AtomicBool::new(false),
            locked:AtomicBool::new(false),num_screens:AtomicI32::new(0),application:application.clone(),same:weak.clone(),
        });
        let binding = workspace.downgrade()?;
        *this.workspace.lock().unwrap() = Some(binding);
        let workspace = workspace.view();
        let resources=workspace.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.is_rtl.store(crate::utilities::Utilities::is_rtl(&resources)?,Ordering::Relaxed);
        let context=workspace.context()?;
        let handler = OffsetHandler::construct(&context, application, activity)?;
        *this.handler.lock().unwrap()=Some(handler);
        this.receiver.bind_source(application.source_binding())?;
        Ok(this)
    }
    fn handler(&self)->Result<Handler,CallbackFailure>{
        self.handler.lock().unwrap().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn workspace_metadata(&self)->Result<ViewWeak<Workspace>,CallbackFailure>{
        self.workspace.lock().unwrap().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn outward(&self)->Result<Reference,CallbackFailure>{
        // Only resident source metadata is promoted here; no APP Rc is read.
        Ok(self.workspace_metadata()?.rooted()?.view().as_reference().clone())
    }
    fn workspace(&self) -> Result<OwnedView<Workspace>, CallbackFailure> {
        self.workspace_metadata()?.upgrade_on_owner()
    }
    pub fn set_lock_to_default_page(&self,locked:bool){self.locked.store(locked,Ordering::Relaxed);}
    pub fn is_locked_to_default_page(&self)->bool{self.locked.load(Ordering::Relaxed)}
    fn num_pages_excluding_empty(&self)->Result<i32,CallbackFailure>{
        let workspace = self.workspace()?;
        let count = workspace.view().child_count()?;
        if count >= 4 && workspace.fields().has_extra_empty_screens(workspace.view())? {
            Ok(count.wrapping_sub(workspace.fields().panel_count()?))
        } else {
            Ok(count)
        }
    }
    fn num_scrollable_screens(&self)->Result<i32,CallbackFailure>{
        let pages=self.num_pages_excluding_empty()? as f32;
        let panels=self.workspace()?.fields().panel_count()? as f32;
        Ok(native_java_math_sdk::ceil(f64::from(pages/panels)) as i32)
    }
    fn offset_for_scroll(&self,scroll:i32,screens:i32)->Result<(),CallbackFailure>{
        let fields=crate::image::class_fields()?;
        let temp=&fields.wallpaper_offset_fields.temp;
        temp[1].store(1,Ordering::Relaxed);
        let rtl=self.is_rtl.load(Ordering::Relaxed);
        if self.locked.load(Ordering::Relaxed)||screens<=1{
            temp[0].store(i32::from(rtl),Ordering::Relaxed);return Ok(());
        }
        let parallax=if self.wallpaper_is_live.load(Ordering::Relaxed){screens}else{4.max(screens)};
        let end=self.num_pages_excluding_empty()?.wrapping_sub(1);
        let workspace = self.workspace()?;
        let view = workspace.view();
        let paged = &workspace.fields().paged;
        let left = paged.scroll_for_page(view, if rtl { end } else { 0 })?;
        let right = paged.scroll_for_page(view, if rtl { 0 } else { end })?;
        let range = right.wrapping_sub(left);
        if range <= 0 {
            temp[0].store(0, Ordering::Relaxed);
            return Ok(());
        }
        let adjusted = scroll.wrapping_sub(left)
            .wrapping_sub(paged.layout_transition_offset_for_page(view, 0)?).max(0).min(range);
        let denominator = parallax.wrapping_sub(1).wrapping_mul(range);
        temp[1].store(denominator, Ordering::Relaxed);
        let rtl_offset = if rtl {
            denominator.wrapping_sub(screens.wrapping_sub(1).wrapping_mul(range))
        } else {
            0
        };
        temp[0].store(rtl_offset.wrapping_add(adjusted.wrapping_mul(screens.wrapping_sub(1))), Ordering::Relaxed);
        Ok(())
    }
    pub fn wallpaper_offset_for_scroll(&self,scroll:i32)->Result<f32,CallbackFailure>{
        self.offset_for_scroll(scroll,self.num_scrollable_screens()?)?;
        let fields=crate::image::class_fields()?;let temp=&fields.wallpaper_offset_fields.temp;
        Ok(temp[0].load(Ordering::Relaxed) as f32/temp[1].load(Ordering::Relaxed) as f32)
    }
    pub fn sync_with_scroll(&self)->Result<(),CallbackFailure>{
        let screens=self.num_scrollable_screens()?;
        let scroll=self.workspace()?.view().scroll()?[0];
        self.offset_for_scroll(scroll,screens)?;
        let fields=crate::image::class_fields()?;let temp=&fields.wallpaper_offset_fields.temp;
        let token=self.window_token.lock().unwrap().clone();
        let handler=self.handler()?;
        let message=obtain(&handler,UPDATE,temp[0].load(Ordering::Relaxed),temp[1].load(Ordering::Relaxed),token.as_ref());
        let old=self.num_screens.load(Ordering::Relaxed);
        if screens!=old{
            if old>0{message.set_what(START);}
            self.num_screens.store(screens,Ordering::Relaxed);self.update_offset(None)?;
        }
        let source=self.outward()?;let _accepted=message.send_to_handler_with_source(&handler,&source)?;Ok(())
    }
    pub fn pages_for_parallax(&self)->i32{
        let screens=self.num_screens.load(Ordering::Relaxed);
        if self.wallpaper_is_live.load(Ordering::Relaxed){screens}else{4.max(screens)}
    }
    fn update_offset(&self, accepted_source: Option<&Reference>) -> Result<(), CallbackFailure> {
        let token=self.window_token.lock().unwrap().clone();let handler=self.handler()?;
        let message=obtain(&handler,PARALLAX,self.pages_for_parallax(),0,token.as_ref());
        let owned;
        let source = match accepted_source {
            Some(source) => source,
            None => { owned = self.outward()?; &owned }
        };
        let _accepted = message.send_to_handler_with_source(&handler, source)?;
        Ok(())
    }
    pub fn jump_to_final(&self)->Result<(),CallbackFailure>{
        let token=self.window_token.lock().unwrap().clone();let handler=self.handler()?;
        let message=obtain(&handler,JUMP,0,0,token.as_ref());
        let source=self.outward()?;let _accepted=message.send_to_handler_with_source(&handler,&source)?;Ok(())
    }
    pub fn set_window_token(self:&Arc<Self>,token:Option<binder::SpIBinder>)->Result<(),CallbackFailure>{
        let nonnull=token.is_some();let old=std::mem::replace(&mut*self.window_token.lock().unwrap(),token);drop(old);
        let registered=*self.registered.lock().unwrap();
        if !nonnull&&registered{
            let root=self.workspace_metadata()?.rooted()?;let context=root.view().context()?;
            self.receiver.unregister_receiver_safely(&context)?;*self.registered.lock().unwrap()=false;
        }else if nonnull&&!registered{
            let root=self.workspace_metadata()?.rooted()?;let context=root.view().context()?;
            self.receiver.register(&context,&["android.intent.action.WALLPAPER_CHANGED"])?;
            self.on_wallpaper_changed()?;*self.registered.lock().unwrap()=true;
        }Ok(())
    }
    fn received_wallpaper_change(this:&Self,_intent:&native_context_sdk::Intent)->Result<(),CallbackFailure>{
        // Receiver registration's independent outward View root retains the
        // same Workspace->Offset field before this weak self member is used.
        this.on_wallpaper_changed()
    }
    fn on_wallpaper_changed(&self)->Result<(),CallbackFailure>{
        let root = self.workspace_metadata()?.rooted()?;
        let workspace = root.view().callback_source();
        let this_source=self.application.clone();
        // Capture the actual original Offset object through its Workspace
        // field on MAIN; the worker body never borrows a UI Rc or invokes one.
        let this=self.same.upgrade().ok_or_else(||crate::boundary("original Workspace field retired its WallpaperOffsetInterpolator"))?;
        let task=Runnable::new(move||{
            let context = workspace.context()?;
            let manager=context.wallpaper_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            this.wallpaper_is_live.store(manager.has_wallpaper_info()?,Ordering::Relaxed);
            this.update_offset(Some(workspace.retained_reference()))
        });
        crate::image::class_fields()?.executors(&this_source)?.ui_helper.execute(task, &root.shared_callback_source())
    }
}

fn obtain(handler:&Handler,what:i32,arg1:i32,arg2:i32,token:Option<&binder::SpIBinder>)->Message{
    let message=Message::obtain();message.set_target(Some(handler));message.set_what(what);
    message.set_arg1(arg1);message.set_arg2(arg2);message.set_binder_object(token);message
}
struct HandlerState{current:f32,animating:bool,start_time:i64,start_offset:f32,final_offset:f32,offset_x:f32}
struct OffsetHandler{
    state:Mutex<HandlerState>,manager:Mutex<Option<WallpaperManagerBinding>>,
    interpolator:Mutex<Option<native_interpolator_client::Interpolator>>,activity:ActivitySource,
}
impl OffsetHandler{
    fn construct(context:&native_view_client::ConstructorContext,application:&InwardApplicationContext,
        activity:ActivitySource)->Result<Handler,CallbackFailure>{
        let fields=Arc::new(Self{state:Mutex::new(HandlerState{current:0.,animating:false,start_time:0,
            start_offset:0.,final_offset:0.,offset_x:0.}),manager:Mutex::new(None),
            interpolator:Mutex::new(None),activity});
        let queue=crate::image::class_fields()?.executors(application)?.ui_helper.queue();
        let handler = handler_with_dispatch(Some(&queue), fields.clone(), application.source_binding().weak_owner())?;
        fields.state.lock().unwrap().current=0.5;
        *fields.interpolator.lock().unwrap()=Some(crate::image::class_fields()?.interpolator_fields.deaccel_1_5());
        let manager=context.wallpaper_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        *fields.manager.lock().unwrap()=Some(manager.into_inward_binding());Ok(handler)
    }
    fn manager(&self) -> Result<native_wallpaper_manager_client::ContextWallpaperManager, CallbackFailure> {
        let binding = self.manager.lock().unwrap().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        binding.rooted()
    }
    fn set_offset_safely(&self,manager:&native_wallpaper_manager_client::ContextWallpaperManager,
        token:&binder::SpIBinder)->Result<(),CallbackFailure>{
        let current=self.state.lock().unwrap().current;
        match manager.set_wallpaper_offsets(Some(token),current,0.5){
            Ok(())=>Ok(()),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,native_throwable_sdk::CatchMembership::IllegalArgument)=>{
                let mut text="Error updating wallpaper offset: ".to_utf16_vec();
                text.extend(native_throwable_sdk::callback_failure_to_string(&original)?);
                native_log_output::error_nullable(native_log_output::MAIN,
                    Some(&"WPOffsetInterpolator".to_utf16_vec()),Some(&text))?;Ok(())
            },Err(original)=>Err(original),
        }
    }
    fn handle(&self,message:&Message)->Result<(),CallbackFailure>{
        let token=message.binder_object()?;let Some(token)=token else{return Ok(());};
        let scalar=message.scalars();let root=self.activity.rooted()?;let manager = self.manager()?;
        match scalar.what{
            START|UPDATE|APPLY=>{
                if scalar.what==START{
                    let mut state=self.state.lock().unwrap();state.animating=true;
                    state.start_offset=state.current;state.start_time=scalar.when;
                }
                if scalar.what==START||scalar.what==UPDATE{
                    self.state.lock().unwrap().final_offset=scalar.arg1 as f32/scalar.arg2 as f32;
                }
                let (old,animating,start,start_offset,final_offset)={let state=self.state.lock().unwrap();
                    (state.current,state.animating,state.start_time,state.start_offset,state.final_offset)};
                let (current,animating)=if animating{
                    let elapsed=native_system_clock_client::uptime_millis().wrapping_sub(start);
                    let t=elapsed as f32/250.0;
                    let curve=self.interpolator.lock().unwrap().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    (start_offset+(final_offset-start_offset)*curve.get_interpolation(t),elapsed<250)
                }else{(final_offset,false)};
                {let mut state=self.state.lock().unwrap();state.current=current;state.animating=animating;}
                if !same_float(current,old){
                    self.set_offset_safely(&manager,&token)?;
                    let x=self.state.lock().unwrap().offset_x;manager.set_wallpaper_offset_steps(x,1.)?;
                }
                if self.state.lock().unwrap().animating{
                    let handler=message.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let next=obtain(&handler,APPLY,0,0,Some(&token));
                    let _accepted=next.send_to_handler_with_source(&handler,&root)?;
                }Ok(())
            },
            PARALLAX=>{let x=1.0/scalar.arg1.wrapping_sub(1) as f32;
                self.state.lock().unwrap().offset_x=x;manager.set_wallpaper_offset_steps(x,1.)},
            JUMP=>{
                let (old,final_offset)={let state=self.state.lock().unwrap();(state.current,state.final_offset)};
                if !same_float(old,final_offset){self.state.lock().unwrap().current=final_offset;self.set_offset_safely(&manager,&token)?;}
                self.state.lock().unwrap().animating=false;Ok(())
            },_=>Ok(()),
        }
    }
}
fn same_float(left:f32,right:f32)->bool{
    let bits=|value:f32|if value.is_nan(){0x7fc0_0000}else{value.to_bits()};bits(left)==bits(right)
}
impl HandlerSubclass for OffsetHandler {
    const CLASS_NAME: &'static str = HANDLER_NAME;

    fn handle_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        self.handle(message)
    }
}
