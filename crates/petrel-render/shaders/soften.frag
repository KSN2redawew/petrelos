#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
// A small picture of exactly the wanted softness. A veil and the glass on it then need one read for
// each pixel of the screen, and not eight.
#extension GL_GOOGLE_include_directive : require
#include "blur.glsl"
layout(set = 0, binding = 0) uniform sampler2D source; // all levels
layout(push_constant) uniform Soft { float level; } soft;
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;
void main() { color = vec4(blurred(source, uv, soft.level), 1.0); }
