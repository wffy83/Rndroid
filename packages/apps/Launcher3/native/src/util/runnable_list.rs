// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher-owned RunnableList and its ordered pending callbacks.
//! MAIN-only captures stay in their self-owned value. A Send
//! Termination receiver may be transported but its MAIN borrow is not widened.
use native_handler_runtime::CallbackFailure;
use native_view_client::MainLocalValue;
use std::{marker::PhantomData,rc::Rc,sync::{Arc,Mutex}};

pub type Runnable=Box<dyn Fn()->Result<(),CallbackFailure>>;
/// One original Runnable allocation. Cloning reuses the same capability/id, so
/// repeated adds of this receiver never manufacture another Android Runnable.
struct OriginalRunnable<R>{
    cap: MainLocalValue<R>,
    _profile: PhantomData<Mutex<R>>,
}
impl<R> Clone for OriginalRunnable<R>{
    fn clone(&self)->Self{Self{cap:self.cap.clone(),_profile:PhantomData}}
}
impl<R:Fn()->Result<(),CallbackFailure>+'static> OriginalRunnable<R>{
    fn new(callback: R) -> Result<Self, CallbackFailure> {
        let cap = crate::image::class_fields()?.main_value_factory().create_typed(Rc::new(callback))?;
        Ok(Self { cap, _profile: PhantomData })
    }

    fn run(&self) -> Result<(), CallbackFailure> {
        self.cap.with(|callback| callback())
    }
}
type Pending<R> = Arc<Mutex<Vec<OriginalRunnable<R>>>>;

struct Fields<R> {
    list: Option<Pending<R>>,
    destroyed: bool,
}
pub struct RunnableList<R=Runnable>{
    fields: Mutex<Fields<R>>,
}
impl<R> Default for RunnableList<R>{
    fn default() -> Self {
        Self { fields: Mutex::new(Fields { list: None, destroyed: false }) }
    }
}
impl<R:Fn()->Result<(),CallbackFailure>+'static> RunnableList<R>{
    pub fn add(&self,runnable:Option<R>)->Result<(),CallbackFailure>{
        let Some(runnable)=runnable else{return Ok(());};
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroyed{return runnable();}
        // Publish the list before adding its first element or reporting a failed growth.
        self.ensure_list();
        let runnable = OriginalRunnable::new(runnable)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroyed {
            return runnable.run();
        }
        let list = self.ensure_list();
        let mut items = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if items.try_reserve(1).is_err() {
            drop(items);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        items.push(runnable);
        Ok(())
    }
    fn ensure_list(&self) -> Pending<R> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.list.get_or_insert_with(|| Arc::new(Mutex::new(Vec::new()))).clone()
    }
    pub fn execute_all_and_destroy(&self)->Result<(),CallbackFailure>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroyed=true;
        self.execute_all_and_clear()
    }
    pub fn execute_all_and_clear(&self)->Result<(),CallbackFailure>{
        // The retired list still owns every body while these callbacks execute.
        let list=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).list.take();
        let Some(list)=list else{return Ok(());};
        let result=(||{
            let count = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count {
                let value = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                value.run()?;
            }
            Ok(())
        })();
        // The owned old list survives the current iteration on normal/error return.
        drop(list);result
    }
}
