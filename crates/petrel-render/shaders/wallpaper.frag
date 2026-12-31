#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
// Low light across long swells.
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;

vec3 sky(float y) {
    vec3 c = mix(vec3(0.035, 0.125, 0.185), vec3(0.110, 0.330, 0.390), smoothstep(0.0, 0.26, y));
    c = mix(c, vec3(0.480, 0.640, 0.620), smoothstep(0.18, 0.42, y));
    return mix(c, vec3(0.890, 0.700, 0.500), smoothstep(0.33, 0.50, y));
}
void main() {
    vec2 p = vec2((uv.x - 0.5) * 0.4545, uv.y);
    vec3 c = sky(p.y);
    vec2 sun = p - vec2(0.09, 0.47);
    c += vec3(0.105, 0.120, 0.090) * exp(-dot(sun, sun) * 42.0);
    for (int i = 0; i < 6; i++) {
        float n = float(i), near = n / 5.0;
        float x = p.x * mix(5.4, 2.3, near) + n * 1.9;
        float crest = mix(0.485, 0.93, pow(near, 1.18)) + mix(0.013, 0.060, near) * (sin(x) + 0.35 * sin(x * 1.9 + n));
        float slope = mix(0.07, 0.14, near) * (cos(x) + 0.66 * cos(x * 1.9 + n));
        float depth = p.y - crest;
        float inside = smoothstep(-0.0006, 0.0010 + near * 0.0016, depth);
        vec3 deep = mix(vec3(0.150, 0.390, 0.430), vec3(0.016, 0.085, 0.125), pow(near, 0.75));
        vec3 bright = mix(vec3(0.980, 0.740, 0.480), vec3(0.120, 0.400, 0.450), smoothstep(0.0, 0.75, near));
        float facing = clamp(0.62 - slope * 3.4, 0.0, 1.0);
        float glow = exp(-max(depth, 0.0) * mix(40.0, 13.0, near));
        vec3 body = mix(deep, bright, glow * (0.25 + 0.75 * facing));
        c = mix(c, body, inside);
    }
    float noise = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    color = vec4(c + noise / 200.0, 1.0);
}
