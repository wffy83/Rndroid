// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextViewOnReceiveContentListener's nullable connection member.
//! Text insertion is not entered by its empty constructor or detach cleanup.
use native_application_abi::SharedReference;
use std::sync::Mutex;
/// Original receive-content listener and its nullable input-connection information field.
pub struct TextViewOnReceiveContentListener { input_connection_info: Mutex<Option<SharedReference>> }
impl TextViewOnReceiveContentListener {
    /// Original empty constructor leaves the connection information absent.
    pub fn new() -> Self { Self { input_connection_info: Mutex::new(None) } }
    /// Clears the same connection field, retiring its previous reference outside storage.
    pub fn clear_input_connection_info(&self) {
        let retired = self.input_connection_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
    }
}
impl Default for TextViewOnReceiveContentListener { fn default() -> Self { Self::new() } }
