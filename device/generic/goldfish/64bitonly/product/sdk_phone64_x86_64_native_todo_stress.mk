# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

$(call inherit-product, device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64_native.mk)

PRODUCT_NAME := sdk_phone64_x86_64_native_todo_stress
PRODUCT_MODEL := Native Android 14 ToDo Stress Demo

todo_stress_apps := \
    TodoMvp1 TodoMvp2 TodoMvp3 TodoMvp4 TodoMvp5 TodoMvp6 TodoMvp7 TodoMvp8 \
    TodoMvp9 TodoMvp10 TodoMvp11 TodoMvp12 TodoMvp13 TodoMvp14 TodoMvp15 TodoMvp16

$(call soong_config_set,native_todo_mvp,stress,true)
$(call soong_config_append,native_android,resource_apps,$(todo_stress_apps))
PRODUCT_PACKAGES += $(todo_stress_apps)

PRODUCT_PACKAGE_OVERLAYS += device/generic/goldfish/overlay-native-todo-stress
PRODUCT_ENFORCE_RRO_EXCLUDED_OVERLAYS += \
    device/generic/goldfish/overlay-native-todo-stress/packages/apps/Launcher3
