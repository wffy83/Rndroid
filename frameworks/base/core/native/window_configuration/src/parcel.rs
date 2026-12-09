// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 WindowConfiguration's inline Parcelable body.
use crate::native_window_configuration::WindowConfiguration;
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use crate::native_rect::Rect;

impl WindowConfiguration {
    /// Original inline readInto; the final bounds/max-bounds objects are not
    /// replaced, and each primitive is assigned before the next read occurs.
    pub fn read_from_parcel_original(&mut self, input: &BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        fn read_into(rect: &mut Rect, input: &BorrowedParcel<'_>) {
            rect.left = proxy::read_int(input);
            rect.top = proxy::read_int(input);
            rect.right = proxy::read_int(input);
            rect.bottom = proxy::read_int(input);
        }
        read_into(&mut self.bounds, input);
        self.app_bounds = if proxy::read_int(input) == 0 { None } else {
            let mut value = Rect::default();
            read_into(&mut value, input);
            Some(value)
        };
        read_into(&mut self.max_bounds, input);
        self.windowing_mode = proxy::read_int(input);
        self.activity_type = proxy::read_int(input);
        self.always_on_top = proxy::read_int(input);
        self.rotation = proxy::read_int(input);
        self.display_windowing_mode = proxy::read_int(input);
        self.display_rotation = proxy::read_int(input);
        Ok(())
    }

    /// Same inline body and nullable Rect typed presence, retaining the actual
    /// original Parcel writer exception rather than mapping it to StatusCode.
    pub fn write_to_parcel_original(&self, out: &mut BorrowedParcel<'_>, _flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        fn write_rect(out: &mut BorrowedParcel<'_>, rect: &Rect)
            -> Result<(), native_handler_runtime::CallbackFailure> {
            for value in [rect.left, rect.top, rect.right, rect.bottom] {
                proxy::write_int(out, value).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            }
            Ok(())
        }
        write_rect(out, &self.bounds)?;
        proxy::write_int(out, i32::from(self.app_bounds.is_some()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if let Some(bounds) = &self.app_bounds { write_rect(out, bounds)?; }
        write_rect(out, &self.max_bounds)?;
        for value in [self.windowing_mode, self.activity_type, self.always_on_top,
            self.rotation, self.display_windowing_mode, self.display_rotation] {
            proxy::write_int(out, value).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }

    /// Writes the value inline, as Configuration.writeToParcel does in AOSP.
    pub fn write_to_parcel(&self, out: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        write_rect(out, &self.bounds)?;
        out.write(&i32::from(self.app_bounds.is_some()))?;
        if let Some(bounds) = &self.app_bounds { write_rect(out, bounds)?; }
        write_rect(out, &self.max_bounds)?;
        for value in [self.windowing_mode, self.activity_type, self.always_on_top,
            self.rotation, self.display_windowing_mode, self.display_rotation] {
            out.write(&value)?;
        }
        Ok(())
    }

    /// Reads the value inline in WindowConfiguration.readFromParcel field order.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let bounds = read_rect(input)?;
        let app_bounds = if input.read::<i32>()? == 0 { None } else { Some(read_rect(input)?) };
        let max_bounds = read_rect(input)?;
        Ok(Self { bounds, app_bounds, max_bounds, windowing_mode: input.read()?,
            activity_type: input.read()?, always_on_top: input.read()?, rotation: input.read()?,
            display_windowing_mode: input.read()?, display_rotation: input.read()? })
    }
}

fn write_rect(out: &mut BorrowedParcel<'_>, rect: &Rect) -> Result<(), StatusCode> {
    for value in [rect.left, rect.top, rect.right, rect.bottom] { out.write(&value)?; }
    Ok(())
}

fn read_rect(input: &BorrowedParcel<'_>) -> Result<Rect, StatusCode> {
    Ok(Rect { left: input.read()?, top: input.read()?,
        right: input.read()?, bottom: input.read()? })
}
