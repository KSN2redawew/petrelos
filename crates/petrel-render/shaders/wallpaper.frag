#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
// Light across long swells, mountains, or nothing but air. The same layout as `Paper` in paper.rs.
layout(push_constant) uniform Paper {
    vec4 top;    // the sky from above to the horizon; w: the sun's place from the left
    vec4 high;   // w: the sun's place from the top
    vec4 low;    // w: how strong the sun's light is
    vec4 glow;   // w: how many stars
    vec4 far;    // the land in the distance and close by; w: 0 swells, 1 mountains, 2 air
    vec4 near;   // w: how bright the sun's own disc is
    vec4 crest;  // the light on both; w: slow movement along the land
    vec4 crest_near;
} paper;
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;

vec3 sky(float y) {
    vec3 c = mix(paper.top.rgb, paper.high.rgb, smoothstep(0.0, 0.26, y));
    c = mix(c, paper.low.rgb, smoothstep(0.18, 0.42, y));
    return mix(c, paper.glow.rgb, smoothstep(0.33, 0.50, y));
}
float random(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float smooth_random(float x, float n) {
    float i = floor(x), f = fract(x);
    return mix(random(vec2(i, n)), random(vec2(i + 1.0, n)), f * f * (3.0 - 2.0 * f)) * 2.0 - 1.0;
}
// The height of the land at x, and how steep it is there.
vec2 land(float x, float n) {
    if (paper.far.w < 0.5) return vec2(sin(x) + 0.35 * sin(x * 1.9 + n), cos(x) + 0.66 * cos(x * 1.9 + n));
    float h = 0.0;
    for (int o = 0; o < 6; o++) {
        float s = exp2(float(o));
        h += smooth_random(x * s * 1.3, n + float(o) * 7.0) * pow(0.46, float(o));
    }
    // The light only follows the large shapes, or every small edge would draw a stripe down the slope.
    float e = 0.2, a = smooth_random((x - e) * 1.3, n), b = smooth_random((x + e) * 1.3, n);
    return vec2(h * 1.25, (b - a) / e * 0.30);
}
void main() {
    vec2 p = vec2((uv.x - 0.5) * 0.4545, uv.y);
    vec3 c = sky(p.y);
    if (paper.glow.w > 0.0) {
        vec2 grid = p * 90.0, cell = floor(grid);
        vec2 place = vec2(random(cell), random(cell + 17.0)) * 0.7 + 0.15;
        float size = random(cell + 31.0);
        float star = smoothstep(0.050 + 0.045 * size, 0.0, distance(fract(grid), place)) * step(0.80, random(cell + 5.0));
        c += star * (0.25 + 0.75 * size) * paper.glow.w * (1.0 - smoothstep(0.18, 0.46, p.y)) * vec3(0.85, 0.93, 1.0);
    }
    vec2 sun = p - vec2((paper.top.w - 0.5) * 0.4545, paper.high.w);
    float away = dot(sun, sun);
    c += paper.crest.rgb * paper.low.w * (0.13 * exp(-away * 42.0) + 0.10 * exp(-away * 500.0));
    c = mix(c, max(c, mix(paper.crest.rgb, vec3(1.0), 0.65)), paper.near.w * smoothstep(0.0285, 0.0270, sqrt(away)));
    int layers = paper.far.w > 1.5 ? 0 : 6;
    for (int i = 0; i < layers; i++) {
        float n = float(i), near = n / 5.0;
        float x = p.x * mix(5.4, 2.3, near) + n * 1.9 + paper.crest.w * mix(0.25, 1.0, near);
        vec2 shape = land(x, n);
        float crest = mix(0.485, 0.93, pow(near, 1.18)) + mix(0.013, 0.060, near) * shape.x;
        float slope = mix(0.07, 0.14, near) * shape.y;
        float depth = p.y - crest;
        float inside = smoothstep(-0.0006, 0.0010 + near * 0.0016, depth);
        vec3 deep = mix(paper.far.rgb, paper.near.rgb, pow(near, 0.75));
        vec3 bright = mix(paper.crest.rgb, paper.crest_near.rgb, smoothstep(0.0, 0.75, near));
        float facing = clamp(0.62 - slope * 3.4, 0.0, 1.0);
        float glow = exp(-max(depth, 0.0) * mix(40.0, 13.0, near));
        c = mix(c, mix(deep, bright, glow * (0.25 + 0.75 * facing)), inside);
    }
    float noise = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    color = vec4(c + noise / 200.0, 1.0);
}
