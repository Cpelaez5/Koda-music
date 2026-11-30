// Horizonte: a striped sun over a racing neon grid, with the spectrum as the mountains.
vec3 scene(vec2 uv, vec2 p) {
    float horizon = -0.1;
    vec3 c = mix(u_c3 * 0.04, u_c1 * 0.12, smoothstep(-0.2, 1.0, p.y));
    vec2 sp = p - vec2(0.0, 0.3);
    float sr = length(sp);
    float sunR = 0.4 + 0.03 * u_bass;
    float cut = step(0.0, sin((p.y - u_time * 0.04) * 70.0) + 4.0 * (p.y - 0.12));
    c += mix(u_c1, vec3(1.0), 0.45) * smoothstep(sunR, sunR - 0.006, sr) * cut * step(horizon, p.y) * 1.2;
    c += u_c1 * 0.22 / (sr * 3.0 + 0.3) * (0.45 + u_energy);
    float x = abs(p.x) / (u_res.x / u_res.y);
    float h = horizon + 0.02 + 0.3 * band(1.0 - x);
    float above = step(horizon, p.y);
    c = mix(c, u_c3 * 0.06, smoothstep(h + 0.004, h, p.y) * above);
    c += pal(0.3) * 0.004 / (abs(p.y - h) + 0.004) * above * 0.6;
    if (p.y < horizon) {
        float d = horizon - p.y;
        float z = 0.25 / d;
        // The floor glides at one calm, steady speed.
        vec2 g = vec2(p.x * z, z + u_time * 0.35);
        vec2 l = abs(fract(g) - 0.5);
        float line = min(l.x, l.y);
        c = u_c3 * 0.03 + pal(0.0) * smoothstep(0.03 * z, 0.0, line) * smoothstep(0.0, 0.5, d) * 1.3;
        c += u_c1 * 0.35 * exp(-d * 18.0);
    }
    c += vec3(0.75) * step(0.993, hash(floor(p * 90.0))) * step(horizon + 0.25, p.y);
    return tonemap(c);
}
