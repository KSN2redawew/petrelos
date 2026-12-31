// One thing on the screen. The same layout as `Item` in scene.rs.
struct Item {
    vec4 rect;  // x, y, width, height in pixels
    vec4 clip;  // left, top, right, bottom
    vec4 fill;  // colour, not premultiplied
    vec4 lit;   // colour of the lit part
    vec4 look;  // corner radius, kind + 8 * (mask + 1), blur level behind it (negative: none), opacity
    vec4 more;  // depends on the kind
};
const int SHAPE = 0;   // more: light centre x, y, reach, and 1 for round light or 2 for light from the left
const int GLYPH = 1;   // more: place in the atlas
const int PICTURE = 2; // more: zoom, blur level, how far to the side, and 1 to fit all of it into the shape
const int FUSED = 3;   // more: first member, how many, how far they reach for each other
const int SHADOW = 4;  // more: softness
const int MEMBER = 5;  // read by FUSED or as a mask, draws nothing itself
const int LINE = 6;    // more: from x, y to x, y; the radius is half its width

layout(std430, set = 0, binding = 0) readonly buffer Items { Item items[]; };
layout(push_constant) uniform Screen { vec2 size; float scale; } screen;
