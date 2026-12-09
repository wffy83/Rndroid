// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Genuine CalendarProvider APP image; the original classes live in its Rust archive.
#include <native_activitythread/native_app_image.h>
extern "C" NativeAndroidAppImageStatusV2 native_calendar_provider_instantiate_provider_v2(
    const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
extern "C" NativeAndroidAppImageStatusV2 native_calendar_provider_instantiate_receiver_v2(
    const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
