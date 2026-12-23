// Láseres: two rigs at the foot of the stage. Their fans open, cross and breathe through drifting
// haze; each beam burns with its own band and every kick lights the whole room.
vec3 scene(vec2 uv, vec2 p) {
    float wide = u_res.x / u_res.y;
    float haze = 0.35 + 1.1 * fbm(p * 1.5 + vec2(u_time * 0.07, -u_time * 0.04));
    float open = 1.25 + 0.45 * sin(u_time * 0.23) + 0.25 * u_bass;
    vec3 c = mix(u_c3, u_c1, uv.y) * 0.06 * haze;
    for (int s = 0; s < 2; s++) {
        float side = s == 0 ? -1.0 : 1.0;
        vec2 d = p - vec2(side * wide * 0.6, -1.08);
        float r = length(d);
        float a = atan(d.x, d.y);
        float reach = smoothstep(3.4, 0.3, r);
        for (int i = 0; i < 7; i++) {
            float fi = float(i);
            float level = band((fi + 0.5) / 8.0);
            float angle = -side * 0.42 + side * (fi / 6.0 - 0.5) * open + 0.16 * sin(u_time * 0.6 + fi * 0.8);
            float w = abs(a - angle) * r;
            float power = 0.35 + 2.1 * level * level + 0.7 * u_kick;
            // A hot core, and the haze it lights on its way.
            float light = 0.0045 / (w + 0.0045) + 0.45 * haze * 0.035 / (w + 0.035);
            vec3 tint = mix(pal(fi / 7.0 + 0.5 * float(s)), vec3(1.0), 0.45 * smoothstep(0.006, 0.0, w));
            c += tint * light * power * reach;
        }
        c += u_c1 * exp(-r * 4.5) * (0.35 + 0.9 * u_bass);
    }
    return tonemap(c);
}
