// Plasma: demoscene plasma drawn as glowing contour lines, stirred by the bass.
vec3 scene(vec2 uv, vec2 p) {
    float t = u_time * 0.3;
    vec2 q = p * (1.5 + 0.3 * u_bass);
    float v = sin(q.x * 2.0 + t) + sin(q.y * 2.3 - t * 1.3) + sin((q.x + q.y) * 1.7 + t * 0.7)
        + sin(length(q + vec2(sin(t), cos(t * 0.8))) * 3.0);
    v *= 0.25;
    float lines = abs(fract(v * 3.0 + u_time * 0.1) - 0.5);
    vec3 c = pal(v * 0.5 + 0.5) * (0.03 / (lines + 0.03)) * (0.45 + 1.2 * u_energy);
    c += pal(v + 0.3) * 0.1;
    return tonemap(c);
}
