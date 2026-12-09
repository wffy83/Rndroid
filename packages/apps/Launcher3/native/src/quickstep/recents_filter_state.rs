// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentsFilterState cold fields. No instance-count map is created
//! until the actual updateInstanceCountMap caller, which is not this path.
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, rc::Rc, sync::Arc};
pub struct RecentsFilterState {
    package: RefCell<Option<Arc<Vec<u16>>>>,
    listener: RefCell<Option<Rc<dyn Fn() -> Result<(), CallbackFailure>>>>,
    _instance_count_map: RefCell<Option<native_application_abi::Reference>>,
}
impl RecentsFilterState {
    pub fn new() -> Self {
        Self {
            package: RefCell::new(None),
            listener: RefCell::new(None),
            _instance_count_map: RefCell::new(None),
        }
    }
    pub fn set_listener(&self, listener: Option<Rc<dyn Fn() -> Result<(), CallbackFailure>>>) {
        let old = self.listener.replace(listener);
        drop(old);
    }
    pub fn set_filter_by(&self, package: Option<Arc<Vec<u16>>>) -> Result<(), CallbackFailure> {
        if *self.package.borrow() == package {
            return Ok(());
        }
        let old = self.package.replace(package);
        drop(old);
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener()?;
        }
        Ok(())
    }
    pub fn package_filter(&self) -> Option<Arc<Vec<u16>>> { self.package.borrow().clone() }
    pub fn is_filtered(&self) -> bool {
        self.package.borrow().is_some()
    }
}
