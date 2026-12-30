#version 440
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 color;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    vec4 tone;
};
void main() {
    float d = abs(qt_TexCoord0.y - 0.6 - 0.2 * sin(qt_TexCoord0.x * 12.0));
    float a = 0.25 * smoothstep(0.05, 0.0, d);
    color = vec4(tone.rgb * a, a) * qt_Opacity;
}
