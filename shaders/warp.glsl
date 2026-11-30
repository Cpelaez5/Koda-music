// Warp: a starfield streaming past, faster with the music and with a jolt on each kick.
vec3 scene(vec2 uv, vec2 p) {
    float a = atan(p.y, p.x) / TAU + 0.5;
    float r = length(p);
    // A calm cruise that picks up a little with the music, and a small nudge on each kick.
    float speed = u_travel * 0.35 + u_kick * 0.06;
    vec3 c = vec3(0.0);
    for (int i = 0; i < 3; i++) {
        float fi = float(i);
        float cells = 90.0 + fi * 55.0;
        float id = floor(a * cells);
        float h = hash(vec2(id, fi * 7.0 + 3.0));
        float z = fract(h * 7.3 - speed * (0.3 + 0.12 * fi));
        float pos = z * z * 1.7;
        float len = 0.02 + 0.3 * z * (0.25 + u_energy);
        float side = smoothstep(0.5, 0.0, abs(fract(a * cells) - 0.5));
        float streak = side * smoothstep(pos - len, pos, r) * smoothstep(pos + 0.012, pos, r);
        c += pal(h + fi * 0.2) * streak * z * 1.6;
    }
    c += u_c1 * 0.05 / (r + 0.05);
    return tonemap(c);
}
