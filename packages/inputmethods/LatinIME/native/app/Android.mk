# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

# Install the single Soong-built APP ELF, not a second product-VNDK library.
# The source module retains the real shared-library graph and -z defs check.
# This file-only module adds no linker, SDK variant, owner or ELF transformation.
LOCAL_PATH := $(call my-dir)

ifeq ($(SOONG_CONFIG_native_android_enabled),true)
ifneq ($(filter x86_64 arm64,$(TARGET_ARCH)),)
include $(CLEAR_VARS)
LOCAL_MODULE := libnative_latinime_image
LOCAL_MODULE_CLASS := ETC
LOCAL_MODULE_TAGS := optional
LOCAL_MODULE_SUFFIX := .so
LOCAL_MODULE_STEM := libnative_latinime_image
LOCAL_MULTILIB := 64
LOCAL_PRODUCT_MODULE := true
LOCAL_MODULE_PATH := $(TARGET_OUT_PRODUCT)/lib64/latinime/images
# Soong's Android.mk is loaded before local Android.mk files. The standard
# uninstallable file-output node exports the producer's exact ELF; the cc
# installable:false producer itself is intentionally hidden from Make.
# ETC's Make BUILT stem is its logical module name. CHECKED exports its actual
# Soong source file, whose .so name and single-output dependency are preserved.
LOCAL_PREBUILT_MODULE_FILE := $(filter %.so,$(ALL_MODULES.native_latinime_platform_image_output.CHECKED))
ifneq ($(words $(LOCAL_PREBUILT_MODULE_FILE)),1)
$(error LatinIME requires exactly one Soong platform image output)
endif
LOCAL_REQUIRED_MODULES := native_latinime_platform_image_output
LOCAL_LICENSE_KINDS := SPDX-license-identifier-Apache-2.0
LOCAL_LICENSE_CONDITIONS := notice
LOCAL_NOTICE_FILE := $(LOCAL_PATH)/../../NOTICE
include $(BUILD_PREBUILT)
endif
endif
