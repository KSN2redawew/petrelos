#version 460
// SPDX-License-Identifier: GPL-3.0-or-later
// Half the size, with a filter wide enough that moving things don't flicker once they are blurred.
layout(set = 0, binding = 0) uniform sampler2D source; // one level
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 color;
void main() {
    vec2 t = 1.0 / vec2(textureSize(source, 0));
    vec3 c = texture(source, uv).rgb * 0.125;
    for (int i = 0; i < 4; i++) {
        vec2 s = vec2((i & 1) * 2 - 1, (i & 2) - 1);
        c += texture(source, uv + s * t).rgb * 0.125;
        c += texture(source, uv + s * t * 2.0).rgb * 0.03125;
        c += texture(source, uv + ((i & 1) == 0 ? vec2(s.y, 0.0) : vec2(0.0, s.y)) * t * 2.0).rgb * 0.0625;
    }
    color = vec4(c, 1.0);
}
