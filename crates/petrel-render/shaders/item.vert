#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
#extension GL_GOOGLE_include_directive : require
#include "item.glsl"
layout(location = 0) flat out int index;
layout(location = 1) out vec2 at;

void main() {
    index = gl_InstanceIndex;
    Item item = items[index];
    int kind = int(item.look.y);
    float room = kind == GLYPH ? 0.0 : kind == SHADOW ? item.more.x * 2.0 : 1.5;
    vec2 low = max(item.rect.xy - room, item.clip.xy);
    vec2 high = min(item.rect.xy + item.rect.zw + room, item.clip.zw);
    vec2 corner = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1);
    at = mix(low, high, corner);
    if (kind == MEMBER || any(lessThanEqual(high, low)) || item.look.w <= 0.0) at = vec2(-10.0);
    gl_Position = vec4(at / screen.size * 2.0 - 1.0, 0.0, 1.0);
}
