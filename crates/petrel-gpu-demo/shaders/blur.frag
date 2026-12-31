#version 450
// A Gaussian blur along one direction.
layout(push_constant) uniform Blur {
    ivec2 direction;
    int radius;
    float falloff; // 1 / (2 sigma^2)
} blur;
layout(set = 0, binding = 0) uniform sampler2D source;
layout(location = 0) out vec4 result;

void main() {
    ivec2 at = ivec2(gl_FragCoord.xy);
    ivec2 last = textureSize(source, 0) - 1;
    vec3 sum = vec3(0.0);
    float weights = 0.0;
    for (int i = -blur.radius; i <= blur.radius; i++) {
        float weight = exp(-float(i * i) * blur.falloff);
        sum += weight * texelFetch(source, clamp(at + i * blur.direction, ivec2(0), last), 0).rgb;
        weights += weight;
    }
    result = vec4(sum / weights, 1.0);
}
