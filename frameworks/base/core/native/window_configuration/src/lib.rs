// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WindowConfiguration.java
// Copyright (C) 2017 The Android Open Source Project

//! WindowConfiguration values, not WindowManager state or authority.

#[cfg(native_framework_libcore)]
use crate::native_proto_input;
#[cfg(not(native_framework_libcore))]
extern crate self as native_window_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_rect::Rect;
mod parcel;

/// Framework window-configuration value, with no references to window authority state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowConfiguration {
    /// Window bounds; an empty delta is unspecified.
    pub bounds: Rect,
    /// Application bounds; None is unspecified, unlike an explicitly empty rectangle.
    pub app_bounds: Option<Rect>,
    /// Maximum bounds; an empty delta is unspecified.
    pub max_bounds: Rect,
    /// Windowing mode, or zero when undefined.
    pub windowing_mode: i32,
    /// Activity type, or zero when undefined.
    pub activity_type: i32,
    /// Tri-state always-on-top value, with zero undefined.
    pub always_on_top: i32,
    /// Rotation, or -1 when undefined.
    pub rotation: i32,
    /// Display windowing mode, or zero when undefined.
    pub display_windowing_mode: i32,
    /// Display rotation, or -1 when undefined.
    pub display_rotation: i32,
}
impl Default for WindowConfiguration {
    fn default() -> Self {
        Self { bounds: Rect::default(), app_bounds: None, max_bounds: Rect::default(),
            windowing_mode: 0, activity_type: 0, always_on_top: 0, rotation: -1,
            display_windowing_mode: 0, display_rotation: -1 }
    }
}
/// Original setActivityType rejection after setTo's preceding field assignments.
/// Only its committed primitive prefix crosses a caller's storage guard.
pub struct SetToError{
    // Only the already-committed primitive value prefix is captured under a
    // containing storage loan; formatting and the Throwable factory are later.
    prefix:WindowConfiguration,
    attempted_activity_type:i32,
}
impl SetToError{
    /// Construct the real IllegalStateException outside the enclosing object's
    /// private field lock; the original partial assignment is not rolled back.
    pub fn into_callback_failure(self)->native_handler_runtime::CallbackFailure{
        let message=format!("Can't change activity type once set: {} activityType={}",
            self.prefix.original_string(),activity_type_name(self.attempted_activity_type));
        native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
    }
}
impl WindowConfiguration {
    /// Original static WindowConfiguration.windowingModeToString, including unknown integers.
    pub fn windowing_mode_to_string(value:i32)->String {
        match value {0=>"undefined".to_owned(),1=>"fullscreen".to_owned(),6=>"multi-window".to_owned(),
            2=>"pinned".to_owned(),5=>"freeform".to_owned(),_=>value.to_string()}
    }

    /// Original setTo, not updateFrom: undefined and null source fields also
    /// overwrite the receiver. Final Rect member identities remain their slots.
    /// Only primitive field operations execute before returning an error token;
    /// message formatting and Throwable construction are outside storage locks.
    pub fn set_to_owned(&mut self,other:&Self,is_system:bool)->Result<(),SetToError>{
        self.bounds=other.bounds;
        self.app_bounds=other.app_bounds;
        self.max_bounds=other.max_bounds;
        self.display_rotation=other.display_rotation;
        self.windowing_mode=other.windowing_mode;
        if self.activity_type!=other.activity_type{
            if is_system&&self.activity_type!=0&&other.activity_type!=0{
                return Err(SetToError{prefix:self.clone(),attempted_activity_type:other.activity_type});
            }
            self.activity_type=other.activity_type;
        }
        self.always_on_top=other.always_on_top;
        self.rotation=other.rotation;
        self.display_windowing_mode=other.display_windowing_mode;
        Ok(())
    }
    /// Original WindowConfiguration.toString, including its mRotation guard for
    /// the display-rotation text. This renders values, not WindowManager state.
    pub fn diagnostic_string(&self) -> String {
        fn rect(value: &Rect) -> String {
            format!("Rect({}, {} - {}, {})", value.left, value.top, value.right, value.bottom)
        }
        fn named(value: i32, names: &[(i32, &str)]) -> String {
            names.iter().find_map(|(key, name)| (*key == value).then_some(*name))
                .map(str::to_owned).unwrap_or_else(|| value.to_string())
        }
        let rotation = |value| named(value, &[(0, "ROTATION_0"), (1, "ROTATION_90"),
            (2, "ROTATION_180"), (3, "ROTATION_270")]);
        let mode = Self::windowing_mode_to_string;
        format!("{{ mBounds={} mAppBounds={} mMaxBounds={} mDisplayRotation={} mWindowingMode={} mDisplayWindowingMode={} mActivityType={} mAlwaysOnTop={} mRotation={}}}",
            rect(&self.bounds), self.app_bounds.as_ref().map(rect).unwrap_or_else(|| "null".into()),
            rect(&self.max_bounds),
            if self.rotation == -1 { "undefined".into() } else { rotation(self.display_rotation) },
            mode(self.windowing_mode), mode(self.display_windowing_mode),
            named(self.activity_type, &[(0, "undefined"), (1, "standard"), (2, "home"),
                (3, "recents"), (4, "assistant"), (5, "dream")]),
            named(self.always_on_top, &[(0, "undefined"), (1, "on"), (2, "off")]),
            if self.rotation == -1 { "undefined".into() } else { rotation(self.rotation) })
    }

    /// Original useWindowFrameForBackdrop; undefined/fullscreen do not use the frame.
    pub fn use_window_frame_for_backdrop(&self) -> bool {
        self.windowing_mode == 5 || self.windowing_mode == 2
    }

    /// Original size-based scaleBounds, in bounds/maxBounds/appBounds order.
    /// Width and height are rounded separately, not the four Rect.scale edges.
    pub fn scale(&mut self, scale: f32) {
        fn scale_bounds(bounds: &mut Rect, scale: f32) {
            let width = bounds.right.wrapping_sub(bounds.left);
            let height = bounds.bottom.wrapping_sub(bounds.top);
            bounds.left = (bounds.left as f32 * scale + 0.5) as i32;
            bounds.top = (bounds.top as f32 * scale + 0.5) as i32;
            bounds.right = bounds.left.wrapping_add((width as f32 * scale + 0.5) as i32);
            bounds.bottom = bounds.top.wrapping_add((height as f32 * scale + 0.5) as i32);
        }
        scale_bounds(&mut self.bounds, scale);
        scale_bounds(&mut self.max_bounds, scale);
        if let Some(bounds) = &mut self.app_bounds { scale_bounds(bounds, scale); }
    }

    /// Original static WindowConfiguration.inMultiWindowMode(windowingMode).
    pub fn in_multi_window_mode(windowing_mode: i32) -> bool {
        windowing_mode != 0 && windowing_mode != 1
    }

    /// API-34 `diff(other, compareUndefined)`. Bounds and max bounds are always
    /// compared; an undefined value in another field is ignored unless requested.
    /// Neither retained value is modified.
    pub fn diff(&self, other: &Self, compare_undefined: bool) -> u64 {
        let mut changes = 0_u64;
        if self.bounds != other.bounds { changes |= 1; }
        if (compare_undefined || other.app_bounds.is_some())
            && self.app_bounds != other.app_bounds { changes |= 2; }
        if self.max_bounds != other.max_bounds { changes |= 4; }
        if (compare_undefined || other.windowing_mode != 0)
            && self.windowing_mode != other.windowing_mode { changes |= 8; }
        if (compare_undefined || other.activity_type != 0)
            && self.activity_type != other.activity_type { changes |= 16; }
        if (compare_undefined || other.always_on_top != 0)
            && self.always_on_top != other.always_on_top { changes |= 32; }
        if (compare_undefined || other.rotation != -1)
            && self.rotation != other.rotation { changes |= 64; }
        if (compare_undefined || other.display_windowing_mode != 0)
            && self.display_windowing_mode != other.display_windowing_mode { changes |= 128; }
        if (compare_undefined || other.display_rotation != -1)
            && self.display_rotation != other.display_rotation { changes |= 256; }
        changes
    }

    /// Original WindowConfiguration.dumpDebug field order and null-app-bounds distinction.
    pub fn dump_debug(&self, output: &mut crate::native_proto_output::Output, field: u32)
        -> Result<(), crate::native_proto_output::Error> {
        output.message(field, |output| {
            if let Some(bounds) = &self.app_bounds {
                bounds.dump_debug(output, 1)?;
            }
            output.int32(2, self.windowing_mode)?;
            output.int32(3, self.activity_type)?;
            self.bounds.dump_debug(output, 4)?;
            self.max_bounds.dump_debug(output, 5)
        })
    }

    /// Original WindowConfiguration.readFromProto mutates this retained value in wire
    /// order. APP_BOUNDS creates a Rect before its nested parse, retaining a partial
    /// rectangle after failure; the outer message always ends in finally.
    pub fn read_from_proto(&mut self, input: &mut native_proto_input::Input<'_>, field: i32)
        -> Result<(), native_proto_input::Error> {
        let token = input.start(field)?;
        let parsed = (|| -> Result<(), native_proto_input::Error> {
            loop {
                match input.next_field()? {
                    -1 => return Ok(()),
                    1 => {
                        self.app_bounds = Some(Rect::default());
                        self.app_bounds.as_mut().expect("just set app bounds")
                            .read_from_proto(input, 1)?;
                    }
                    2 => self.windowing_mode = input.read_int(2)?,
                    3 => self.activity_type = input.read_int(3)?,
                    4 => self.bounds.read_from_proto(input, 4)?,
                    5 => self.max_bounds.read_from_proto(input, 5)?,
                    _ => {}
                }
            }
        })();
        input.end(token)?;
        parsed
    }

    /// Applies defined fields in original order, returning WINDOW_CONFIG bits.
    /// is_system is the original ActivityThread.isSystem fact, not a UID-based substitute.
    pub fn update_from(&mut self, delta: &Self, is_system: bool) -> Result<u32, String> {
        self.update_from_with(delta, is_system, |_, _| "Can't change activity type once set".to_owned())
    }

    /// Original updateFrom with its IllegalStateException object and message.
    /// Earlier fields remain committed if setActivityType rejects the delta.
    pub fn update_from_owned(&mut self, delta: &Self, is_system: bool)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.update_from_with(delta, is_system, |current, activity_type| {
            let message = format!("Can't change activity type once set: {} activityType={}",
                current.original_string(), activity_type_name(activity_type));
            native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
        })
    }

    /// Same original update, deferring only the failure factory until after the
    /// enclosing actual Configuration field loan has ended.
    pub fn update_from_deferred(&mut self,delta:&Self,is_system:bool)->Result<u32,SetToError>{
        self.update_from_with(delta,is_system,|current,attempted_activity_type|
            SetToError{prefix:current.clone(),attempted_activity_type})
    }

    fn update_from_with<E>(&mut self, delta: &Self, is_system: bool,
        illegal_activity_type: impl FnOnce(&Self, i32) -> E) -> Result<u32, E> {
        let mut changes = 0;
        if !delta.bounds.is_empty() && self.bounds != delta.bounds {
            self.bounds = delta.bounds; changes |= 1;
        }
        if delta.app_bounds.is_some() && self.app_bounds != delta.app_bounds {
            self.app_bounds = delta.app_bounds; changes |= 2;
        }
        if !delta.max_bounds.is_empty() && self.max_bounds != delta.max_bounds {
            self.max_bounds = delta.max_bounds; changes |= 4;
        }
        if delta.windowing_mode != 0 && self.windowing_mode != delta.windowing_mode {
            self.windowing_mode = delta.windowing_mode; changes |= 8;
        }
        if delta.activity_type != 0 && self.activity_type != delta.activity_type {
            if is_system && self.activity_type != 0 {
                return Err(illegal_activity_type(self, delta.activity_type));
            }
            self.activity_type = delta.activity_type; changes |= 16;
        }
        if delta.always_on_top != 0 && self.always_on_top != delta.always_on_top {
            self.always_on_top = delta.always_on_top; changes |= 32;
        }
        if delta.rotation != -1 && self.rotation != delta.rotation {
            self.rotation = delta.rotation; changes |= 64;
        }
        if delta.display_windowing_mode != 0 && self.display_windowing_mode != delta.display_windowing_mode {
            self.display_windowing_mode = delta.display_windowing_mode; changes |= 128;
        }
        if delta.display_rotation != -1 && self.display_rotation != delta.display_rotation {
            self.display_rotation = delta.display_rotation; changes |= 256;
        }
        Ok(changes)
    }

    fn original_string(&self) -> String {
        fn rect(value: &Rect) -> String {
            format!("Rect({}, {} - {}, {})", value.left, value.top, value.right, value.bottom)
        }
        fn mode(value: i32) -> String {
            match value { 0 => "undefined".into(), 1 => "fullscreen".into(),
                2 => "pinned".into(), 5 => "freeform".into(), 6 => "multi-window".into(),
                _ => value.to_string() }
        }
        fn rotation(value: i32) -> String {
            match value { 0 => "ROTATION_0".into(), 1 => "ROTATION_90".into(),
                2 => "ROTATION_180".into(), 3 => "ROTATION_270".into(), _ => value.to_string() }
        }
        let always = match self.always_on_top { 0 => "undefined".to_owned(), 1 => "on".to_owned(),
            2 => "off".to_owned(), other => other.to_string() };
        // The original formatter tests mRotation for BOTH rotation terms.
        format!("{{ mBounds={} mAppBounds={} mMaxBounds={} mDisplayRotation={} mWindowingMode={} mDisplayWindowingMode={} mActivityType={} mAlwaysOnTop={} mRotation={}}}",
            rect(&self.bounds), self.app_bounds.as_ref().map(rect).unwrap_or_else(|| "null".into()),
            rect(&self.max_bounds), if self.rotation == -1 { "undefined".into() } else { rotation(self.display_rotation) },
            mode(self.windowing_mode), mode(self.display_windowing_mode), activity_type_name(self.activity_type),
            always, if self.rotation == -1 { "undefined".into() } else { rotation(self.rotation) })
    }
}

fn activity_type_name(value: i32) -> String {
    match value { 0 => "undefined".into(), 1 => "standard".into(), 2 => "home".into(),
        3 => "recents".into(), 4 => "assistant".into(), 5 => "dream".into(), _ => value.to_string() }
}

impl WindowConfiguration {
    /// Original WindowConfiguration.activityTypeToString, without changing any mode/state.
    pub fn activity_type_to_string(kind:i32)->String {
        match kind {0=>"undefined",1=>"standard",2=>"home",3=>"recents",4=>"assistant",5=>"dream",_=>return kind.to_string()}.to_owned()
    }
}
