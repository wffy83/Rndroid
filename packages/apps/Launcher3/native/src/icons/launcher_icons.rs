// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherIcons pool and its public checked-out factory reference.
//! Only the public loan retains an outward Application; the original class
//! pool contains inward factories, not reverse roots into its own Application.
use super::{base_icon_factory::BaseIconFactory, bitmap_info::BitmapInfo};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ops::Deref, sync::{Arc, Mutex, MutexGuard}};

pub struct LauncherIconsPool { monitor: Monitor, fields: Mutex<PoolFields> }
struct PoolFields { head: Option<Arc<Pooled>>, id: i32 }
struct Pooled { base: BaseIconFactory, pool_id: i32, next: Mutex<Option<Arc<Pooled>>> }
impl LauncherIconsPool {
    pub fn new() -> Self { Self { monitor: Monitor::new(),
        fields: Mutex::new(PoolFields { head: None, id: 0 }) } }
}
/// The SAME factory allocation can be returned to its original pool while an
/// original caller still retains it. No RAII close/extra recycling is invented.
pub struct LauncherIcons {
    value: Arc<Pooled>,
    // LAST: factory/APP fields retire before this complete outward source.
    _source: Reference,
}
impl Deref for LauncherIcons {
    type Target = BaseIconFactory;
    fn deref(&self) -> &Self::Target { &self.value.base }
}
impl LauncherIcons {
    pub fn obtain(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        // These actual consumers pass their default Application Context, not a
        // PreviewContext. Capturing the same outer source is lifetime metadata,
        // not another getApplicationContext/INSTANCE/business initialization.
        let application = context.rooted()?;
        let source = application.application_reference();
        let statics = crate::image::class_fields()?;
        let pool = statics.launcher_icons_pool();
        let id;
        {
            let _monitor = pool.monitor.enter();
            let value = lock(&pool.fields).head.clone();
            if let Some(value) = value {
                let next = lock(&value.next).take();
                let retired = std::mem::replace(&mut lock(&pool.fields).head, next);
                drop(retired);
                return Ok(Self { value, _source: source });
            }
            id = lock(&pool.fields).id;
        }
        let idp = statics.invariant_device_profile(context)?;
        let dpi = idp.fields().fill_res_icon_dpi;
        let size = idp.fields().icon_bitmap_size;
        let shape = crate::graphics::icon_shape::IconShape::get_shape()?;
        let base = unsafe { BaseIconFactory::new(context.clone(), dpi, size,
            shape.enable_shape_detection(), super::base_icon_factory::FactoryClass::Launcher)? };
        let mono_enabled = statics.launcher_prefs(context)?
            .get(&crate::launcher_prefs::THEMED_ICONS)?;
        base.set_mono_enabled(mono_enabled);
        Ok(Self { value: Arc::new(Pooled { base, pool_id: id, next: Mutex::new(None) }), _source: source })
    }
    pub fn clear_pool() -> Result<(), CallbackFailure> {
        let statics = crate::image::class_fields()?;
        let pool = statics.launcher_icons_pool();
        let _monitor = pool.monitor.enter();
        let retired = {
            let mut fields = lock(&pool.fields);
            let retired = fields.head.take();
            fields.id = fields.id.wrapping_add(1);
            retired
        };
        drop(retired);
        Ok(())
    }
    pub fn close(&self) {
        // The complete source above retains this SAME published class root,
        // including during APP destructor/callback return. A missing root here
        // is an internal lifetime violation, not an original close exception.
        let statics = crate::image::class_fields().expect("checked-out LauncherIcons keeps its original Application/class root");
        let pool = statics.launcher_icons_pool();
        let _monitor = pool.monitor.enter();
        if lock(&pool.fields).id != self.value.pool_id { return; }
        self.value.base.clear();
        let next = lock(&pool.fields).head.clone();
        let retired = std::mem::replace(&mut *lock(&self.value.next), next);
        drop(retired);
        let retired = lock(&pool.fields).head.replace(self.value.clone());
        drop(retired);
    }
    /// White-shadow handling in BaseIconCache/BitmapInfo uses this same base.
    pub fn make_default_icon(&self) -> Result<Arc<BitmapInfo>, CallbackFailure> {
        self.value.base.make_default_icon()
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
