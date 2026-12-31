#version 450
// The average of 4 x 4 pixels.
layout(set = 0, binding = 0) uniform sampler2D source;
layout(location = 0) out vec4 result;

void main() {
    ivec2 first = ivec2(gl_FragCoord.xy) * 4;
    ivec2 last = textureSize(source, 0) - 1;
    vec3 sum = vec3(0.0);
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 4; x++) {
            sum += texelFetch(source, min(first + ivec2(x, y), last), 0).rgb;
        }
    }
    result = vec4(sum / 16.0, 1.0);
}
