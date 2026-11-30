// Halo: the spectrum as rays around a ring (mirrored left and right), the waveform as the ring.
vec3 scene(vec2 uv, vec2 p) {
    float r = length(p);
    float a = atan(p.y, p.x);
    float x = abs(a) / PI;
    float level = band(x);
    float inner = 0.32 + 0.06 * u_bass;
    float len = 0.08 + 0.55 * level;
    float rays = smoothstep(0.5, 0.12, abs(fract(a / TAU * 120.0) - 0.5));
    float along = smoothstep(inner, inner + 0.01, r) * smoothstep(inner + len, inner + len * 0.55, r);
    vec3 c = pal(x * 0.6 + u_time * 0.02) * rays * along * 1.6;
    c += pal(x * 0.6) * level * 0.22 * exp(-abs(r - inner - len * 0.5) * 4.0);
    float wr = inner - 0.035 + 0.04 * wave(a / TAU + 0.5);
    c += pal(0.5) * 0.006 / (abs(r - wr) + 0.003);
    c += vec3(0.06) * 0.002 / (abs(r - 0.96) + 0.002);
    c += u_c1 * 0.15 * exp(-r * 6.0) * (0.3 + u_bass);
    return tonemap(c);
}
