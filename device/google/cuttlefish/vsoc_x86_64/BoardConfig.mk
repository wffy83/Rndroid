#
# Copyright 2017 The Android Open-Source Project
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

#
# x86_64 target for Cuttlefish
#

TARGET_BOARD_PLATFORM := vsoc_x86_64
TARGET_ARCH := x86_64
TARGET_ARCH_VARIANT := silvermont
TARGET_CPU_ABI := x86_64

ifeq ($(SOONG_CONFIG_native_android_enabled),true)
AUDIOSERVER_MULTILIB := first
else
TARGET_2ND_ARCH := x86
TARGET_2ND_CPU_ABI := x86
TARGET_2ND_ARCH_VARIANT := silvermont
endif

# The Native product's one-shot app launcher reacquires only the capabilities needed to
# specialize a child.  Products that do not install the binary are unaffected by these entries.
TARGET_FS_CONFIG_GEN += device/google/cuttlefish/vsoc_x86_64/native_process_launcher.fs

TARGET_NATIVE_BRIDGE_ARCH := arm64
TARGET_NATIVE_BRIDGE_ARCH_VARIANT := armv8-a
TARGET_NATIVE_BRIDGE_CPU_VARIANT := generic
TARGET_NATIVE_BRIDGE_ABI := arm64-v8a

ifneq ($(SOONG_CONFIG_native_android_enabled),true)
TARGET_NATIVE_BRIDGE_2ND_ARCH := arm
TARGET_NATIVE_BRIDGE_2ND_ARCH_VARIANT := armv7-a-neon
TARGET_NATIVE_BRIDGE_2ND_CPU_VARIANT := generic
TARGET_NATIVE_BRIDGE_2ND_ABI := armeabi-v7a armeabi
endif

-include device/google/cuttlefish/shared/BoardConfig.mk
-include device/google/cuttlefish/shared/camera/BoardConfig.mk
-include device/google/cuttlefish/shared/graphics/BoardConfig.mk
-include device/google/cuttlefish/shared/swiftshader/BoardConfig.mk
-include device/google/cuttlefish/shared/telephony/BoardConfig.mk
-include device/google/cuttlefish/shared/virgl/BoardConfig.mk

# Native processes never load ART boot images or app oat/vdex files. Do not build those VM
# artifacts (or pull their compilation dependencies) for this product. Reference products retain
# the standard Linux dexpreopt default; Java source/API samples remain available for comparison.
ifeq ($(SOONG_CONFIG_native_android_enabled),true)
WITH_DEXPREOPT := false
# During Native migration keep SELinux policy, labels and AVC audit active while
# booting this product globally permissive. Enforcing is validated after boot integration.
BOARD_BOOTCONFIG += androidboot.selinux=permissive
# Restore 64-bit application support after core_no_zygote disables both ABI lists.
TARGET_SUPPORTS_32_BIT_APPS := false
TARGET_SUPPORTS_64_BIT_APPS := true
endif
