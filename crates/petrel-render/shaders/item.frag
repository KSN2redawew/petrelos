#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
#extension GL_GOOGLE_include_directive : require
#include "item.glsl"
layout(set = 0, binding = 1) uniform sampler2D atlas;
layout(set = 0, binding = 2) uniform sampler2D behind; // each level is blurred twice as far
layout(location = 0) flat in int index;
layout(location = 1) in vec2 at;
layout(location = 2) flat in int mask;
layout(location = 0) out vec4 color;

// Distance to a rounded box. Its corners ease into the sides, except on a circle or a pill.
float box(vec2 p, vec2 half_size, float radius) {
    float most = min(half_size.x, half_size.y);
    radius = min(radius, most);
    float round = radius / max(most, 0.001);
    float power = mix(2.7, 2.0, smoothstep(0.75, 1.0, round));
    radius = min(radius * mix(1.22, 1.0, smoothstep(0.75, 1.0, round)), most);
    vec2 q = abs(p) - half_size + radius;
    vec2 o = max(q, 0.0);
    float outside = (o.x > 0.0 && o.y > 0.0) ? pow(pow(o.x, power) + pow(o.y, power), 1.0 / power) : max(o.x, o.y);
    return min(max(q.x, q.y), 0.0) + outside - radius;
}

// Two shapes that flow together where they come within `reach`.
float fuse(float a, float b, float reach) {
    float h = max(reach - abs(a - b), 0.0) / reach;
    return min(a, b) - h * h * h * reach / 6.0;
}

vec3 cubic(vec2 uv, float level) {
    vec2 size = vec2(textureSize(behind, int(level)));
    vec2 p = uv * size - 0.5, f = fract(p);
    p -= f;
    vec2 f2 = f * f, f3 = f2 * f, g = 1.0 - f;
    vec2 w0 = g * g * g / 6.0, w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0, w3 = f3 / 6.0, w2 = 1.0 - w0 - w1 - w3;
    vec2 s0 = w0 + w1, s1 = w2 + w3;
    vec2 a = (p - 0.5 + w1 / s0) / size, b = (p + 1.5 + w3 / s1) / size;
    return mix(mix(textureLod(behind, b, level).rgb, textureLod(behind, vec2(a.x, b.y), level).rgb, s0.x),
               mix(textureLod(behind, vec2(b.x, a.y), level).rgb, textureLod(behind, a, level).rgb, s0.x), s0.y);
}
vec3 blurred(vec2 uv, float level) {
    if (level < 0.02) return textureLod(behind, uv, 0.0).rgb;
    float low = floor(level);
    return mix(cubic(uv, low), cubic(uv, low + 1.0), level - low);
}
// Breaks up the bands that slow gradients get on a screen with 8 bits per colour.
float grain() { return (fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5) / 255.0; }

void main() {
    Item item = items[index];
    int kind = int(item.look.y) & 7;
    float opacity = item.look.w;
    if (mask >= 0) {
        vec4 r = items[mask].rect;
        opacity *= clamp(0.5 - box(at - r.xy - r.zw * 0.5, r.zw * 0.5, items[mask].look.x), 0.0, 1.0);
        if (opacity <= 0.0) discard;
    }
    vec2 half_size = item.rect.zw * 0.5, p = at - item.rect.xy - half_size;

    if (kind == GLYPH) {
        vec2 uv = mix(item.more.xy, item.more.zw, (at - item.rect.xy) / item.rect.zw);
        float a = textureLod(atlas, uv / vec2(textureSize(atlas, 0)), 0.0).r * item.fill.a * opacity;
        color = vec4(item.fill.rgb * a, a);
        return;
    }
    if (kind == LINE) {
        vec2 along = item.more.zw - item.more.xy, from = at - item.more.xy;
        float t = clamp(dot(from, along) / max(dot(along, along), 1e-4), 0.0, 1.0);
        float a = clamp(0.5 + item.look.x - distance(from, along * t), 0.0, 1.0) * item.fill.a * opacity;
        if (a <= 0.0) discard;
        color = vec4(item.fill.rgb * a, a);
        return;
    }
    if (kind == SHADOW) {
        float d = box(p, half_size, item.look.x), soft = item.more.x;
        float a = 1.0 - smoothstep(-soft, soft, d);
        a *= a * item.fill.a * opacity;
        color = vec4(item.fill.rgb * a, a);
        return;
    }
    if (kind == PICTURE) {
        vec2 uv = item.more.w > 0.5 ? (at - item.rect.xy) / item.rect.zw : (at / screen.size - 0.5) / item.more.x + 0.5;
        uv.x += item.more.z;
        vec3 c = mix(blurred(uv, item.more.y), item.fill.rgb, item.fill.a);
        float a = item.look.x > 0.0 ? clamp(0.5 - box(p, half_size, item.look.x), 0.0, 1.0) : 1.0;
        a *= opacity;
        color = vec4((c + grain()) * a, a);
        return;
    }

    float d;
    if (kind == FUSED) {
        d = 1e5;
        int first = int(item.more.x), count = int(item.more.y);
        for (int i = first; i < first + count; i++) {
            vec4 r = items[i].rect;
            if (r.z > 1.0 && r.w > 1.0) d = fuse(d, box(at - r.xy - r.zw * 0.5, r.zw * 0.5, items[i].look.x), item.more.z);
        }
    } else {
        d = box(p, half_size, item.look.x);
    }
    vec2 slope = vec2(dFdx(d), dFdy(d));
    float cover = clamp(0.5 - d / max(length(slope), 0.35), 0.0, 1.0);
    if (cover <= 0.0) discard;

    vec4 paint = item.fill;
    if (kind == SHAPE && item.more.w > 0.5) {
        float reach = item.more.z, edge;
        if (item.more.w < 1.5) edge = distance(at, item.more.xy) - reach;
        else edge = at.x - item.more.x;
        float soft = item.more.w < 1.5 ? max(reach * 0.18, 1.0) : 0.6;
        float light = 1.0 - smoothstep(-soft, soft, edge);
        paint = mix(paint, item.lit, light);
    }
    vec3 c = paint.rgb;
    float a = paint.a;
    if (item.look.z >= 0.0) {
        vec3 b = blurred(at / screen.size, item.look.z);
        b = max(mix(vec3(dot(b, vec3(0.299, 0.587, 0.114))), b, 1.25), 0.0);
        c = mix(b, paint.rgb, paint.a);
        a = 1.0;
        // The edge catches light from above.
        vec2 n = slope / max(length(slope), 1e-4);
        float rim = smoothstep(-1.5 * screen.scale, 0.0, d);
        c += rim * (0.035 + 0.10 * max(-n.y, 0.0));
    }
    a *= cover * opacity;
    color = vec4((c + grain()) * a, a);
}
