// Reads a picture whose levels are each blurred twice as far as the one before.

// Four reads that make a smooth curve out of a level's pixels, so that they are never seen.
vec3 cubic(sampler2D picture, vec2 uv, float level) {
    vec2 size = vec2(textureSize(picture, int(level)));
    vec2 p = uv * size - 0.5, f = fract(p);
    p -= f;
    vec2 f2 = f * f, f3 = f2 * f, g = 1.0 - f;
    vec2 w0 = g * g * g / 6.0, w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0, w3 = f3 / 6.0, w2 = 1.0 - w0 - w1 - w3;
    vec2 s0 = w0 + w1, s1 = w2 + w3;
    vec2 a = (p - 0.5 + w1 / s0) / size, b = (p + 1.5 + w3 / s1) / size;
    return mix(mix(textureLod(picture, b, level).rgb, textureLod(picture, vec2(a.x, b.y), level).rgb, s0.x),
               mix(textureLod(picture, vec2(b.x, a.y), level).rgb, textureLod(picture, a, level).rgb, s0.x), s0.y);
}
// Between two levels it takes eight reads, on a level four.
vec3 blurred(sampler2D picture, vec2 uv, float level) {
    float low = floor(level), more = level - low;
    vec3 c = cubic(picture, uv, low);
    return more < 0.004 ? c : mix(c, cubic(picture, uv, low + 1.0), more);
}
