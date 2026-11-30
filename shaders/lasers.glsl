// Laseres: concert beams fanning from below, one per band, sweeping through haze.
vec3 scene(vec2 uv, vec2 p) {
    vec2 d = p - vec2(0.0, -1.05);
    float a = atan(d.x, d.y);
    float r = length(d);
    vec3 c = vec3(0.0);
    for (int i = 0; i < 12; i++) {
        float fi = float(i);
        float level = band((fi + 0.5) / 12.0);
        float angle = sin(u_time * (0.3 + 0.07 * fi) + fi * 1.7) * 0.9;
        float w = abs(a - angle);
        c += pal(fi / 12.0) * (0.0025 / (w * r + 0.0025)) * level * level * 1.4 * smoothstep(2.3, 0.0, r);
    }
    c += u_c1 * 0.25 * exp(-r * 3.0) * (0.4 + u_bass);
    c += u_c2 * 0.05 * fbm(p * 2.0 + u_time * 0.05);
    return tonemap(c);
}
