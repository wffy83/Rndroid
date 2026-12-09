// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/transition/Transitions.java
// Copyright (C) 2021 The Android Open Source Project

//! Original eager Transitions constructor/onInit, sharing the actual WM providers.
use crate::{default_transition_handler::DefaultTransitionHandler,display_controller::DisplayController,
    handler_executor::{HandlerExecutor,Runnable},remote_transition_handler::RemoteTransitionHandler,
    root_task_display_area_organizer::RootTaskDisplayAreaOrganizer,
    shell_command_handler::{CommandAction,ShellCommandHandler},
    shell_controller::{ExternalInterfaceBinder,ShellController},shell_init::ShellInit,
    shell_protolog::ShellProtoLog,transaction_pool::TransactionPool,transition_class::ClassFields,
    shell_task_organizer::ShellTaskOrganizer,
    transition_tracer::Tracer};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,Error};
use native_context_content_sdk::{ContentObserverChange,ContentUri,NativeContentObserverTransport};
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::{CallbackFailure,Handler};
use native_print_writer_output_sdk::PrintWriter;
use native_remote_transition_client::{RemoteTransition, TransitionFilter};
use native_shell_transitions_wire as wire;
use native_surface_control_sdk::Transaction;
use native_transition_player_sdk::{
    PlayerDeclaration, TransactionCallback, TransitionInfo, TransitionPlayer, TransitionRequestInfo,
    WindowOrganizer,
};
use binder::{SpIBinder, unstable_api::{AIBinder, new_spibinder}};
use once_cell::sync::OnceCell;
use std::{ffi::c_void,sync::{Arc,Mutex,MutexGuard,Weak}};
mod resources{include!(concat!(env!("OUT_DIR"),"/transitions_resource_ids.rs"));}
#[path = "transition_queue.rs"]
mod transition_queue;
const KEY:&str="extra_shell_shell_transitions";
/// Handler completion on Shell MAIN. The handler must release its surfaces before calling it.
pub type TransitionFinish = Arc<dyn Fn(Option<WindowContainerTransaction>, Option<TransactionCallback>)
    -> Result<(), CallbackFailure> + Send + Sync>;

/// Shell handlers run in reverse registration order, with the request handler offered playback first.
pub trait TransitionHandler:Send+Sync{
    /// Receives exactly the original float; handlers own their own setting/state.
    fn set_animation_scale(&self,scale:f32)->Result<(),CallbackFailure>;
    /// Accepts a request by returning the operations that must accompany it.
    fn handle_request(&self, _token: &SpIBinder, _request: &TransitionRequestInfo)
        -> Result<Option<WindowContainerTransaction>, CallbackFailure> { Ok(None) }
    /// Starts playback and takes responsibility for invoking the finish callback if accepted.
    fn start_animation(&self, _token: &SpIBinder, _info: &TransitionInfo, _start: &Transaction,
        _finish: &Transaction, _finished: TransitionFinish) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Offers an incoming transition to the playing handler.
    fn merge_animation(&self, _token: &SpIBinder, _info: &TransitionInfo, _start: &Transaction,
        _playing: &SpIBinder, _finished: TransitionFinish) -> Result<(), CallbackFailure> { Ok(()) }
    /// Releases state owned by a handler when the queue consumes its transition.
    fn consumed(&self, _token: &SpIBinder, _aborted: bool, _finish: Option<&Transaction>)
        -> Result<(), CallbackFailure> { Ok(()) }
}
impl TransitionHandler for DefaultTransitionHandler{
    fn set_animation_scale(&self,scale:f32)->Result<(),CallbackFailure>{
        DefaultTransitionHandler::set_animation_scale(self,scale);Ok(())
    }
    fn start_animation(&self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        finish: &Transaction, finished: TransitionFinish) -> Result<bool, CallbackFailure> {
        use crate::transition_surfaces::{default_finish_immediately, CHANGE, KEYGUARD_GOING_AWAY, WAKE};
        let fields = info.fields()?;
        let wake = fields.transition_type == WAKE && fields.flags & KEYGUARD_GOING_AWAY == 0;
        if !wake && !default_finish_immediately(info, &fields)? {
            if fields.transition_type == CHANGE {
                return self.start_configuration_animation(token, info, start, finished);
            }
            return self.start_task_animation(token, info, fields.transition_type, start, finished);
        }
        start.apply()?;
        if !wake { finish.apply()?; }
        finished(None, None)?;
        Ok(true)
    }
    fn merge_animation(&self, _token: &SpIBinder, _info: &TransitionInfo, _start: &Transaction,
        playing: &SpIBinder, _finished: TransitionFinish) -> Result<(), CallbackFailure> {
        self.end_task_animation(playing)
    }
    fn consumed(&self, token: &SpIBinder, aborted: bool, _finish: Option<&Transaction>)
        -> Result<(), CallbackFailure> {
        if aborted { self.abort_task_animation(token)?; }
        Ok(())
    }
}

/// The original observer lifecycle on Shell MAIN, observing the same transition objects.
pub trait TransitionObserver: Send + Sync {
    /// Invoked after accepting a ready transition and before preparing its surfaces.
    fn ready(&self, _token: &SpIBinder, _info: &TransitionInfo, _start: Option<&Transaction>,
        _finish: Option<&Transaction>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Invoked as the transition begins playing.
    fn starting(&self, _token: &SpIBinder) -> Result<(), CallbackFailure> { Ok(()) }
    /// Invoked as an accepted merge leaves the ready queue.
    fn merged(&self, _token: &SpIBinder, _playing: &SpIBinder) -> Result<(), CallbackFailure> { Ok(()) }
    /// Invoked before committing the playing transition's finish transaction.
    fn finished(&self, _token: &SpIBinder, _aborted: bool) -> Result<(), CallbackFailure> { Ok(()) }
}
struct Fields{
    scale:f32,registered:bool,handlers:Vec<Arc<dyn TransitionHandler>>,
    observers: Vec<Arc<dyn TransitionObserver>>,
}
/// Same final inner ShellTransitions object; its resident edge is inward.
pub struct ShellTransitionImpl{_enclosing:Weak<Transitions>}
/// Outward lease of the SAME inner interface, not a second implementation object.
/// Actual WM/SysUI providers store this lease; the resident mImpl never stores it.
#[derive(Clone)]
pub struct ShellTransitions{implementation:Arc<ShellTransitionImpl>,enclosing:Arc<Transitions>}
impl ShellTransitions{
    /// Actual strong enclosing object, surviving release of the original parent graph.
    pub fn enclosing(&self)->Arc<Transitions>{self.enclosing.clone()}
    /// Original static feature read through the same selected Shell class fields.
    pub fn enabled(&self) -> Result<bool, CallbackFailure> { self.enclosing.classes.enabled() }
    /// Original interface reference identity; repeated getters retain the same mImpl.
    pub fn same_object(&self,other:&Self)->bool{Arc::ptr_eq(&self.implementation,&other.implementation)}
}
/// Original Transitions fields, held within SystemUI's Shell code rather than Framework.
pub struct Transitions{
    implementation:Arc<ShellTransitionImpl>,sleep:Arc<transition_queue::SleepHandler>,_tracer:Arc<Tracer>,
    organizer:Arc<ShellTaskOrganizer>,context:InwardApplicationContext,
    main:Arc<HandlerExecutor>,_anim:Arc<HandlerExecutor>,display:Arc<DisplayController>,
    player:OnceCell<TransitionPlayer>,default:OnceCell<Arc<DefaultTransitionHandler>>,
    remote:OnceCell<Arc<RemoteTransitionHandler>>,controller:OnceCell<Weak<ShellController>>,
    command:OnceCell<Option<Weak<ShellCommandHandler>>>,classes:Arc<ClassFields>,
    fields:Mutex<Fields>,queues:Mutex<transition_queue::Queues>,source:SourceBinding,same:Weak<Self>,
}
struct PlayerHolder(Weak<Transitions>);
struct SettingsObserverDispatch{owner:Arc<Transitions>,application:SharedReference}
impl SettingsObserverDispatch{
    fn changed(&self,change:ContentObserverChange)->Result<(),CallbackFailure>{
        // ContentObserver's Collection overload invokes the boolean/URI
        // chain once per URI; an empty collection invokes it zero times.
        for _ in change.uris{
            let scale=self.owner.read_scale()?;
            lock(&self.owner.fields).scale=scale;
            let posted=self.owner.clone();
            self.owner.main.execute(Runnable::new(move||{
                let current=lock(&posted.fields).scale;
                posted.dispatch_scale(current)
            }))?;
        }
        Ok(())
    }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_player_holder(data:*const c_void){Arc::increment_strong_count(data.cast::<PlayerHolder>());}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_player_holder(data:*const c_void){drop(Arc::from_raw(data.cast::<PlayerHolder>()));}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_enclosing(data:*const c_void){Arc::increment_strong_count(data.cast::<Transitions>());}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_enclosing(data:*const c_void){drop(Arc::from_raw(data.cast::<Transitions>()));}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_player(data:*const c_void,output:*mut Reference)->*mut c_void{
    match (*data.cast::<PlayerHolder>()).0.upgrade(){
        Some(owner)=>{output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain_enclosing,release_enclosing) });std::ptr::null_mut()},
        None=>retired().into_owned_handle(),
    }
}

extern "C" { fn AIBinder_incStrong(token: *mut AIBinder); }

unsafe fn retain_token(token: *mut AIBinder) -> Option<SpIBinder> {
    if token.is_null() { return None; }
    AIBinder_incStrong(token);
    new_spibinder(token)
}

// API: M:android.window.ITransitionPlayer#onTransitionReady(android.os.IBinder,android.window.TransitionInfo,android.view.SurfaceControl.Transaction,android.view.SurfaceControl.Transaction)
unsafe extern "C" fn player_ready(data: *const c_void, token: *mut AIBinder, info: *const Reference,
    start: *const Reference, finish: *const Reference) -> *mut c_void {
    let result = (|| {
        let owner = (*data.cast::<PlayerHolder>()).0.upgrade().ok_or_else(retired)?;
        let token = retain_token(token);
        let info = info.as_ref().map(|value| TransitionInfo::from_owned_reference(value.clone()));
        let start = start.as_ref().map(|reference| Transaction::from_reference(reference));
        let finish = finish.as_ref().map(|reference| Transaction::from_reference(reference));
        let main = owner.main.clone();
        main.execute(Runnable::new(move || {
            let token = token.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let info = info.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            owner.handle_player_ready(token, info, start.clone(), finish.clone())
        }))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.window.ITransitionPlayer#requestStartTransition(android.os.IBinder,android.window.TransitionRequestInfo)
unsafe extern "C" fn player_request(data: *const c_void, token: *mut AIBinder,
    info: *const Reference) -> *mut c_void {
    let result = (|| {
        let owner = (*data.cast::<PlayerHolder>()).0.upgrade().ok_or_else(retired)?;
        let token = retain_token(token);
        let request = info.as_ref().map(|value| TransitionRequestInfo::from_owned_reference(value.clone()));
        let main = owner.main.clone();
        main.execute(Runnable::new(move || {
            let token = token.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let request = request.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            owner.handle_player_request(token, request)
        }))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl Transitions{
    /// Eleven original constructor arguments, plus instance metadata/cohort/logging.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context:InwardApplicationContext,init:&Arc<ShellInit>,controller:&Arc<ShellController>,
        organizer:Arc<ShellTaskOrganizer>,pool:Arc<TransactionPool>,display:Arc<DisplayController>,
        main:Arc<HandlerExecutor>,handler:Handler,anim:Arc<HandlerExecutor>,
        command:Option<&Arc<ShellCommandHandler>>,root_tda:Arc<RootTaskDisplayAreaOrganizer>,
        classes:Arc<ClassFields>,logging:Arc<ShellProtoLog>,source:SourceBinding)
        ->Result<Arc<Self>,CallbackFailure>{
        // Original active class use initializes both declaring flags before instance fields.
        classes.enabled()?;
        let tracer=Tracer::new(source.reference());
        let owner=Arc::new_cyclic(|same|Self{
            implementation:Arc::new(ShellTransitionImpl{_enclosing:same.clone()}),
            sleep:Arc::new(transition_queue::SleepHandler::default()),_tracer:tracer,
            organizer,context:context.clone(),main:main.clone(),_anim:anim.clone(),display:display.clone(),
            player:OnceCell::new(),default:OnceCell::new(),remote:OnceCell::new(),
            controller:OnceCell::new(),command:OnceCell::new(),classes,
            fields:Mutex::new(Fields{scale:1.0,registered:false,handlers:Vec::new(),
                observers:Vec::new()}),
            queues:Mutex::new(transition_queue::Queues::default()),source,same:same.clone()});
        {
            let holder=PlayerDeclaration{object:unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(Arc::new(PlayerHolder(Arc::downgrade(&owner)))).cast(),
                retain_player_holder,release_player_holder)) },root:root_player,
                ready:player_ready,request:player_request};
            let player=TransitionPlayer::new(&holder,&owner.source)?;
            assert!(owner.player.set(player).is_ok(),"original final player assigned once");
            let default=DefaultTransitionHandler::new(context,init.clone(),display,pool,main.clone(),handler,anim,root_tda,owner.source.clone())?;
            assert!(owner.default.set(default.clone()).is_ok(),"original final default handler assigned once");
            let remote=RemoteTransitionHandler::new(main, owner.source.clone(), owner.classes.clone());
            assert!(owner.remote.set(remote.clone()).is_ok(),"original final remote handler assigned once");
            assert!(owner.controller.set(Arc::downgrade(controller)).is_ok(),"original final controller assigned once");
            lock(&owner.fields).handlers.push(default);
            logging.adding_transition_handler(false)?;
            lock(&owner.fields).handlers.push(remote);
            assert!(owner.command.set(command.map(Arc::downgrade)).is_ok(),"original final command assigned once");
            logging.adding_transition_handler(true)?;
            let same=owner.clone();
            init.add_init_callback(Runnable::new(move||same.on_init()),"Transitions")?;
        }
        Ok(owner)
    }
    fn rooted(&self)->Result<Reference,CallbackFailure>{self.source.rooted().ok_or_else(retired)}
    fn context(&self)->Result<Context,CallbackFailure>{
        let context=self.context.rooted()?;Ok(Context::from_borrowed(context.as_abi()))
    }
    fn on_init(self:&Arc<Self>)->Result<(),CallbackFailure>{
        if self.classes.enabled()?{self.organizer.share_transaction_queue()?;}
        let same=self.clone();
        self.controller.get().and_then(Weak::upgrade).ok_or_else(retired)?.add_external_interface(KEY,Arc::new(move||
            Ok(IShellTransitionsImpl::new(same.clone()) as Arc<dyn ExternalInterfaceBinder>)),"Transitions")?;
        let resolver=self.context()?.content_resolver().map_err(Error::into_callback_failure)?;
        let scale=self.read_scale()?;
        lock(&self.fields).scale=scale;
        self.dispatch_scale(scale)?;
        // Original argument evaluation: getUriFor precedes new SettingsObserver.
        let uri=native_settings_app_sdk::transition_animation_scale_uri();
        let uri=ContentUri::from_uri(&uri).map_err(Error::into_callback_failure)?;
        let weak=self.same.clone();
        let binding=self.source.clone();
        let observer=NativeContentObserverTransport::new_fallible_direct_rooted(Arc::new(move||{
            // Before original transport publication: actual Application then
            // same inner subclass/enclosing owner, not code-only retention.
            let application=binding.rooted_shared().ok_or_else(retired)?;
            let same=weak.upgrade().ok_or_else(retired)?;
            let rooted=Arc::new(SettingsObserverDispatch{owner:same,application});
            let callback:Arc<dyn Fn(ContentObserverChange)->Result<(),CallbackFailure>+Send+Sync>=
                Arc::new(move|change|rooted.changed(change));
            Ok(callback)
        }),self.source.reference()).map_err(Error::into_callback_failure)?;
        resolver.register_content_observer(&uri,false,observer).map_err(Error::into_callback_failure)?;
        if self.classes.enabled()?{
            lock(&self.fields).registered=true;
            if let Err(original)=self.organizer.register_transition_player(self.player.get().ok_or_else(retired)?){
                // This is the original catch(RuntimeException), not a catch-all.
                if native_throwable_sdk::borrowed_readout(&original)
                    .map_or(false,|readout|readout.operations.runtime_exception){lock(&self.fields).registered=false;}
                return Err(original);
            }
            native_transition_player_sdk::preload_metrics()?;
        }
        if let Some(command)=self.command.get().and_then(Option::as_ref){
            command.upgrade().ok_or_else(retired)?.add_command_callback("transitions".to_owned(),self.clone(),"Transitions")?;
        }
        Ok(())
    }
    fn read_scale(&self)->Result<f32,CallbackFailure>{
        // Java evaluates the second getContentResolver before the Resources/default argument.
        let context=self.context()?;
        let resolver=context.content_resolver().map_err(Error::into_callback_failure)?;
        let fallback=crate::display_layout::context_resources(&context)?.float(
            resources::CONFIG_APPTRANSITIONANIMATIONDURATIONSCALEDEFAULT)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        let scale=native_settings_app_sdk::global_float(&resolver.resolver_client(),"transition_animation_scale",fallback)?;
        // Original Math.min/Math.max preserve NaN and select positive zero for -0.
        Ok(if scale.is_nan(){scale}else if scale<=0.0{0.0}else if scale>20.0{20.0}else{scale})
    }
    fn dispatch_scale(&self,scale:f32)->Result<(),CallbackFailure>{
        let mut index=lock(&self.fields).handlers.len();
        while index!=0{
            index-=1;
            let handler=lock(&self.fields).handlers.get(index).cloned().ok_or_else(||boundary("Transitions live handler index no longer exists"))?;
            handler.set_animation_scale(scale)?;
        }
        Ok(())
    }
    /// Original addHandler: reject-before-put, same handler put/scale/log order.
    /// actual_simple_name is this real subclass declaration, not a guessed type name.
    pub fn add_handler(&self,handler:Arc<dyn TransitionHandler>,actual_simple_name:&str)
        ->Result<(),CallbackFailure>{
        if lock(&self.fields).handlers.is_empty(){
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Unexpected handler added prior to initialization, please use ShellInit callbacks to ensure proper ordering"
                    .encode_utf16().collect::<Vec<_>>())));
        }
        lock(&self.fields).handlers.push(handler.clone());
        let scale=lock(&self.fields).scale;
        handler.set_animation_scale(scale)?;
        ShellProtoLog::transition_handler_added(actual_simple_name)
    }
    /// Original isRegistered field, including true-before-register partial failure.
    pub fn is_registered(&self)->bool{lock(&self.fields).registered}
    /// Original observer ArrayList append, retaining this SAME object without replay.
    /// The in-platform Arc carries no new C protocol or copied observer state.
    pub fn register_observer(&self,observer:Arc<dyn TransitionObserver>){
        lock(&self.fields).observers.push(observer);
    }
    /// Original same final mImpl getter with an outward enclosing lease.
    /// WMComponent's typed Root getter returns this lease unchanged to SysUI Builder.
    pub fn as_remote_transitions(self:&Arc<Self>)->Arc<ShellTransitions>{
        Arc::new(ShellTransitions{implementation:self.implementation.clone(),enclosing:self.clone()})
    }
}
impl CommandAction for Transitions{
    fn on_shell_command(&self,_args:&[Vec<u16>],_writer:&PrintWriter)->Result<bool,CallbackFailure>{
        Err(boundary("Transitions positive tracing command consumer is not paired"))
    }
    fn print_help(&self,_writer:&PrintWriter,_prefix:&str)->Result<(),CallbackFailure>{
        Err(boundary("Transitions help Writer consumer is not paired"))
    }
}
struct ExternalCarrierRoot{application:Mutex<Option<SharedReference>>,_code:SharedReference}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_external_root(data:*const c_void){Arc::increment_strong_count(data.cast::<ExternalCarrierRoot>());}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_external_root(data:*const c_void){drop(Arc::from_raw(data.cast::<ExternalCarrierRoot>()));}
struct IShellTransitionsImpl{
    transitions:Mutex<Option<Arc<Transitions>>>,peer:Mutex<Option<binder::WpIBinder>>,
    outward:Mutex<Weak<ExternalCarrierRoot>>,code:SharedReference,same:Weak<Self>,
}
impl IShellTransitionsImpl{
    fn new(transitions:Arc<Transitions>)->Arc<Self>{
        let code=transitions.source.weak_owner().clone();
        Arc::new_cyclic(|same|Self{transitions:Mutex::new(Some(transitions)),
            peer:Mutex::new(None),outward:Mutex::new(Weak::new()),code,same:same.clone()})
    }

    fn post_update(&self, code: u32, filter: Option<TransitionFilter>, remote: Option<RemoteTransition>)
        -> Result<(), CallbackFailure> {
        let Some(transitions) = lock(&self.transitions).clone() else { return Ok(()); };
        let operation = if code == wire::REGISTER_REMOTE { "registerRemote" } else { "unregisterRemote" };
        transitions.context()?.enforce_calling_permission(
            "android.permission.MANAGE_ACTIVITY_TASKS", Some(operation))
            .map_err(Error::into_callback_failure)?;
        let executor = transitions.main.clone();
        executor.execute(Runnable::new(move || {
            let handler = transitions.remote.get().ok_or_else(retired)?;
            let remote = remote.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if code == wire::REGISTER_REMOTE {
                handler.add_filtered(filter.clone(), remote.clone())
            } else {
                handler.remove_filtered(remote)
            }
        }))
    }
}
impl ExternalInterfaceBinder for IShellTransitionsImpl{
    fn invalidate(&self)->Result<(),CallbackFailure>{
        let retired=lock(&self.transitions).take();drop(retired);
        // This one carrier is weak-cached, not a registration table. Only its
        // external source owns the enclosing Application. mTransitions=null
        // must retire that root too, without unmapping callback/destructor code.
        if let Some(root)=lock(&self.outward).upgrade(){
            let retired=lock(&root.application).take();drop(retired);
        }
        Ok(())
    }
    fn as_binder(&self)->Result<binder::SpIBinder,CallbackFailure>{
        let mut peer=lock(&self.peer);
        if let Some(binder)=peer.as_ref().and_then(binder::WpIBinder::promote){return Ok(binder);}
        let owner=self.same.upgrade().ok_or_else(retired)?;
        let names=["registerRemote","unregisterRemote","getShellApplyToken"];
        let traces=["AIDL::java::IShellTransitions::registerRemote::server",
            "AIDL::java::IShellTransitions::unregisterRemote::server","AIDL::java::IShellTransitions::getShellApplyToken::server"];
        let methods=names.iter().zip(traces).enumerate().map(|(index,(name,trace))|
            native_binder_constructor_sdk::TransactionMetadata{code:binder::binder_impl::FIRST_CALL_TRANSACTION+index as u32+1,
                method_name:name,trace_name:trace}).collect::<Vec<_>>();
        let enclosing=lock(&self.transitions).clone();
        let application = enclosing.as_ref().map(|same|
            same.source.rooted_shared().ok_or_else(retired)).transpose()?;
        let root=Arc::new(ExternalCarrierRoot{application:Mutex::new(application),_code:self.code.clone()});
        let reference=unsafe { Reference::from_raw_parts(Arc::into_raw(root.clone()).cast(),retain_external_root,release_external_root) };
        // The external carrier alone roots the nullable enclosing graph. The
        // resident interface only weakly references this source, avoiding a
        // Controller/interface/Application registration cycle.
        let mut binder=native_binder_constructor_sdk::new_attached_rooted(ExternalBody(owner),
            binder::BinderFeatures::default(),&reference,wire::DESCRIPTOR,
            "com.android.wm.shell.transition.Transitions$IShellTransitionsImpl",&methods)?;
        *lock(&self.outward)=Arc::downgrade(&root);
        *peer=Some(binder.downgrade());Ok(binder)
    }
}
struct ExternalBody(Arc<IShellTransitionsImpl>);
impl native_binder_constructor_sdk::BinderImplementation for ExternalBody{
    fn on_transact(&self, code: u32, input: &binder::binder_impl::BorrowedParcel<'_>,
        output: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Result<(), binder::StatusCode>, CallbackFailure> {
        match code {
            wire::GET_SHELL_APPLY_TOKEN => {
                let token = native_surface_control_sdk::Transaction::default_apply_token();
                native_binder_failure_sdk::write_no_exception_status(output)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_strong_binder(output, token.as_ref())?;
            }
            wire::REGISTER_REMOTE | wire::UNREGISTER_REMOTE => {
                let filter = if code == wire::REGISTER_REMOTE {
                    wire::read_typed(input, TransitionFilter::read_from_parcel)?
                } else {
                    None
                };
                let remote = wire::read_typed(input, RemoteTransition::read_from_parcel)?;
                native_binder_failure_sdk::enforce_no_data_avail(input)?;
                self.0.post_update(code, filter, remote)?;
            }
            _ => return Ok(Err(binder::StatusCode::UNKNOWN_TRANSACTION)),
        }
        Ok(Ok(()))
    }
}
fn retired()->CallbackFailure{boundary("Transitions actual source/provider graph retired")}
fn boundary(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
