#version 450
// The scene, with a pane of frosted glass over it.
layout(push_constant) uniform Pane {
    vec4 place; // centre, half size
    float radius;
} pane;
layout(set = 0, binding = 0) uniform sampler2D scene;
layout(set = 0, binding = 1) uniform sampler2D blurred; // a quarter of the size
layout(location = 0) out vec4 result;

vec3 fetch(ivec2 at) {
    return texelFetch(blurred, clamp(at, ivec2(0), textureSize(blurred, 0) - 1), 0).rgb;
}

void main() {
    vec3 behind = texelFetch(scene, ivec2(gl_FragCoord.xy), 0).rgb;

    // Interpolated by hand: samplers may round the position, and then no two GPUs agree.
    vec2 at = gl_FragCoord.xy / 4.0 - 0.5;
    ivec2 corner = ivec2(floor(at));
    vec2 part = at - floor(at);
    vec3 top = mix(fetch(corner), fetch(corner + ivec2(1, 0)), part.x);
    vec3 bottom = mix(fetch(corner + ivec2(0, 1)), fetch(corner + ivec2(1, 1)), part.x);
    vec3 glass = mix(top, bottom, part.y) * 0.8 + 0.1;

    vec2 outside = abs(gl_FragCoord.xy - pane.place.xy) - pane.place.zw + pane.radius;
    float edge = min(max(outside.x, outside.y), 0.0) + length(max(outside, 0.0)) - pane.radius;
    result = vec4(mix(behind, glass, clamp(0.5 - edge, 0.0, 1.0)), 1.0);
}
