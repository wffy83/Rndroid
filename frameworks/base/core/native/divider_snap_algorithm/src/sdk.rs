// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK over the original hidden Framework policy class.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::ffi::c_void;
/// Same constructor/target identities; no APP-owned policy state.
#[derive(Clone)]
pub struct DividerSnapAlgorithm(SharedReference);
impl DividerSnapAlgorithm {
    /// Exact SplitLayout seven-argument constructor with immediate Rect member reads.
    #[allow(clippy::too_many_arguments)]
    pub fn new(resources: Option<&Resources>, width: i32, height: i32, divider: i32,
        horizontal: bool, insets: [i32; 4], dock_side: i32) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_divider_snap_algorithm_sdk_new(
            resources.map_or(std::ptr::null(), Resources::borrowed_handle), resources.is_some(),
            width, height, divider, horizontal, insets[0], insets[1], insets[2], insets[3], dock_side, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original first/last/dismissStart/dismissEnd/middle targets' immediate positions.
    pub fn positions(&self) -> [i32; 5] {
        let mut output = [0; 5]; unsafe { native_divider_snap_algorithm_sdk_positions(self.0.as_reference(), output.as_mut_ptr()); } output
    }
    /// Original calculateNonDismissingSnapTarget followed by its immediate position read.
    pub fn non_dismissing_position(&self, position: i32) -> i32 {
        unsafe { native_divider_snap_algorithm_sdk_non_dismissing_position(self.0.as_reference(), position) }
    }
    /// Original floating-point dismissing fraction on the same policy/targets.
    pub fn dismissing_fraction(&self, position: i32) -> f32 {
        unsafe { native_divider_snap_algorithm_sdk_dismissing_fraction(self.0.as_reference(), position) }
    }
}
extern "C" {
    fn native_divider_snap_algorithm_sdk_new(resources: *const c_void, present: bool,
        width: i32, height: i32, divider: i32, horizontal: bool,
        left: i32, top: i32, right: i32, bottom: i32, dock_side: i32, output: *mut Reference) -> *mut c_void;
    fn native_divider_snap_algorithm_sdk_positions(value: *const Reference, output: *mut i32);
    fn native_divider_snap_algorithm_sdk_non_dismissing_position(value: *const Reference, position: i32) -> i32;
    fn native_divider_snap_algorithm_sdk_dismissing_fraction(value: *const Reference, position: i32) -> f32;
}
