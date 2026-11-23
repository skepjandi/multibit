#version 440
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float time;
    vec2 resolution;
};

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x),
               mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
void main() {
    vec2 uv = qt_TexCoord0;
    float aspect = resolution.x / max(resolution.y, 1.0);
    vec3 col = mix(vec3(0.01, 0.02, 0.06), vec3(0.02, 0.05, 0.12), uv.y);
    for (int i = 0; i < 3; ++i) {
        float fi = float(i);
        float y = 0.62 - fi * 0.08;
        float wave = noise(vec2(uv.x * aspect * 1.6 + fi * 7.0, time * 0.12 + fi)) * 0.35
                   + 0.12 * sin(uv.x * 3.0 + time * 0.2 + fi);
        float d = uv.y - (y - wave * 0.5);
        float band = exp(-abs(d) * 9.0) * smoothstep(-0.55, 0.05, d);
        vec3 tint = mix(vec3(0.1, 0.9, 0.5), vec3(0.5, 0.3, 0.95), fi / 2.0 + 0.3 * sin(time * 0.1));
        col += tint * band * 0.55;
    }
    float star = step(0.9975, hash(floor(uv * resolution / 2.0)));
    col += star * 0.6 * (1.0 - uv.y) * (0.6 + 0.4 * sin(time * 2.0 + hash(uv) * 6.28));
    fragColor = vec4(col, 1.0) * qt_Opacity;
}
