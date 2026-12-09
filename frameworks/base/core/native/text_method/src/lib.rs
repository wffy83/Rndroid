// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text.method behavior on the actual Text/View allocations.
//! Buffer, span and selection state remain in the shared android.text owner.
mod replacement;
mod all_caps;
pub use all_caps::AllCapsTransformationMethod;
/// Same original MetaKeyKeyListener class owner, shared with Layout's cursor.
pub mod meta_key {
    pub use crate::native_text_method_meta::{on_key_down, on_key_up};
    pub(crate) use crate::native_text_method_meta::{
        adjust_after_keypress, get_meta_state, get_meta_states, is_selecting_meta_tracker,
        reset_locked, reset_meta_state, stop_selecting, SELECTING, SHIFT,
    };
}
pub use replacement::SingleLineTransformationMethod;
#[cfg(not(native_framework_libcore))]
pub use replacement::{HideReturnsTransformationMethod, ReplacementCharacters, ReplacementTransformationMethod};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Span, SpanObject, Text, TextLease, TextRef};
use crate::native_view::ViewObject;
use std::sync::Arc;
mod key_listener;
mod key_deletion;
mod movement;
mod word_iterator;
pub use key_listener::{Capitalize, KeyListener, TextKeyListener};
pub use key_deletion::KeyDeletionTarget;
mod text_key_sdk;
pub use movement::{ArrowKeyMovementMethod, MovementKeyTarget, MovementMethod, MovementTouchTarget};

/// Original onFocusChanged argument family, borrowing the same View/text/Rect.
pub struct TransformationFocus<'a> {
    /// Same nullable View argument.
    pub view: Option<&'a dyn ViewObject>,
    /// Same nullable source CharSequence.
    pub source: Option<&'a dyn Text>,
    /// Original focus flag.
    pub focused: bool,
    /// Original direction value.
    pub direction: i32,
    /// Same mutable Rect fields, not a replacement focus rectangle.
    pub previous_rect: Option<&'a mut [i32; 4]>,
}
/// Original TransformationMethod, implemented by the actual span/object.
pub trait TransformationMethod: SpanObject {
    /// Original source transformation; live Editable inputs stay live.
    fn get_transformation(&self, source: Option<TextRef>, view: Option<&dyn ViewObject>)
        -> Result<Option<TextLease>, CallbackFailure>;
    /// Original focus callback, without a new queue/thread or swallowed failure.
    fn on_focus_changed(&self, arguments: TransformationFocus<'_>) -> Result<(), CallbackFailure>;
    /// Same object's actual TransformationMethod2 capability, if present.
    fn method2(&self) -> Option<&dyn TransformationMethod2> { None }
    /// Original PasswordTransformationMethod class fact. A custom method is
    /// not a password transformation merely because it changes the text.
    fn is_password_transformation(&self) -> bool { false }
}
/// Original TransformationMethod2's length-restriction control.
pub trait TransformationMethod2: TransformationMethod {
    /// Original setter may be overridden and throw; it is not a success flag.
    fn set_length_changes_allowed(&self, allowed: bool) -> Result<(), CallbackFailure>;
}
/// Resident references to the SAME concrete transformation allocation. The two
/// Rust projections do not allocate an Android adapter or keep a View root.
#[derive(Clone)]
pub struct Transformation { method: Arc<dyn TransformationMethod>, span: Span }
/// Original outward method reference. The same concrete method and its actual
/// source remain alive through the complete external use, not only the getter.
#[derive(Clone)]
pub struct TransformationLease { method: Transformation, _root: crate::native_spannable::SpanLease }
impl TransformationLease {
    /// Same resident allocation for an original field assignment. Keep this
    /// lease until the whole current consumer has finished its callbacks.
    pub fn resident(&self) -> Transformation { self.method.clone() }
    /// Same actual virtual receiver, under this outward source lease.
    pub fn method(&self) -> &dyn TransformationMethod { self.method.method() }

}
impl Transformation {
    /// Projects one concrete original allocation onto its method and SpanObject.
    pub fn new<T: TransformationMethod + 'static>(method: Arc<T>) -> Self {
        Self { method: method.clone(), span: Span::new(method) }
    }
    /// Same original span used when TextView attaches its transformation.
    pub fn span(&self) -> &Span { &self.span }
    /// Same actual object identity, never a method-facet/envelope address.
    pub fn same_object(&self, other: &Self) -> bool { self.span.same_object(&other.span) }
    /// Actual method read, for original capability/type checks.
    pub fn method(&self) -> &dyn TransformationMethod { self.method.as_ref() }
    /// Original external reference retains this method's actual whole source.
    pub fn rooted(&self) -> Result<TransformationLease, CallbackFailure> {
        Ok(TransformationLease { method: self.clone(), _root: self.span.rooted()? })
    }
    /// Roots the same external callback source through return.
    pub fn transform(&self, source: Option<TextRef>, view: Option<&dyn ViewObject>)
        -> Result<Option<TextLease>, CallbackFailure> {
        // The incoming argument remains an ordinary strong Java reference for
        // the whole virtual call. Its resident field form is not that root.
        self.span.rooted().and_then(|span| span.call(|_| self.method.get_transformation(source, view)))
    }
    /// Same original focus callback and source-release order.
    pub fn focus_changed(&self, arguments: TransformationFocus<'_>) -> Result<(), CallbackFailure> {
        self.span.rooted()?.call(|_| self.method.on_focus_changed(arguments))
    }
    /// Original capability check, then real Method2 setter.
    pub fn set_length_changes_allowed(&self, allowed: bool) -> Result<(), CallbackFailure> {
        if let Some(method) = self.method.method2() {
            self.span.rooted()?.call(|_| method.set_length_changes_allowed(allowed))?;
        }
        Ok(())
    }
}
