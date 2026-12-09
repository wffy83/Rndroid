// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewRootInsetsControllerHost's lazy applier and RT-ordered leash
//! release. It uses the actual attached View's Root and the existing renderer
//! frame slot; no additional queue, native object or source authority exists.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_hardware_renderer::{FrameDrawingCallback, FrameCommitCallback};
use crate::native_sync_rt_surface_transaction_applier::{SurfaceParams, SyncRtSurfaceTransactionApplier};

impl RootInsetsHost {
    pub(super) unsafe fn apply_surface_parameters(&self, params: Vec<SurfaceParams>) -> Result<(), CallbackFailure> {
        let root = self.root();
        if root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"View of the ViewRootImpl is not initiated.".to_utf16_vec())));
        }
        if self.applier.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let view = root.live_view()?;
            // Original targetView.getViewRootImpl happens only at construction.
            // An unattached View captures null, not the enclosing Host's Root.
            let target = view.view().get_view_root_impl()?;
            let applier = SyncRtSurfaceTransactionApplier::new(target.as_ref());
            let previous = self.applier.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(applier);
            drop(previous);
        }
        let view = root.live_view()?;
        let hardware = view.view().attach_info().map_or(false, |attach|
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hardware_accelerated);
        if hardware && root.host_visibility() == 0 {
            let applier = self.applier.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            applier.schedule_apply(&params)
        } else {
            let mut transaction = native_surface_control::Transaction::new();
            let applier = self.applier.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            applier.apply_parameters(&mut transaction, &params)?;
            transaction.apply();
            Ok(())
        }
    }
    pub(super) unsafe fn release_surface_from_rt(&self, surface: &native_surface_control::SurfaceControl)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let hardware = view.map_or(false, |view| view.inherited_view().attach_info().map_or(false,
            |attach| attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hardware_accelerated));
        if hardware {
            root.register_root_rt_frame_callback(Arc::new(Release { surface: surface.retain_same_object() }));
            // Original live mView is read after registration, not the initial View.
            root.live_view()?.allocation()?.invalidate()
        } else { surface.release() }
    }
}
struct Release { surface: Arc<native_surface_control::SurfaceControl> }
impl FrameDrawingCallback for Release {
    unsafe fn on_frame_draw(&self, _: i32, _: i64)
        -> Result<Option<Arc<dyn FrameCommitCallback>>, CallbackFailure> {
        self.surface.release()?;
        Ok(None)
    }
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure> {
        // The actual surface object is strong in this callback. RootDrawing
        // adds the same complete Root/image at native outward escape.
        Ok(Vec::new())
    }
}
