#
# Copyright 2026 The Android Open Source Project
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# Select Native Android before inheriting the standard Goldfish hardware product.
AOSP_CF_NATIVE_ONLY := true
$(call soong_config_set,native_android,enabled,true)
$(call soong_config_set,AUTO,native_android,true)
$(call inherit-product, device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64.mk)
$(call inherit-product, $(SRC_TARGET_DIR)/product/native_android_phone.mk)

PRODUCT_PACKAGE_OVERLAYS += device/generic/goldfish/overlay-native-phone
# SettingsNative installs the resource export of Settings. The reference app's
# generated RRO is not part of this product.
PRODUCT_ENFORCE_RRO_EXCLUDED_OVERLAYS += \
    device/generic/goldfish/overlay-native-phone/packages/apps/Settings

PRODUCT_NAME := sdk_phone64_x86_64_native
PRODUCT_MODEL := Native Android x86_64 Emulator

$(call soong_config_set,native_todo_mvp,preinstalled,true)
$(call soong_config_append,native_android,resource_apps,TodoMvp)
PRODUCT_PACKAGES += TodoMvp
