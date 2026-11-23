#version 440
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float time;
    vec2 resolution;
};

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
void main() {
    vec2 uv = qt_TexCoord0;
    float cell = 18.0;
    vec2 grid = vec2(floor(resolution.x / cell), floor(resolution.y / cell));
    vec2 g = uv * grid;
    vec2 id = floor(g);
    vec2 f = fract(g);
    float speed = 0.25 + hash(vec2(id.x, 3.0)) * 0.6;
    float offs = hash(vec2(id.x, 9.0)) * 40.0;
    float head = fract((time * speed + offs) / 8.0) * (grid.y + 20.0) - 10.0;
    float dist = id.y - head;
    float trail = (dist < 0.0) ? exp(dist * 0.18) : 0.0;
    float tip = (abs(dist) < 0.5) ? 1.0 : 0.0;
    // Glyph-ish flicker inside each cell.
    float flick = hash(id + floor(time * 6.0 * (0.3 + hash(id))));
    float glyph = step(0.35, hash(floor(f * vec2(4.0, 6.0)) + id * 1.7 + floor(time * 3.0 * hash(id))));
    float lit = (trail * 0.9 + tip) * glyph * (0.5 + 0.5 * flick);
    vec3 col = vec3(0.0, 0.03, 0.01) + vec3(0.1, 1.0, 0.35) * lit + vec3(0.8) * tip * glyph * 0.5;
    fragColor = vec4(col, 1.0) * qt_Opacity;
}
