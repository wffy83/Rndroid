// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original first-frame RT/BLAST callbacks and same pending transactions.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_hardware_renderer::{FrameDrawingCallback, FrameCommitCallback};
use crate::native_surface_sync_group::{SurfaceSyncGroup, TransactionReference};
use std::sync::{Arc, Mutex, Weak};

const LOST_SURFACE_OR_STOPPED: i32 = 2 | 4;
#[derive(Clone)]
enum Kind {
    Pending,
    Sync { sync_buffer: bool, group: Arc<SurfaceSyncGroup> },
}
struct Drawing { root: Weak<ViewRootImpl>, transaction: TransactionReference, kind: Kind }
// Original registerRtFrameCallback wrapper catches Exception (not Error).
// The resident reverse edge is weak; native snapshot owns both this complete
// Root and the actual callback's outward sources before it unblocks UI.
struct RootDrawing {
    root: Weak<ViewRootImpl>,
    callback: Arc<dyn FrameDrawingCallback>,
}
impl FrameDrawingCallback for RootDrawing {
    unsafe fn on_frame_draw(&self, result: i32, frame: i64)
        -> Result<Option<Arc<dyn FrameCommitCallback>>, CallbackFailure> {
        match self.callback.on_frame_draw(result, frame) {
            Ok(commit) => Ok(commit),
            Err(failure) => {
                // Original catch(Exception) needs positive concrete membership;
                // a non-Error readout alone also admits the base Throwable.
                if !native_throwable_sdk::is_exception(&failure) { return Err(failure); }
                let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else {
                    // An unknown native failure is not proof of Java Exception.
                    return Err(failure);
                };
                crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                    &"ViewRootImpl".to_utf16_vec(),
                    &"Exception while executing onFrameDraw".to_utf16_vec(), readout)
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(None)
            },
        }
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(unpaired_root)?;
        let mut sources = self.callback.source_roots()?;
        match root.source_reference() {
            Ok(source) => sources.push(source),
            Err(error) => return Err(error.clone()),
        }
        Ok(sources)
    }
}
impl FrameDrawingCallback for Drawing {
    unsafe fn on_frame_draw(&self, result: i32, frame: i64)
        -> Result<Option<Arc<dyn FrameCommitCallback>>, CallbackFailure> {
        let root = self.root.upgrade().expect("native pre-unblock outward snapshot retains full Root");
        root.merge_with_next_transaction(&self.transaction, frame);
        if result & LOST_SURFACE_OR_STOPPED != 0 {
            match &self.kind {
                Kind::Pending => root.blast()?.apply_pending_transactions(frame),
                Kind::Sync { group, .. } => {
                    let transaction = root.blast()?.gather_pending_transactions(frame);
                    group.add_transaction(&Arc::new(Mutex::new(transaction)))?;
                    group.mark_sync_ready()?;
                },
            }
            return Ok(None);
        }
        if let Kind::Sync { sync_buffer: true, group } = &self.kind {
            let callback = Arc::new(BlastTransactionReady { group: group.clone(),
                source: root.source_reference()? });
            if !root.blast()?.sync_next_transaction(callback) {
                let tag = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
                let _written = native_log_println::println(5, &tag,
                    &"Unable to syncNextTransaction. Possibly something else is trying to sync?"
                        .to_utf16_vec());
                group.mark_sync_ready()?;
            }
        }
        Ok(Some(Arc::new(Commit { root: self.root.clone(), frame, kind: self.kind.clone() })))
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(unpaired_root)?;
        Ok(vec![root.source_reference()?])
    }
}
struct Commit { root: Weak<ViewRootImpl>, frame: i64, kind: Kind }
impl FrameCommitCallback for Commit {
    unsafe fn on_frame_commit(&self, produced: bool) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("native commit source retains full Root");
        match &self.kind {
            Kind::Pending => {
                if !produced { root.blast()?.apply_pending_transactions(self.frame); }
            },
            Kind::Sync { sync_buffer, group } => {
                if !produced {
                    root.blast()?.clear_sync_transaction();
                    let transaction = root.blast()?.gather_pending_transactions(self.frame);
                    group.add_transaction(&Arc::new(Mutex::new(transaction)))?;
                    group.mark_sync_ready()?;
                    return Ok(());
                }
                if !sync_buffer { group.mark_sync_ready()?; }
            },
        }
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(unpaired_root)?;
        Ok(vec![root.source_reference()?])
    }
}
fn unpaired_root() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        "original non-null frame callback Root retired before outward acceptance"))
}
struct BlastTransactionReady {
    group: Arc<SurfaceSyncGroup>,
    // This callback has actually escaped to the original native BBQ, unlike
    // the resident weak Root frame binding. Its same group consumer can call
    // reportDrawFinished, so retain that original whole Root/image through
    // native cancellation, callback failure readout and final release.
    source: native_application_abi::SourceLease,
}
impl crate::native_blast_buffer_queue::TransactionReadyCallback for BlastTransactionReady {
    fn on_transaction_ready(&self, transaction: crate::native_surface_control_client::Transaction)
        -> Result<(), CallbackFailure> {
        unsafe {
            (|| {
                self.group.add_transaction(&Arc::new(Mutex::new(transaction)))?;
                self.group.mark_sync_ready()
            })()
        }
    }
}
impl ViewRootImpl {
    pub(super) fn register_root_rt_frame_callback(&self, callback: Arc<dyn FrameDrawingCallback>) {
        if let Some(renderer) = self.current_renderer() {
            renderer.register_rt_frame_callback(Arc::new(RootDrawing {
                root: self.same.clone(), callback }));
        }
    }
    pub(super) fn merge_surface_transaction_inner(&self,
        transaction: &mut crate::native_surface_control_client::Transaction, frame: i64) {
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone();
        if let Some(blast) = blast { blast.merge_with_next_transaction(transaction, frame); }
        else { transaction.apply(); }
    }
    fn blast(&self) -> Result<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blast_buffer_queue.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn merge_with_next_transaction(&self, transaction: &TransactionReference, frame: i64) {
        self.merge_surface_transaction_inner(&mut transaction.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), frame);
    }
    pub(super) unsafe fn register_callbacks_for_sync(&self, sync_buffer: bool, group: Arc<SurfaceSyncGroup>)
        -> Result<(), CallbackFailure> {
        if !self.is_hardware_enabled() { return Ok(()); }
        let transaction = Arc::new(Mutex::new(crate::native_surface_control_client::Transaction::new()));
        transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .merge(&mut self.pending_transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        // Original registerCallbacksForSync registers directly on the live
        // renderer: unlike pending transactions, it has no Root Exception catch.
        self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_rt_frame_callback(Arc::new(Drawing { root: self.same.clone(), transaction,
                kind: Kind::Sync { sync_buffer, group } }));
        Ok(())
    }
    pub(super) unsafe fn register_callback_for_pending_transactions(&self) -> Result<(), CallbackFailure> {
        let transaction = Arc::new(Mutex::new(crate::native_surface_control_client::Transaction::new()));
        transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .merge(&mut self.pending_transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        // Original registerRtFrameCallback rereads the live AttachInfo renderer
        // at its invocation; there is no new hardwareEnabled guard here.
        self.register_root_rt_frame_callback(Arc::new(Drawing { root: self.same.clone(), transaction, kind: Kind::Pending }));
        Ok(())
    }
}
