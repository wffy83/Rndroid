// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InterruptibleInOutAnimator's inactive construction/getAnimator path.
//! These four instances are private CellLayout fields. No drag/start operation
//! or externally escaping animator is implemented by this constructor group.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_value_animator_client::{ObjectAnimator,AnimationListener,ValueAnimator,ValueListener,FloatProperty};
use native_view_client::{ViewWeak,ViewResult};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

pub struct InterruptibleInOutAnimator{
    animator:RefCell<Option<ValueAnimator>>,
    original_duration:Cell<i64>,original_from:Cell<f32>,original_to:Cell<f32>,
    value:Cell<f32>,first_run:Cell<bool>,direction:Cell<i32>,
    // Constructor ancestry metadata only, not another Android helper field.
    // The selected private Cell field is the strong owner of this helper.
    enclosing:ViewWeak,
}
impl InterruptibleInOutAnimator{
    /// # Safety
    /// Same constructing Cell source/main owner covers this call, all its
    /// temporary API references, failures and their final release RETURN.
    pub fn new(duration:i64,from:f32,to:f32,enclosing:ViewWeak)
        ->Result<Rc<Self>,CallbackFailure>{
        let this=Rc::new(Self{animator:RefCell::new(None),original_duration:Cell::new(0),
            original_from:Cell::new(0.),original_to:Cell::new(0.),value:Cell::new(0.),
            first_run:Cell::new(true),direction:Cell::new(0),enclosing});
        let weak = Rc::downgrade(&this);
        let listener = Rc::new(WeakAnimator(weak.clone()));
        let name="value".to_utf16_vec();
        let property = FloatProperty::from_rc_target(Some(&name), Rc::as_ptr(&this) as usize,
            move || {
                let Some(helper) = weak.upgrade() else { return Ok(None); };
                let enclosing = helper.enclosing.rooted()?;
                Ok(Some(Rc::new(Target { helper, _enclosing: enclosing })))
            },
            |target| Ok(target.helper.value.get()),
            |target, value| { target.helper.value.set(value); Ok(()) });
        // ofFloat synchronously copies the original Property name. The owner
        // retains the actual weak target/property rather than this stack slice.
        let animator=ObjectAnimator::of_float(property,&[from,to])?;
        animator.set_duration(duration)?;
        let inherited=animator.as_value_animator();
        let old=this.animator.replace(Some(inherited.clone()));drop(old);
        this.original_duration.set(duration);this.original_from.set(from);this.original_to.set(to);
        inherited.add_listener(ValueListener::local(listener))?;
        Ok(this)
    }
    /// Same ObjectAnimator through its inherited ValueAnimator API. Only the
    /// selected Cell constructor borrows this temporary; no outward field is
    /// published without the Cell/helper source.
    pub(crate) fn animator(&self)->Result<ValueAnimator,CallbackFailure>{
        self.animator.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
struct WeakAnimator(Weak<InterruptibleInOutAnimator>);

struct Target { helper: Rc<InterruptibleInOutAnimator>, _enclosing: ViewResult }

impl AnimationListener<ValueAnimator> for WeakAnimator {
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        let helper = self.0.upgrade()
            .ok_or_else(|| crate::boundary("inactive Cell helper listener escaped its actual Cell field"))?;
        let _source = helper.enclosing.rooted()?;
        helper.direction.set(0);
        Ok(())
    }
}
