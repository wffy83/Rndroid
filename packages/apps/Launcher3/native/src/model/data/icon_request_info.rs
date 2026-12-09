// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original request object passed from LoaderTask to IconCache's bulk query.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::item_info_ref::ItemInfoRef;

pub struct IconRequestInfo {
    pub item_info: ItemInfoRef,
    pub launcher_activity_info: Option<native_context_sdk::LauncherActivityInfo>,
    pub icon_blob: Option<Vec<u8>>,
    pub use_low_res_icon: bool,
}
impl IconRequestInfo {
    pub fn new(item_info: ItemInfoRef, launcher_activity_info: Option<native_context_sdk::LauncherActivityInfo>,
        icon_blob: Option<Vec<u8>>, use_low_res_icon: bool) -> Self {
        Self { item_info, launcher_activity_info, icon_blob, use_low_res_icon }
    }
    pub fn load_workspace_icon(&self, context: &native_application_client::InwardApplicationContext)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        let _application = context.rooted()?;
        let ItemInfoRef::Workspace(info) = &self.item_info else {
            let mut message = "loadWorkspaceIcon should only be use for a WorkspaceItemInfos: "
                .to_utf16_vec();
            message.extend(self.item_info.diagnostic_text()?);
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        };
        let body = (|| {
            // Original obtain precedes even the null iconBlob test. Close is
            // try-with-resources, including decode/colour/raster failures.
            let factory = crate::icons::launcher_icons::LauncherIcons::obtain(context)?;
            let result = (|| {
                let Some(blob) = self.icon_blob.as_ref() else { return Ok(false); };
                let bitmap = native_bitmap_client::Bitmap::decode_byte_array(Some(blob), 0, blob.len() as i32)?;
                let bitmap = unsafe { factory.create_icon_bitmap_from_bitmap(bitmap.as_ref())? };
                let retired = std::mem::replace(&mut info.lock().unwrap_or_else(
                    std::sync::PoisonError::into_inner).icon_info.bitmap, bitmap);
                drop(retired);
                Ok::<_, CallbackFailure>(true)
            })();
            factory.close();
            result
        })();
        match body {
            Err(cause) if native_throwable_sdk::is_exception(&cause) => {
                let mut message = "Failed to decode byte array for info ".to_utf16_vec();
                message.extend(self.item_info.diagnostic_text()?);
                let Some(throwable) = native_throwable_sdk::failure_throwable(&cause) else { return Err(cause); };
                native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                    &"IconRequestInfo".to_utf16_vec(), &message, &throwable)?;
                Ok(false)
            },
            result => result,
        }
    }
}
