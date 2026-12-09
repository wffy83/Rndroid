// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityResultInfo fields. Intent remains its real shared API
//! object, including all Uri/Bundle/selector state, not a launch-resolution DTO.
#[derive(Clone)]
pub struct ActivityResultInfo {
    pub request_code:i32,
    pub result_code:i32,
    pub data:Option<native_intent_sdk::Intent>,
}
