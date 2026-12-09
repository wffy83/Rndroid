// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/transition/Transition.java
// Copyright (C) 2013 The Android Open Source Project

//! Original Transition/TransitionSet construction and TransitionInflater's resource path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, ThemedTypedArray, XmlResourceParser};
use crate::native_view::ViewContext;
use std::sync::{Arc, Mutex, Weak};
mod visibility;
pub(crate) mod sdk;
pub(crate) use visibility::VisibilityTransition;
mod reveal_ids { include!(concat!(env!("OUT_DIR"), "/epicenter_reveal_ids.rs")); }

#[derive(Clone, Copy)]
enum Kind { Set, Fade, EpicenterReveal, ChangeBounds, ChangeTransform, ChangeClipBounds, ChangeImageTransform }

/// One original Transition allocation; a set owns its actual child allocations.
pub struct Transition {
    kind: Kind,
    fields: Mutex<Fields>,
}
#[allow(dead_code)]
#[derive(Clone)]
struct Fields {
    name: &'static str,
    duration: i64,
    start_delay: i64,
    interpolator: Option<native_interpolator_client::Interpolator>,
    target_ids: Vec<i32>,
    targets: Vec<crate::native_view::ViewReference>,
    target_names: Option<Vec<Vec<u16>>>,
    target_types: Option<Vec<String>>,
    target_id_excludes: Option<Vec<i32>>,
    target_excludes: Option<Vec<crate::native_view::ViewReference>>,
    target_type_excludes: Option<Vec<String>>,
    target_name_excludes: Option<Vec<Vec<u16>>>,
    target_id_child_excludes: Option<Vec<i32>>,
    target_child_excludes: Option<Vec<crate::native_view::ViewReference>>,
    target_type_child_excludes: Option<Vec<String>>,
    // Original default order NAME, INSTANCE, ID, ITEM_ID. No consumer mutates
    // the shared Java default array; setMatchOrder replaces the same field.
    match_order: Vec<i32>,
    parent: Option<Weak<Transition>>,
    scene_root: Option<crate::native_view::ViewReference>,
    can_remove_views: bool,
    current_animators: Vec<native_application_abi::SharedReference>,
    num_instances: i32,
    paused: bool,
    ended: bool,
    listeners: Option<Vec<native_application_abi::SharedReference>>,
    animators: Vec<native_application_abi::SharedReference>,
    children: Vec<Arc<Transition>>,
    play_together: bool,
    started: bool,
    current_listeners: i32,
    change_flags: i32,
    visibility_mode: i32,
    reveal_interpolators: Option<[native_interpolator_client::Interpolator; 3]>,
    suppress_layout: bool,
    temporary_location: [i32; 2],
    resize_clip: bool,
    reparent: bool,
    use_overlay: bool,
    temporary_matrix: Option<Arc<crate::native_graphics_matrix_client::Matrix>>,
}
impl Transition {
    /// Original empty TransitionSet constructor, including its superclass defaults.
    pub fn empty_set() -> Arc<Self> { Self::new(Kind::Set) }
    fn new(kind: Kind) -> Arc<Self> {
        Self::new_with_fields(kind, true)
    }

    // XML subclass initializers run only after Transition(context, attrs) has
    // completed; Matrix construction is not hoisted across its resource reads.
    fn new_with_fields(kind: Kind, initialize_subclass: bool) -> Arc<Self> {
        let name = match kind {
            Kind::Set => "android.transition.TransitionSet",
            Kind::Fade => "android.transition.Fade",
            Kind::EpicenterReveal => "com.android.internal.transition.EpicenterTranslateClipReveal",
            Kind::ChangeBounds => "android.transition.ChangeBounds",
            Kind::ChangeTransform => "android.transition.ChangeTransform",
            Kind::ChangeClipBounds => "android.transition.ChangeClipBounds",
            Kind::ChangeImageTransform => "android.transition.ChangeImageTransform",
        };
        Arc::new(Self { kind, fields: Mutex::new(Fields {
            name, duration: -1, start_delay: -1, interpolator: None,
            target_ids: Vec::new(), targets: Vec::new(), target_names: None, target_types: None,
            target_id_excludes: None, target_excludes: None, target_type_excludes: None,
            target_name_excludes: None, target_id_child_excludes: None, target_child_excludes: None,
            target_type_child_excludes: None, match_order: vec![2, 1, 3, 4], parent: None,
            scene_root: None, can_remove_views: false, current_animators: Vec::new(),
            num_instances: 0, paused: false, ended: false, listeners: None, animators: Vec::new(),
            children: Vec::new(), play_together: true, started: false, current_listeners: 0,
            change_flags: 0, visibility_mode: 3, reveal_interpolators: None, suppress_layout: true,
            temporary_location: [0, 0], resize_clip: false,
            reparent: matches!(kind, Kind::ChangeTransform), use_overlay: true,
            temporary_matrix: if initialize_subclass && matches!(kind, Kind::ChangeTransform) {
                Some(Arc::new(crate::native_graphics_matrix_client::Matrix::new()))
            } else { None },
        }) })
    }

    /// Original TransitionSet count; a non-set is not reinterpreted as a set.
    pub fn transition_count(&self) -> Option<usize> {
        matches!(self.kind, Kind::Set).then(||
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).children.len())
    }

    pub(crate) fn clone_transition(&self) -> Arc<Self> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let children = std::mem::take(&mut fields.children);
        fields.current_animators.clear();
        fields.animators.clear();
        let copy = Arc::new(Self { kind: self.kind, fields: Mutex::new(fields) });
        for child in children { copy.add_transition(child.clone_transition()); }
        copy
    }

    fn set_duration(&self, duration: i64) {
        let children = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.duration = duration;
            fields.children.clone()
        };
        if duration >= 0 { for child in children { child.set_duration(duration); } }
    }

    fn set_interpolator(&self, interpolator: Option<native_interpolator_client::Interpolator>) {
        let children = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if matches!(self.kind, Kind::Set) { fields.change_flags |= 1; }
            fields.interpolator = interpolator.clone();
            fields.children.clone()
        };
        for child in children { child.set_interpolator(interpolator.clone()); }
    }

    fn add_transition(self: &Arc<Self>, child: Arc<Self>) {
        let (duration, interpolator) = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.children.push(child.clone());
            (fields.duration, (fields.change_flags & 1 != 0).then(|| fields.interpolator.clone()))
        };
        child.fields.lock().unwrap_or_else(|error| error.into_inner()).parent = Some(Arc::downgrade(self));
        if duration >= 0 { child.set_duration(duration); }
        if let Some(interpolator) = interpolator { child.set_interpolator(interpolator); }
    }

    fn set_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        if mode & !3 != 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Only MODE_IN and MODE_OUT flags are allowed".to_utf16_vec()))); }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).visibility_mode = mode;
        Ok(())
    }

    unsafe fn from_xml<C: ViewContext + ?Sized>(kind: Kind, context: &C, parser: &mut XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        let transition = Self::new_with_fields(kind, false);
        let mut base = obtain(context, parser, &r::TRANSITION)?;
        let duration = base.get_int(r::TRANSITION_DURATION, -1)? as i64;
        if duration >= 0 { transition.set_duration(duration); }
        let start_delay = base.get_int(r::TRANSITION_STARTDELAY, -1)? as i64;
        if start_delay > 0 {
            transition.fields.lock().unwrap_or_else(|error| error.into_inner()).start_delay = start_delay;
        }
        // The original constructor uses Animator_interpolator against this array.
        let interpolator = base.get_resource_id(r::ANIMATOR_INTERPOLATOR, 0).map_err(legacy_failure)?;
        if interpolator > 0 {
            transition.set_interpolator(crate::native_view::load_context_interpolator(context, interpolator as u32)?);
        }
        if let Some(order) = base.get_string(r::TRANSITION_MATCHORDER).map_err(legacy_failure)? {
            transition.fields.lock().unwrap_or_else(|error| error.into_inner()).match_order = match_order(&order)?;
        }
        base.recycle().map_err(legacy_failure)?;
        match kind {
            Kind::Set => {
                let mut array = obtain(context, parser, &r::TRANSITIONSET)?;
                let ordering = array.get_int(r::TRANSITIONSET_TRANSITIONORDERING, 0)?;
                match ordering {
                    0 | 1 => transition.fields.lock().unwrap_or_else(|error| error.into_inner())
                        .play_together = ordering == 0,
                    _ => return Err(android_runtime(&format!(
                        "Invalid parameter for TransitionSet ordering: {ordering}"))),
                }
                array.recycle().map_err(legacy_failure)?;
            }
            Kind::Fade | Kind::EpicenterReveal => {
                let mut visibility = obtain(context, parser, &r::VISIBILITYTRANSITION)?;
                let mode = visibility.get_int(r::VISIBILITYTRANSITION_TRANSITIONVISIBILITYMODE, 0)?;
                visibility.recycle().map_err(legacy_failure)?;
                if mode != 0 { transition.set_mode(mode)?; }
                if matches!(kind, Kind::Fade) {
                    let mut fade = obtain(context, parser, &r::FADE)?;
                    let mode = transition.fields.lock().unwrap_or_else(|error| error.into_inner()).visibility_mode;
                    transition.set_mode(fade.get_int(r::FADE_FADINGMODE, mode)?)?;
                    fade.recycle().map_err(legacy_failure)?;
                } else {
                    let mut array = obtain(context, parser, &reveal_ids::EPICENTERTRANSLATECLIPREVEAL)?;
                    let load = |index, x1, y1, x2, y2| -> Result<_, CallbackFailure> {
                        let resource = array.get_resource_id_classified(index, 0)?;
                        if resource != 0 {
                            if let Some(value) = unsafe { crate::native_view::load_context_interpolator(context, resource as u32)? } {
                                return Ok(value);
                            }
                        }
                        crate::native_interpolator_owner::shared_cubic(x1, y1, x2, y2)
                            .map(|value| value.into_api_owned()).map_err(CallbackFailure::new)
                    };
                    let interpolators = [
                        load(reveal_ids::EPICENTERTRANSLATECLIPREVEAL_INTERPOLATORX, 0.0, 0.0, 0.2, 1.0)?,
                        load(reveal_ids::EPICENTERTRANSLATECLIPREVEAL_INTERPOLATORY, 0.4, 0.0, 0.2, 1.0)?,
                        load(reveal_ids::EPICENTERTRANSLATECLIPREVEAL_INTERPOLATORZ, 0.4, 0.0, 0.2, 1.0)?,
                    ];
                    array.recycle_classified()?;
                    transition.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reveal_interpolators = Some(interpolators);
                }
            }
            Kind::ChangeBounds => {
                let mut array = obtain(context, parser, &r::CHANGEBOUNDS)?;
                let resize_clip = array.get_boolean_classified(r::CHANGEBOUNDS_RESIZECLIP, false)?;
                array.recycle().map_err(legacy_failure)?;
                transition.fields.lock().unwrap_or_else(|error| error.into_inner()).resize_clip = resize_clip;
            }
            Kind::ChangeTransform => {
                let matrix = crate::native_graphics_matrix_client::Matrix::new();
                transition.fields.lock().unwrap_or_else(|error| error.into_inner())
                    .temporary_matrix = Some(Arc::new(matrix));
                let mut array = obtain(context, parser, &r::CHANGETRANSFORM)?;
                let overlay = array.get_boolean_classified(r::CHANGETRANSFORM_REPARENTWITHOVERLAY, true)?;
                transition.fields.lock().unwrap_or_else(|error| error.into_inner()).use_overlay = overlay;
                let reparent = array.get_boolean_classified(r::CHANGETRANSFORM_REPARENT, true)?;
                transition.fields.lock().unwrap_or_else(|error| error.into_inner()).reparent = reparent;
                array.recycle().map_err(legacy_failure)?;
            }
            Kind::ChangeClipBounds | Kind::ChangeImageTransform => {}
        }
        Ok(transition)
    }
}

/// Original manager's two initially empty Scene maps. No scene transition is run
/// by new TransitionManager or by PhoneWindow.installDecor.
pub struct TransitionManager {
    _scene_transitions: Mutex<Vec<(native_application_abi::SharedReference, Option<Arc<Transition>>)>>,
    _scene_pair_transitions: Mutex<Vec<(native_application_abi::SharedReference,
        Vec<(native_application_abi::SharedReference, Option<Arc<Transition>>)>)>>,
}
static DEFAULT_TRANSITION: Mutex<Option<Arc<Transition>>> = Mutex::new(None);
impl TransitionManager {
    /// Initializes the same class-wide AutoTransition exactly once, then the original maps.
    pub fn new() -> Self {
        let mut default = DEFAULT_TRANSITION.lock().unwrap_or_else(|error| error.into_inner());
        if default.is_none() {
            let auto = Transition::new(Kind::Set);
            auto.fields.lock().unwrap_or_else(|error| error.into_inner()).name = "android.transition.AutoTransition";
            auto.fields.lock().unwrap_or_else(|error| error.into_inner()).play_together = false;
            let fade_out = Transition::new(Kind::Fade);
            fade_out.fields.lock().unwrap_or_else(|error| error.into_inner()).visibility_mode = 2;
            auto.add_transition(fade_out);
            auto.add_transition(Transition::new(Kind::ChangeBounds));
            let fade_in = Transition::new(Kind::Fade);
            fade_in.fields.lock().unwrap_or_else(|error| error.into_inner()).visibility_mode = 1;
            auto.add_transition(fade_in);
            *default = Some(auto);
        }
        drop(default);
        Self { _scene_transitions: Mutex::new(Vec::new()), _scene_pair_transitions: Mutex::new(Vec::new()) }
    }
}
impl Default for TransitionManager { fn default() -> Self { Self::new() } }

/// Original TransitionInflater.from(context).inflateTransition. Resource acquisition
/// is outside the parser catch; the same cursor is closed in the original finally.
/// Borrow the actual Context facet directly, including WindowContext implementors;
/// no trait-object upcast or replacement Context is needed.
/// # Safety
/// Virtual getters, all parser advances and class constructors stay serialized on
/// the actual Context owner; the caller retains its component/image throughout.
pub unsafe fn inflate_transition<C: ViewContext + ?Sized>(context: &C, id: u32)
    -> Result<Option<Arc<Transition>>, CallbackFailure> {
    let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut parser = resources.xml(id).map_err(resource_failure)?;
    let result = create_from_xml(context, &mut parser, 0, None).map_err(|failure| match failure {
        InflationFailure::Parser(error) => parser_failure(error),
        InflationFailure::Original(original) => original,
    });
    // The original catch constructs its wrapper here, outside recursive parsing and
    // constructors but before the finally closes this same cursor.
    parser.close();
    result
}

enum InflationFailure {
    Parser(native_resources_read_abi::ResourceReadError),
    Original(CallbackFailure),
}
impl From<CallbackFailure> for InflationFailure {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}

unsafe fn create_from_xml<C: ViewContext + ?Sized>(context: &C, parser: &mut XmlResourceParser,
    depth: i32, parent: Option<&Arc<Transition>>) -> Result<Option<Arc<Transition>>, InflationFailure> {
    let mut transition = None;
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            native_system_resources_client::ClassifiedXmlResourceError::Parser(error) => InflationFailure::Parser(error),
            native_system_resources_client::ClassifiedXmlResourceError::Resource(error) =>
                InflationFailure::Original(resource_failure(error)),
        })?;
        if event.event_type == 1 || event.event_type == 3 && event.depth <= depth { break; }
        if event.event_type != 2 { continue; }
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let kind = match name {
            "fade" => Kind::Fade,
            "changeBounds" => Kind::ChangeBounds,
            "changeImageTransform" => Kind::ChangeImageTransform,
            "changeTransform" => Kind::ChangeTransform,
            "changeClipBounds" => Kind::ChangeClipBounds,
            "transitionSet" => Kind::Set,
            "transition" => {
                let class = parser.attribute_value_original(None, "class")?;
                if class.as_ref().is_some_and(|class| class.iter().copied().eq("com.android.internal.transition.EpicenterTranslateClipReveal".encode_utf16())) {
                    Kind::EpicenterReveal
                } else {
                    return Err(unpaired("the selected TransitionInflater class has no admitted constructor").into());
                }
            }
            "targets" | "arcMotion" | "pathMotion" | "patternPathMotion"
            | "slide" | "explode" | "autoTransition" | "recolor" | "changeScroll" =>
                return Err(unpaired("the selected TransitionInflater tag has no admitted constructor").into()),
            _ => return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Unknown scene name: {name}").to_utf16_vec())).into()),
        };
        let child = Transition::from_xml(kind, context, parser)?;
        // XmlBlock.Parser.isEmptyElementTag is always false. Recurse on the same
        // cursor even for a compiled self-closing tag; its END_TAG ends this call.
        create_from_xml(context, parser, event.depth, Some(&child))?;
        if let Some(parent) = parent {
            if matches!(parent.kind, Kind::Set) { parent.add_transition(child); transition = None; }
            else { return Err(inflate_exception(Some(
                &"Could not add transition to another transition.".to_utf16_vec()), None).into()); }
        } else { transition = Some(child); }
    }
    Ok(transition)
}

unsafe fn obtain<C: ViewContext + ?Sized>(context: &C, parser: &mut XmlResourceParser, attrs: &[u32])
    -> Result<ThemedTypedArray, CallbackFailure> {
    // Context.obtainStyledAttributes evaluates this actual virtual Theme each time.
    let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    theme.obtain_styled_attributes_xml(parser, attrs, 0, 0).map_err(legacy_failure)
}

fn match_order(text: &str) -> Result<Vec<i32>, CallbackFailure> {
    let mut order = Vec::new();
    // StringTokenizer ignores empty comma-delimited tokens; String.trim removes
    // only UTF16 values <= U+0020, not Rust's larger Unicode whitespace class.
    for token in text.split(',').filter(|token| !token.is_empty()) {
        let token = token.trim_matches(|character| character <= '\u{20}');
        if token.is_empty() { continue; }
        let value = if token.eq_ignore_ascii_case("id") { 3 }
            else if token.eq_ignore_ascii_case("instance") { 1 }
            else if token.eq_ignore_ascii_case("name") || token.eq_ignore_ascii_case("viewName") { 2 }
            else if token.eq_ignore_ascii_case("itemId") { 4 }
            else { return Err(inflate_exception(Some(&format!(
                "Unknown match type in matchOrder: '{token}'").to_utf16_vec()), None)); };
        order.push(value);
    }
    // setMatchOrder validates duplicates only after parseMatchOrder has consumed
    // every token; a later unknown token must retain its original InflateException.
    for index in 0..order.len() {
        if order[..index].contains(&order[index]) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"matches contains a duplicate value".to_utf16_vec())));
        }
    }
    Ok(if order.is_empty() { vec![2, 1, 3, 4] } else { order })
}

fn parser_failure(error: native_resources_read_abi::ResourceReadError) -> CallbackFailure {
    let original = resource_failure(error);
    let message = native_throwable_sdk::borrowed_readout(&original).and_then(|readout| unsafe {
        readout.root()?.description.as_ref()?.nullable_message().ok()
            .map(|message| message.map(<[u16]>::to_vec))
    });
    let Some(message) = message else { return original; }; // Existing unavailable readout remains explicit.
    inflate_exception(message.as_deref(), Some(original))
}
fn resource_failure(mut error: native_resources_read_abi::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}
fn legacy_failure(message: String) -> CallbackFailure { CallbackFailure::new(
    native_resources_read_abi::ResourceReadError { not_found: false, message, original: None }) }

fn inflate_exception(message: Option<&[u16]>, cause: Option<CallbackFailure>) -> CallbackFailure {
    exception("android.view.InflateException", message, cause,
        native_throwable_text_abi::CatchMembership::InflateException)
}
fn android_runtime(message: &str) -> CallbackFailure {
    exception("android.util.AndroidRuntimeException", Some(&message.to_utf16_vec()), None,
        native_throwable_text_abi::CatchMembership::Other)
}
fn exception(class: &'static str, message: Option<&[u16]>, cause: Option<CallbackFailure>,
    membership: native_throwable_text_abi::CatchMembership) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, caused, BorrowedException, Cause, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf16(class, message)
        .with_catch_membership(membership).with_parcel_exception_code(0);
    let cause = cause.map(|cause| {
        let original = native_binder_failure_sdk::callback_failure_local_exception(cause);
        let operations = unsafe { *original.readout().cast::<LocalExceptionReadout>() };
        let (context, _, _, release) = original.into_raw_parts();
        Cause { context, release: Some(release), describe: operations.describe,
            print_stack: operations.print_stack, readout: BorrowedException { context, operations } }
    });
    let has_cause = cause.is_some();
    let data = unsafe { match cause {
        Some(cause) => caused::native_throwable_caused_create(description, trace, cause),
        None => leaf::native_throwable_leaf_create(description, trace),
    } };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data,
            retain: if has_cause { caused::native_throwable_caused_retain } else { leaf::native_throwable_leaf_retain },
            release: if has_cause { caused::native_throwable_caused_release } else { leaf::native_throwable_leaf_release },
            readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                describe: None,
                print_stack: Some(if has_cause { caused::native_throwable_caused_print } else { leaf::native_throwable_leaf_print }),
                leaf_view: if has_cause { None } else { Some(leaf::native_throwable_leaf_view) },
                root_view: if has_cause { Some(caused::native_throwable_caused_root_view) } else { None },
                get_cause: if has_cause { Some(caused::native_throwable_caused_get_cause) } else { None },
                runtime_exception: true, java_error: false, thread_death: false,
                unknown_host: false, dead_system: false,
            } },
        }, failure: std::ptr::null_mut(),
    }) }
}
fn unpaired(part: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(part)) }
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "original Transition construction is not paired: {}", self.0)
    }
}
impl std::error::Error for Unpaired {}
