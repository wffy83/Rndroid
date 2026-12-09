// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SurfaceParams values used by InsetsAnimationControlImpl. Matrix
//! copying remains in the original shared HWUI/SkMatrix owner. This component
//! has no animation policy, Root table, queue or independently selected surface.
use crate::native_graphics_matrix_client::Matrix;
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::{Arc, Mutex, Weak};
use crate::native_hardware_renderer::{FrameDrawingCallback, FrameCommitCallback};
use crate::native_view_root_impl::{ViewRootBinding, ViewRootReference};

/// Original per-Host applier. The constructor captures the target View's actual
/// nullable Root once; later attachment does not replace an originally null target.
/// Its resident reverse edge is inward, while escaped frame work retains that
/// same Root and applier independently until callback/error/final release returns.
pub struct SyncRtSurfaceTransactionApplier {
    target: Option<ViewRootBinding>,
    target_surface: Mutex<Option<Arc<SurfaceControl>>>,
    temporary_values: Mutex<[f32; 9]>,
}
impl SyncRtSurfaceTransactionApplier {
    /// Captures only the original targetView.getViewRootImpl() result.
    pub fn new(target: Option<&ViewRootReference>) -> Arc<Self> {
        Arc::new(Self { target: target.map(ViewRootReference::inward_binding),
            target_surface: Mutex::new(None), temporary_values: Mutex::new([0.0; 9]) })
    }
    fn target(&self) -> Result<Option<ViewRootReference>, CallbackFailure> {
        self.target.as_ref().map(|target| {
            let pin = target.rooted().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "retired actual SyncRtSurfaceTransactionApplier target Root")))?;
            pin.into_owned()
        }).transpose()
    }
    /// Original reverse array loop using this applier's same temporary float array.
    pub fn apply_parameters(&self, transaction: &mut Transaction, params: &[SurfaceParams])
        -> Result<(), CallbackFailure> {
        for params in params.iter().rev() {
            apply_params(transaction, params, &mut self.temporary_values.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner))?;
        }
        Ok(())
    }
    /// Original scheduleApply: publish target SC, build/apply parameters, register
    /// on the same Root, then invalidate its live View. No Handler or RT is created.
    /// # Safety
    /// Same actual main hierarchy owner, retaining the whole target View/Root/code.
    /// The queued native callback must use its pre-unblock outward sources through
    /// callback return, original failure readout and final release.
    pub unsafe fn schedule_apply(self: &Arc<Self>, params: &[SurfaceParams])
        -> Result<(), CallbackFailure> {
        let Some(root) = self.target()? else { return Ok(()); };
        let previous = self.target_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(root.surface_control());
        drop(previous);
        let mut transaction = Transaction::new();
        self.apply_parameters(&mut transaction, params)?;
        root.register_rt_frame_callback(Arc::new(Apply {
            applier: Arc::downgrade(self), transaction: Mutex::new(transaction) }));
        root.invalidate_view()
    }
}
struct Apply {
    applier: Weak<SyncRtSurfaceTransactionApplier>,
    transaction: Mutex<Transaction>,
}
impl FrameDrawingCallback for Apply {
    unsafe fn on_frame_draw(&self, _: i32, frame: i64)
        -> Result<Option<Arc<dyn FrameCommitCallback>>, CallbackFailure> {
        let applier = self.applier.upgrade().expect("pre-unblock outward source retains same applier");
        // Original callback reads the live mTargetSc, not the scheduling-time copy.
        let surface = applier.target_surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if surface.as_ref().map_or(false, |surface| surface.is_valid()) {
            // Completing the same final Root pair may capture sources; do it
            // before taking the private native transaction-storage lock.
            let root = applier.target()?;
            let mut transaction = self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match root.as_ref() {
                Some(root) => {
                    // The Root merger takes the actual transaction object, not a
                    // copy; this private native-storage guard spans no APP callback.
                    root.merge_surface_transaction(&mut transaction, frame);
                },
                None => transaction.apply(),
            }
        }
        // Original normal-only close, after a skipped, merged or applied transaction.
        self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close();
        Ok(None)
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let applier = self.applier.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "original frame callback applier retired before outward acceptance")))?;
        let root = match applier.target() {
            Ok(root) => root,
            Err(error) => return Err(error.clone()),
        };
        // The applier's physical fields retire while its same issued Root pair
        // is still present, rather than as a later element after that pair.
        Ok(vec![native_application_abi::SourceLease::Rust(Arc::new((applier, root)))])
    }
}

const FLAG_ALPHA: i32 = 1;
const FLAG_MATRIX: i32 = 2;
const FLAG_VISIBILITY: i32 = 64;

/// The immutable original parameter object. This selected producer uses only
/// alpha, matrix and visibility; other Builder flags have no producer here.
pub struct SurfaceParams {
    surface: Arc<SurfaceControl>,
    flags: i32,
    alpha: f32,
    matrix: Option<Matrix>,
    visible: bool,
}

/// Original Builder retains its supplied surface and copies a matrix when
/// withMatrix executes, not later when the RT callback applies parameters.
pub struct Builder {
    surface: Arc<SurfaceControl>,
    flags: i32,
    alpha: f32,
    matrix: Option<Matrix>,
    visible: bool,
}
impl Builder {
    /// Original zero-initialized fields after assigning this exact surface.
    pub fn new(surface: Arc<SurfaceControl>) -> Self {
        Self { surface, flags: 0, alpha: 0.0, matrix: None, visible: false }
    }
    /// Store the supplied alpha without adding annotation-based validation.
    pub fn with_alpha(mut self, alpha: f32) -> Self {
        self.alpha = alpha;
        self.flags |= FLAG_ALPHA;
        self
    }
    /// Original new Matrix(matrix), including the null-to-identity copy branch.
    pub fn with_matrix(mut self, matrix: Option<&Matrix>) -> Self {
        self.matrix = Some(Matrix::copy_of(matrix));
        self.flags |= FLAG_MATRIX;
        self
    }
    /// Store visibility on this same parameter object.
    pub fn with_visibility(mut self, visible: bool) -> Self {
        self.visible = visible;
        self.flags |= FLAG_VISIBILITY;
        self
    }
    /// Publish the original immutable values, retaining the copied Matrix.
    pub fn build(self) -> SurfaceParams {
        SurfaceParams { surface: self.surface, flags: self.flags, alpha: self.alpha,
            matrix: self.matrix, visible: self.visible }
    }
}

/// Original static applyParams for the flags supplied by this real Insets
/// producer. Matrix.getValues happens before Transaction's surface check;
/// matrix, position, alpha and visibility retain their original mutation order.
pub fn apply_params(transaction: &mut Transaction, params: &SurfaceParams,
    temporary_values: &mut [f32; 9]) -> Result<(), CallbackFailure> {
    if params.flags & FLAG_MATRIX != 0 {
        params.matrix.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get_values(temporary_values);
        transaction.set_matrix(&params.surface, temporary_values[0], temporary_values[3],
            temporary_values[1], temporary_values[4])?;
        transaction.set_position(&params.surface, temporary_values[2], temporary_values[5])?;
    }
    if params.flags & FLAG_ALPHA != 0 {
        transaction.set_alpha(&params.surface, params.alpha)?;
    }
    if params.flags & FLAG_VISIBILITY != 0 {
        if params.visible { transaction.show(&params.surface)?; }
        else { transaction.hide(&params.surface)?; }
    }
    Ok(())
}
