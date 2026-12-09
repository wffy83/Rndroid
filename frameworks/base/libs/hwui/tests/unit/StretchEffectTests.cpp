/*
 * Copyright (C) 2015 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#include <gtest/gtest.h>
#include <SkBitmap.h>
#include <SkCanvas.h>
#include <SkColor.h>
#include <SkImage.h>
#include <SkM44.h>
#include <SkPaint.h>
#include <effects/StretchEffect.h>
#include "tests/common/TestUtils.h"
#include "Properties.h"

#include <algorithm>
#include <cmath>

using namespace android;
using namespace android::uirenderer;

TEST(StretchEffect, noStretchDirectionDoesNotRequireLayer) {
  Properties::setStretchEffectBehavior(StretchEffectBehavior::ShaderHWUI);
  auto stretchEffect = StretchEffect({.fX = 0.f, .fY = 0.f}, 100.f, 100.f);
  ASSERT_FALSE(stretchEffect.requiresLayer());

  Properties::setStretchEffectBehavior(StretchEffectBehavior::UniformScale);
  ASSERT_FALSE(stretchEffect.requiresLayer());
}

TEST(StretchEffect, horizontalStretchRequiresLayer) {
  Properties::setStretchEffectBehavior(StretchEffectBehavior::ShaderHWUI);
  auto stretchEffect = StretchEffect({.fX = 1.f, .fY = 0.f}, 100.f, 100.f);
  ASSERT_TRUE(stretchEffect.requiresLayer());

  Properties::setStretchEffectBehavior(StretchEffectBehavior::UniformScale);
  ASSERT_TRUE(stretchEffect.requiresLayer());
}

TEST(StretchEffect, verticalStretchRequiresLayer) {
  Properties::setStretchEffectBehavior(StretchEffectBehavior::ShaderHWUI);

  auto stretchEffect = StretchEffect({.fX = 0.f, .fY = 1.f}, 100.f, 100.f);
  ASSERT_TRUE(stretchEffect.requiresLayer());

  Properties::setStretchEffectBehavior(StretchEffectBehavior::UniformScale);
  ASSERT_TRUE(stretchEffect.requiresLayer());
}

TEST(StretchEffect, bidirectionalStretchRequiresLayer) {
  Properties::setStretchEffectBehavior(StretchEffectBehavior::ShaderHWUI);

  auto stretchEffect = StretchEffect({.fX = 1.f, .fY = 1.f}, 100.f, 100.f);
  ASSERT_TRUE(stretchEffect.requiresLayer());

  Properties::setStretchEffectBehavior(StretchEffectBehavior::UniformScale);
  ASSERT_TRUE(stretchEffect.requiresLayer());
}

TEST(StretchEffect, shaderKeepsNonlinearMappingAtBothEdges) {
  constexpr int width = 79;
  constexpr int height = 53;
  constexpr int padding = 6;
  SkBitmap source;
  source.allocN32Pixels(width, height, true);
  for (int y = 0; y < height; y++) {
    for (int x = 0; x < width; x++) {
      *source.getAddr32(x, y) = SkPreMultiplyColor(SkColorSetRGB(3 * x, 3 * y, 0));
    }
  }
  const auto image = source.asImage();
  ASSERT_TRUE(image);

  // Evaluate the forward texture mapping in coordinates measured from the pulled edge.
  auto channel = [](float coord, int size, float stretch) {
    const bool fromEnd = stretch < 0.f;
    const float magnitude = std::abs(stretch);
    const float in = fromEnd ? size - coord : coord;
    const float stretchedSize = size / (1.f + magnitude);
    const float offset = size - in;
    const float intensity = magnitude * (0.3f + 0.7f * offset / size);
    const float sample = offset >= 0.f ? stretchedSize - offset / (1.f + intensity)
                                      : in + (stretchedSize - size);
    return 3.f * std::clamp((fromEnd ? size - sample : sample) - 0.5f, 0.f, size - 1.f);
  };

  for (SkV2 direction : {SkV2{0.f, .2f}, SkV2{.1f, 0.f}, SkV2{.4f, -.3f}, SkV2{-.3f, .4f}}) {
    StretchEffect effect({direction.x, direction.y}, width, height);
    auto shader = effect.getShader(width, height, image, nullptr);
    ASSERT_TRUE(shader);
    SkBitmap output;
    output.allocN32Pixels(width + 2 * padding, height + 2 * padding, true);
    SkCanvas canvas(output);
    canvas.translate(padding, padding);
    SkPaint paint;
    paint.setShader(shader);
    canvas.drawRect(SkRect::MakeLTRB(-padding, -padding, width + padding, height + padding), paint);

    for (int y : {-4, 0, 9, 26, 52, 56}) {
      for (int x : {-4, 0, 12, 39, 78, 82}) {
        SCOPED_TRACE(testing::Message() << direction.x << ',' << direction.y << " at " << x << ','
                                       << y);
        const SkColor pixel = output.getColor(x + padding, y + padding);
        EXPECT_NEAR(channel(x + .5f, width, direction.x), SkColorGetR(pixel), 1.f);
        EXPECT_NEAR(channel(y + .5f, height, direction.y), SkColorGetG(pixel), 1.f);
      }
    }
  }
}
