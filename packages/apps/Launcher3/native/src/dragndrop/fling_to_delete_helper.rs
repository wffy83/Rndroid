// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FlingToDeleteHelper cold constructor. No VelocityTracker is created
//! or MotionEvent consumed by normal Home construction/first binding.
use crate::launcher::Launcher;
use native_application_abi::Reference;
use native_view_client::ViewMember;
use std::{cell::RefCell,rc::{Rc,Weak}};

pub(crate) struct FlingToDeleteHelper{
    _launcher:Weak<Launcher>,
    _drop_target:RefCell<Option<ViewMember>>,
    _velocity_tracker:RefCell<Option<Reference>>,
}
impl FlingToDeleteHelper{
    pub(crate) fn new(launcher:&Rc<Launcher>)->Self{
        Self{_launcher:Rc::downgrade(launcher),_drop_target:RefCell::new(None),
            _velocity_tracker:RefCell::new(None)}
    }
}
