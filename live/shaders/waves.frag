#version 440
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float time;
    vec2 resolution;
};

void main() {
    vec2 uv = qt_TexCoord0;
    float aspect = resolution.x / max(resolution.y, 1.0);
    vec3 col = mix(vec3(0.02, 0.08, 0.18), vec3(0.0, 0.02, 0.06), uv.y);
    for (int i = 0; i < 5; ++i) {
        float fi = float(i);
        float y = 0.35 + fi * 0.12;
        float w = 0.05 * sin(uv.x * aspect * (3.0 + fi) + time * (0.4 + fi * 0.15) + fi * 1.7)
                + 0.03 * sin(uv.x * aspect * (7.0 - fi) - time * 0.3 + fi);
        float edge = uv.y - (y + w);
        float fill = smoothstep(0.004, -0.004, edge);
        vec3 layer = mix(vec3(0.05, 0.35, 0.7), vec3(0.02, 0.15, 0.4), fi / 4.0);
        col = mix(col, layer * (0.6 + 0.1 * fi), fill * 0.55);
        col += vec3(0.5, 0.8, 1.0) * exp(-abs(edge) * 90.0) * 0.25;
    }
    fragColor = vec4(col, 1.0) * qt_Opacity;
}
