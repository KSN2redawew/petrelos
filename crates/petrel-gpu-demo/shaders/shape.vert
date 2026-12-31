#version 450
// A rectangle around one shape, one pixel larger on each side for the soft edge.
layout(push_constant) uniform Screen { vec2 size; } screen;

layout(location = 0) in vec4 place;  // centre, half size
layout(location = 1) in vec4 colour; // not multiplied with alpha
layout(location = 2) in float radius;

layout(location = 0) flat out vec4 out_place;
layout(location = 1) flat out vec4 out_colour;
layout(location = 2) flat out float out_radius;

void main() {
    vec2 corner = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1) * 2.0 - 1.0;
    vec2 at = place.xy + corner * (place.zw + 1.0);
    gl_Position = vec4(at / screen.size * 2.0 - 1.0, 0.0, 1.0);
    out_place = place;
    out_colour = colour;
    out_radius = radius;
}
