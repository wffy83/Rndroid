//! Original InputEventConsistencyVerifier constructor and Build.IS_ENG gate.
//! No event has been supplied at this Root constructor prefix. Later validation
//! bodies remain outside this batch, rather than accepting unvalidated events.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEventReference;
use once_cell::sync::Lazy;
use std::{any::Any, sync::{Mutex, Weak}};

// Same original class initializer, derived from the existing shared Build.TYPE
// snapshot. This does not reread a property or create a second Build cache.
static IS_ENG_BUILD: Lazy<Result<bool, native_build_time::Error>> = Lazy::new(||
    native_build_time::build_type().map(|kind| kind == "eng"));

#[allow(dead_code)]
struct Fields {
    last_event_seq: i32,
    last_event_type: Option<&'static str>,
    last_nesting_level: i32,
    recent_events: Option<Vec<Option<InputEventReference>>>,
    recent_events_unhandled: Option<Vec<bool>>,
    most_recent_event_index: i32,
    current_event: Option<InputEventReference>,
    current_event_type: Option<&'static str>,
    key_state_list: Option<Box<KeyState>>,
    trackball_down: bool,
    trackball_unhandled: bool,
    touch_event_stream_pointers: i32,
    touch_event_stream_device_id: i32,
    touch_event_stream_source: i32,
    touch_event_stream_is_tainted: bool,
    touch_event_stream_unhandled: bool,
    hover_entered: bool,
    buttons_pressed: i32,
    violation_message: Option<Vec<u16>>,
}

#[allow(dead_code)]
struct KeyState {
    device_id: i32,
    source: i32,
    key_code: i32,
    unhandled: bool,
    next: Option<Box<KeyState>>,
}

/// Original resident verifier, with the same enclosing caller rather than a
/// diagnostic string copied from it. Its inward reference avoids a permanent
/// native caller -> verifier -> caller ownership ring; outward event callbacks
/// must retain that complete caller before invoking future validation bodies.
#[allow(dead_code)]
pub struct InputEventConsistencyVerifier {
    caller: Weak<dyn Any + Send + Sync>,
    flags: i32,
    log_tag: Vec<u16>,
    fields: Mutex<Fields>,
}

impl InputEventConsistencyVerifier {
    /// Original isInstrumentationEnabled class-field read.
    pub fn is_instrumentation_enabled() -> Result<bool, CallbackFailure> {
        IS_ENG_BUILD.as_ref().copied().map_err(|error| CallbackFailure::new(error.clone()))
    }

    /// Original constructor. There is no listener replay or event verification
    /// here: the only assignments are caller, flags and the nullable tag default.
    pub fn new(caller: Weak<dyn Any + Send + Sync>, flags: i32, log_tag: Option<&[u16]>) -> Self {
        Self { caller, flags,
            log_tag: log_tag.map(<[u16]>::to_vec).unwrap_or_else(||
                "InputEventConsistencyVerifier".to_utf16_vec()),
            fields: Mutex::new(Fields {
                last_event_seq: 0, last_event_type: None, last_nesting_level: 0,
                recent_events: None, recent_events_unhandled: None, most_recent_event_index: 0,
                current_event: None, current_event_type: None, key_state_list: None,
                trackball_down: false, trackball_unhandled: false,
                touch_event_stream_pointers: 0, touch_event_stream_device_id: -1,
                touch_event_stream_source: 0, touch_event_stream_is_tainted: false,
                touch_event_stream_unhandled: false, hover_entered: false,
                buttons_pressed: 0, violation_message: None,
            }) }
    }
}
