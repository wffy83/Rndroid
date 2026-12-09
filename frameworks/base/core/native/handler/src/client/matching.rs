// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

impl Handler {
    /// Queries the original Handler identity and queue matching policy.
    pub fn has_messages_or_callbacks(&self) -> bool { unsafe { ffi::native_handler_runtime_has_pending(self.raw.as_ptr()) } }
    /// Queries the original Handler identity and queue matching policy.
    pub fn has_messages(&self, what: i32, token: Option<ObjectToken>) -> bool { unsafe { ffi::native_handler_runtime_has_messages(self.raw.as_ptr(), what, token.is_some(), token.map_or(0, |v| v.0)) } }
    /// Queries the original Handler identity and queue matching policy.
    pub fn has_equal_messages(&self, what: i32, key: Option<u64>) -> bool { unsafe { ffi::native_handler_runtime_has_equal_messages(self.raw.as_ptr(), what, key.is_some(), key.unwrap_or(0)) } }
    /// Queries the original Handler identity and queue matching policy.
    pub fn has_callback(&self, callback: CallbackToken, token: Option<ObjectToken>) -> bool { unsafe { ffi::native_handler_runtime_has_callback(self.raw.as_ptr(), callback.0, token.is_some(), token.map_or(0, |v| v.0)) } }
    /// Original removeMessages(int): same Handler/what, null object wildcard.
    /// The count is a native diagnostic only; Android's method returns void.
    /// No user callback/root acquisition occurs; old payload/source retirement
    /// stays outside the queue monitor and covers foreign release RETURN.
    pub fn remove_messages(&self, what: i32) -> usize {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_messages(self.raw.as_ptr(), what, &mut count) } {
            0 => count,
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
    /// Removes through the original Handler policy; payload destruction remains lock-free.
    pub fn remove_messages_with_token(&self, what: i32, token: Option<ObjectToken>) -> Result<usize, HandlerError> {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_messages_with_token(self.raw.as_ptr(), what, token.is_some(), token.map_or(0, |v| v.0), &mut count) } {
            0 => Ok(count),
            -2 => Err(HandlerError::NullTokenOnSharedHandler),
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
    /// Removes through the original Handler policy; payload destruction remains lock-free.
    pub fn remove_equal_messages(&self, what: i32, key: Option<u64>) -> Result<usize, HandlerError> {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_equal_messages(self.raw.as_ptr(), what, key.is_some(), key.unwrap_or(0), &mut count) } {
            0 => Ok(count),
            -2 => Err(HandlerError::NullTokenOnSharedHandler),
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
    /// Original removeCallbacks(Runnable[,Object]): same Runnable identity and
    /// optional object identity. None is the original null wildcard, not failure.
    /// The native diagnostic count is ignored by original void-API consumers.
    /// Distinct token-rejecting shared-Handler methods below remain unchanged.
    pub fn remove_callbacks(&self, callback: CallbackToken, object: Option<ObjectToken>) -> usize {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_callbacks(self.raw.as_ptr(), callback.0, object.is_some(), object.map_or(0, |v| v.0), &mut count) } {
            0 => count,
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
    /// Removes through the original Handler policy; payload destruction remains lock-free.
    pub fn remove_callbacks_and_messages(&self, object: Option<ObjectToken>) -> Result<usize, HandlerError> {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_callbacks_and_messages(self.raw.as_ptr(), object.is_some(), object.map_or(0, |v| v.0), &mut count) } {
            0 => Ok(count),
            -2 => Err(HandlerError::NullTokenOnSharedHandler),
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
    /// Removes through the original Handler policy; payload destruction remains lock-free.
    pub fn remove_callbacks_and_equal_messages(&self, key: Option<u64>) -> Result<usize, HandlerError> {
        let mut count = 0;
        match unsafe { ffi::native_handler_runtime_remove_callbacks_and_equal_messages(self.raw.as_ptr(), key.is_some(), key.unwrap_or(0), &mut count) } {
            0 => Ok(count),
            -2 => Err(HandlerError::NullTokenOnSharedHandler),
            _ => unreachable!("invalid Runtime removal status"),
        }
    }
}
