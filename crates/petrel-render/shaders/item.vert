#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
#extension GL_GOOGLE_include_directive : require
#include "item.glsl"
layout(location = 0) flat out int index;
layout(location = 1) out vec2 at;
layout(location = 2) flat out int mask; // negative: none

void main() {
    index = gl_InstanceIndex;
    Item item = items[index];
    int kind = int(item.look.y) & 7;
    mask = (int(item.look.y) >> 3) - 1;
    if (kind == VEIL || kind == PICTURE && item.more.w < 0.5) {
        // Ten vertices around the hole, from the edge of the screen to the edge of the hole and back.
        int turn = (gl_VertexIndex >> 1) & 3;
        vec2 to = vec2(turn == 1 || turn == 2, turn >= 2);
        at = (gl_VertexIndex & 1) == 0 ? to * screen.size : mix(screen.hole.xy, screen.hole.zw, to);
        mask = -1;
        gl_Position = vec4(at / screen.size * 2.0 - 1.0, 0.0, 1.0);
        return;
    }
    float room = kind == GLYPH ? 0.0 : kind == SHADOW ? item.more.x * 2.0 : 1.5 * screen.pixel;
    vec2 low = max(item.rect.xy - room, item.clip.xy);
    vec2 high = min(item.rect.xy + item.rect.zw + room, item.clip.zw);
    if (mask >= 0) {
        // Only what comes near a corner has to look at the mask.
        vec4 r = items[mask].rect;
        float in_corner = items[mask].look.x * 0.45 + 1.0;
        vec2 to_low = low - r.xy, to_high = r.xy + r.zw - high;
        bool upright = min(to_low.x, to_high.x) > in_corner && min(to_low.y, to_high.y) > 1.0;
        bool level = min(to_low.y, to_high.y) > in_corner && min(to_low.x, to_high.x) > 1.0;
        if (upright && min(to_low.y, to_high.y) > in_corner || upright && to_low.x > items[mask].look.x * 1.25 && to_high.x > items[mask].look.x * 1.25
            || level && to_low.y > items[mask].look.x * 1.25 && to_high.y > items[mask].look.x * 1.25) mask = -1;
    }
    vec2 corner = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1);
    at = mix(low, high, corner);
    if (kind == MEMBER || any(lessThanEqual(high, low)) || item.look.w <= 0.0) at = vec2(-10.0);
    gl_Position = vec4(at / screen.size * 2.0 - 1.0, 0.0, 1.0);
}
