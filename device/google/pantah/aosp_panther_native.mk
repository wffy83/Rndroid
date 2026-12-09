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

AOSP_CF_NATIVE_ONLY := true
$(call soong_config_set,native_android,enabled,true)
$(call soong_config_set,AUTO,native_android,true)
$(call inherit-product, device/google/pantah/aosp_panther.mk)
$(call inherit-product, $(SRC_TARGET_DIR)/product/native_android_phone.mk)

PRODUCT_NAME := aosp_panther_native
PRODUCT_MODEL := Native Android on Pixel 7
PRODUCT_PACKAGE_OVERLAYS += device/google/pantah/native_demo_overlay
# These defaults are consumed from the packaged APKs before runtime overlays.
PRODUCT_ENFORCE_RRO_EXCLUDED_OVERLAYS += device/google/pantah/native_demo_overlay/

# The prebuilt vendor image selects the ART Zygote. The product partition's
# property takes precedence over that vendor default during init.
PRODUCT_PRODUCT_PROPERTIES += ro.zygote=no_zygote

$(call soong_config_set,native_todo_mvp,preinstalled,true)
$(call soong_config_set,native_todo_mvp,stress,true)
panther_todo_apps := TodoMvp \
    TodoMvp1 TodoMvp2 TodoMvp3 TodoMvp4 TodoMvp5 TodoMvp6 TodoMvp7 TodoMvp8 \
    TodoMvp9 TodoMvp10 TodoMvp11 TodoMvp12 TodoMvp13 TodoMvp14 TodoMvp15 TodoMvp16
$(call soong_config_append,native_android,resource_apps,$(panther_todo_apps))
PRODUCT_PACKAGES += $(panther_todo_apps)
