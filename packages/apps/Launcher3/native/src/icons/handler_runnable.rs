// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! iconloaderlib's original HandlerRunnable, with its same worker Runnable.
use crate::util::looper_executor::{LooperExecutor, Runnable};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub struct HandlerRunnable<T: Send + Sync + 'static> {
    fields: Arc<Fields<T>>,
    runnable: Runnable,
}
struct Fields<T> {
    worker: Handler,
    task: Box<dyn Fn() -> Result<T, CallbackFailure> + Send + Sync>,
    callback_executor: LooperExecutor,
    callback: Box<dyn Fn(&T) -> Result<(), CallbackFailure> + Send + Sync>,
    end: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    ended: AtomicBool,
    canceled: AtomicBool,
    context: InwardApplicationContext,
    // Inward field source factory only. The actual callback queue receives
    // an independent full source while the worker's original source is live.
    callback_source: Option<Box<dyn Fn()->Result<native_application_abi::SharedReference,CallbackFailure>+Send+Sync>>,
}
impl<T: Send + Sync + 'static> HandlerRunnable<T> {
    pub fn new(worker: Handler, task: impl Fn() -> Result<T, CallbackFailure> + Send + Sync + 'static,
        callback_executor: LooperExecutor,
        callback: impl Fn(&T) -> Result<(), CallbackFailure> + Send + Sync + 'static,
        context: InwardApplicationContext) -> Self {
        Self::with_end(worker, task, callback_executor, callback, || Ok(()), context)
    }
    pub fn with_end(worker: Handler, task: impl Fn() -> Result<T, CallbackFailure> + Send + Sync + 'static,
        callback_executor: LooperExecutor,
        callback: impl Fn(&T) -> Result<(), CallbackFailure> + Send + Sync + 'static,
        end: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
        context: InwardApplicationContext) -> Self {
        Self::construct(worker,Box::new(task),callback_executor,Box::new(callback),Box::new(end),context,None)
    }
    pub fn with_end_and_callback_source(worker:Handler,
        task:impl Fn()->Result<T,CallbackFailure>+Send+Sync+'static,
        callback_executor:LooperExecutor,
        callback:impl Fn(&T)->Result<(),CallbackFailure>+Send+Sync+'static,
        end:impl Fn()->Result<(),CallbackFailure>+Send+Sync+'static,
        context:InwardApplicationContext,
        callback_source:impl Fn()->Result<native_application_abi::SharedReference,CallbackFailure>+Send+Sync+'static)->Self{
        Self::construct(worker,Box::new(task),callback_executor,Box::new(callback),Box::new(end),context,
            Some(Box::new(callback_source)))
    }
    fn construct(worker:Handler,task:Box<dyn Fn()->Result<T,CallbackFailure>+Send+Sync>,
        callback_executor:LooperExecutor,callback:Box<dyn Fn(&T)->Result<(),CallbackFailure>+Send+Sync>,
        end:Box<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>,context:InwardApplicationContext,
        callback_source:Option<Box<dyn Fn()->Result<native_application_abi::SharedReference,CallbackFailure>+Send+Sync>>)->Self{
        let fields = Arc::new(Fields { worker, task, callback_executor,
            callback, end, ended: AtomicBool::new(false),
            canceled: AtomicBool::new(false), context,callback_source });
        let original = fields.clone();
        // This Runnable itself strongly owns its real fields while queued. The
        // fields do not point back at this Runnable or a second task authority.
        let runnable = Runnable::new(move || original.run());
        Self { fields, runnable }
    }
    pub fn runnable(&self) -> &Runnable { &self.runnable }
    pub fn cancel(&self) -> Result<(), CallbackFailure> {
        self.runnable.remove_from(&self.fields.worker);
        self.fields.canceled.store(true, Ordering::Relaxed);
        let fields = self.fields.clone();
        let source = self.fields.context.rooted()?.shared_application_reference();
        self.fields.callback_executor.execute(Runnable::new(move || fields.on_end()), &source)
    }
    pub fn run(&self) -> Result<(), CallbackFailure> { self.fields.run() }
}
impl<T: Send + Sync + 'static> Fields<T> {
    fn run(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let value = (self.task)()?;
        let fields = self.clone();
        let source = match &self.callback_source{
            Some(source)=>source()?,None=>self.context.rooted()?.shared_application_reference(),
        };
        self.callback_executor.execute(Runnable::new(move || {
            if !fields.canceled.load(Ordering::Relaxed) { (fields.callback)(&value)?; }
            fields.on_end()
        }), &source)
    }
    fn on_end(&self) -> Result<(), CallbackFailure> {
        // Original check, assignment and callback order; no finally around the
        // consumer and no new CAS/once policy replacing its original field.
        if !self.ended.load(Ordering::Relaxed) {
            self.ended.store(true, Ordering::Relaxed);
            (self.end)()?;
        }
        Ok(())
    }
}
