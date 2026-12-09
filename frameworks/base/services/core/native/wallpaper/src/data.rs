// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperData/WallpaperUtils bookkeeping. Files use the shared
//! Environment/File API owners; callbacks use the shared RemoteCallbackList.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_environment_root;
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_rect::Rect;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_file_path_client::{FilePath, OperationError, PathError, QueryError};
use native_handler_runtime::CallbackFailure;
use native_framework::native_wallpaper_colors::WallpaperColors;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};

pub(super) type WallpaperRecord = Arc<Mutex<WallpaperData>>;

pub(super) const SYSTEM: i32 = 1;
pub(super) const LOCK: i32 = 2;
pub(super) const SOURCE: &str = "wallpaper_orig";
pub(super) const CROP: &str = "wallpaper";
pub(super) const LOCK_SOURCE: &str = "wallpaper_lock_orig";
pub(super) const LOCK_CROP: &str = "wallpaper_lock";
pub(super) const INFO: &str = "wallpaper_info.xml";

// WallpaperUtils.sWallpaperId belongs to services.jar, not a per-Context/client cache.
// Original callers serialize allocation/restoration under WallpaperManagerService.mLock.
static WALLPAPER_ID: AtomicI32 = AtomicI32::new(0);
pub(super) fn current_id() -> i32 { WALLPAPER_ID.load(Ordering::Relaxed) }
pub(super) fn set_current_id(id: i32) { WALLPAPER_ID.store(id, Ordering::Relaxed); }
pub(super) fn make_id() -> i32 {
    loop {
        let id = WALLPAPER_ID.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if id != 0 { return id; }
    }
}
pub(super) fn directory(user: i32) -> Result<FilePath, CallbackFailure> {
    native_environment_root::user_system_directory(user).map_err(|error| match error {
        native_environment_root::DirectoryError::Path(error) => path_failure(error),
        native_environment_root::DirectoryError::Environment(error) => match error.into_uncaught() {
            Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
            Err(error) => CallbackFailure::new(error),
        },
    })
}
pub(super) fn child(directory: &FilePath, name: &str) -> Result<FilePath, CallbackFailure> {
    directory.child(Some(&name.to_utf16_vec())).map_err(path_failure)
}
pub(super) fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
pub(super) fn path_failure(error: PathError) -> CallbackFailure { file_failure(error.into()) }
pub(super) fn query_failure(error: QueryError) -> CallbackFailure { file_failure(error.into()) }

pub(super) struct WallpaperData {
    pub user_id: i32,
    pub source: FilePath,
    pub crop: FilePath,
    pub image_pending: bool,
    pub which: i32,
    pub system_was_both: bool,
    pub set_complete: Option<binder::SpIBinder>,
    pub allow_backup: bool,
    pub name: Option<Vec<u16>>,
    pub component: Option<Utf16ComponentName>,
    pub next_component: Option<Utf16ComponentName>,
    pub id: i32,
    pub colors: Option<Arc<WallpaperColors>>,
    pub from_foreground: bool,
    pub last_died: i64,
    pub updating: bool,
    pub dim_amount: f32,
    pub uid_to_dim: BTreeMap<i32, f32>,
    pub color_extracted_from_dim: bool,
    pub callbacks: Arc<RemoteCallbackList>,
    pub crop_hint: Rect,
    pub connection:Option<Arc<crate::wallpaper::connection::WallpaperConnection>>,
    pub observer:Option<Arc<crate::wallpaper::observer::WallpaperObserver>>,
}
impl WallpaperData {
    pub fn new(user_id: i32, which: i32) -> Result<Self, CallbackFailure> {
        // These same initializer objects precede the two constructor File creations.
        let callbacks = RemoteCallbackList::new();
        let directory = directory(user_id)?;
        let source = child(&directory, if which == LOCK { LOCK_SOURCE } else { SOURCE })?;
        let crop = child(&directory, if which == LOCK { LOCK_CROP } else { CROP })?;
        Ok(Self { user_id, source, crop, image_pending: false, which, system_was_both: false,
            set_complete: None, allow_backup: false, name: Some(Vec::new()), component: None,
            next_component: None, id: 0, colors: None, from_foreground: false, last_died: 0,
            updating: false, dim_amount: 0.0, uid_to_dim: BTreeMap::new(),
            color_extracted_from_dim: false, callbacks, crop_hint: Rect::default(),connection:None,observer:None })
    }
    pub fn crop_exists(&self) -> Result<bool, CallbackFailure> {
        self.crop.exists().map_err(query_failure)
    }
    pub fn source_exists(&self) -> Result<bool, CallbackFailure> {
        self.source.exists().map_err(query_failure)
    }
    pub fn ensure_sane(&mut self) {
        if self.crop_hint.width() < 0 || self.crop_hint.height() < 0 {
            self.crop_hint = Rect::default();
        }
    }
}

pub(super) struct DisplayData {
    pub width: i32, pub height: i32, pub padding: Arc<Mutex<Rect>>,
}
impl DisplayData {
    pub fn new() -> Self { Self { width: -1, height: -1, padding: Arc::new(Mutex::new(Rect::default())) } }
}
