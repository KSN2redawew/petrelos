#version 450
layout(location = 0) flat in vec4 place;
layout(location = 1) flat in vec4 colour;
layout(location = 2) flat in float radius;
layout(location = 0) out vec4 result;

void main() {
    // Distance to the edge of a rectangle with round corners.
    vec2 outside = abs(gl_FragCoord.xy - place.xy) - place.zw + radius;
    float edge = min(max(outside.x, outside.y), 0.0) + length(max(outside, 0.0)) - radius;
    float alpha = colour.a * clamp(0.5 - edge, 0.0, 1.0);
    result = vec4(colour.rgb * alpha, alpha);
}
