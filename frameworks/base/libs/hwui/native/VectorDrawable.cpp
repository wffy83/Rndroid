/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_vector.h"
#include "../VectorDrawable.h"
#include "../PathParser.h"
#include <cstring>

namespace vd = android::uirenderer::VectorDrawable;

void* native_hwui_vector_node_create(int32_t kind, const void* copy) {
    switch (kind) {
        case 0: return copy ? new vd::Group(*static_cast<const vd::Group*>(copy)) : new vd::Group();
        case 1: return copy ? new vd::FullPath(*static_cast<const vd::FullPath*>(copy)) : new vd::FullPath();
        case 2: return copy ? new vd::ClipPath(*static_cast<const vd::ClipPath*>(copy)) : new vd::ClipPath();
        default: return nullptr;
    }
}

void native_hwui_vector_node_destroy(void* node) {
    delete static_cast<vd::Node*>(node);
}

void native_hwui_vector_group_add(void* group, void* child) {
    static_cast<vd::Group*>(group)->addChild(static_cast<vd::Node*>(child));
}

void* native_hwui_vector_tree_create(void* root, const void* copy) {
    auto* group = static_cast<vd::Group*>(root);
    auto* tree = copy ? new vd::Tree(static_cast<const vd::Tree*>(copy), group) : new vd::Tree(group);
    tree->incStrong(tree);
    return tree;
}

void native_hwui_vector_tree_retain(void* value) {
    auto* tree = static_cast<vd::Tree*>(value);
    tree->incStrong(tree);
}

void native_hwui_vector_tree_release(void* value) {
    auto* tree = static_cast<vd::Tree*>(value);
    tree->decStrong(tree);
}

void native_hwui_vector_tree_set_viewport(void* tree, float width, float height) {
    static_cast<vd::Tree*>(tree)->mutateStagingProperties()->setViewportSize(width, height);
}

int32_t native_hwui_vector_tree_set_alpha(void* tree, float alpha) {
    return static_cast<vd::Tree*>(tree)->mutateStagingProperties()->setRootAlpha(alpha);
}

float native_hwui_vector_tree_get_alpha(const void* tree) {
    return static_cast<const vd::Tree*>(tree)->stagingProperties().getRootAlpha();
}

void native_hwui_vector_tree_set_allow_caching(void* tree, int32_t allow) {
    static_cast<vd::Tree*>(tree)->setAllowCaching(allow != 0);
}

int32_t native_hwui_vector_tree_draw(void* tree, void* canvas, void* filter,
        int32_t left, int32_t top, int32_t right, int32_t bottom, bool mirror, bool reuse) {
    const SkRect bounds = SkRect::MakeLTRB(left, top, right, bottom);
    return static_cast<vd::Tree*>(tree)->draw(static_cast<android::Canvas*>(canvas),
            static_cast<SkColorFilter*>(filter), bounds, mirror, reuse);
}

int32_t native_hwui_vector_group_get(void* group, float* values) {
    return static_cast<vd::Group*>(group)->stagingProperties()->copyProperties(values, 7);
}

void native_hwui_vector_group_update(void* group, const float* values) {
    static_cast<vd::Group*>(group)->mutateStagingProperties()->updateProperties(
            values[0], values[1], values[2], values[3], values[4], values[5], values[6]);
}

void native_hwui_vector_node_set_name(void* node, const char* name) {
    static_cast<vd::Node*>(node)->setName(name);
}

int32_t native_hwui_vector_path_set_string(void* node, const char* text, size_t length, char** error) {
    android::uirenderer::PathData data;
    android::uirenderer::PathParser::ParseResult result;
    android::uirenderer::PathParser::getPathDataFromAsciiString(&data, &result, text, length);
    *error = result.failureOccurred ? strdup(result.failureMessage.c_str()) : nullptr;
    // The original setter updates staging data even after reporting a parser exception.
    static_cast<vd::Path*>(node)->mutateStagingProperties()->setData(data);
    return !result.failureOccurred;
}

// ABI-INTEROP: VectorDrawable.nSetPathData
void native_hwui_vector_path_set_data(void* node, const void* data) {
    static_cast<vd::Path*>(node)->mutateStagingProperties()->setData(
            *static_cast<const android::uirenderer::PathData*>(data));
}

int32_t native_hwui_vector_full_path_get(void* node, uint32_t* values) {
    return static_cast<vd::FullPath*>(node)->stagingProperties()->copyProperties(
            reinterpret_cast<int8_t*>(values), 12 * sizeof(uint32_t));
}

void native_hwui_vector_full_path_clear_gradients(void* node) {
    auto* properties = static_cast<vd::FullPath*>(node)->mutateStagingProperties();
    properties->setFillGradient(nullptr);
    properties->setStrokeGradient(nullptr);
}

void native_hwui_vector_full_path_set_color(void* node, int32_t stroke, uint32_t color) {
    auto* properties = static_cast<vd::FullPath*>(node)->mutateStagingProperties();
    if (stroke) properties->setStrokeColor(color);
    else properties->setFillColor(color);
}

void native_hwui_vector_full_path_update(void* node, const uint32_t* values) {
    auto f = [values](size_t index) {
        float value;
        memcpy(&value, &values[index], sizeof(value));
        return value;
    };
    static_cast<vd::FullPath*>(node)->mutateStagingProperties()->updateProperties(
            f(0), values[1], f(2), values[3], f(4), f(5), f(6), f(7), f(10),
            static_cast<int32_t>(values[8]), static_cast<int32_t>(values[9]),
            static_cast<int32_t>(values[11]));
}
