// Nebulosa: gas folding into itself (warped fractal noise) that swells with the music, and stars.
vec3 scene(vec2 uv, vec2 p) {
    float t = u_time * 0.05;
    vec2 q = p * (1.2 - 0.25 * u_bass);
    vec2 w = vec2(fbm(q + t), fbm(q + vec2(5.2, 1.3) - t));
    float n = fbm(q + 2.5 * w + vec2(t * 2.0, -t));
    float m = fbm(q * 2.0 - w + t);
    vec3 c = mix(u_c1 * 0.1, pal(n + t), smoothstep(0.25, 0.9, n)) * (0.55 + 1.2 * u_energy);
    c += pal(m + 0.4) * pow(m, 3.0) * 1.5;
    vec2 g = floor(p * 60.0);
    float star = step(0.985, hash(g)) * smoothstep(0.5, 0.0, length(fract(p * 60.0) - 0.5));
    c += vec3(star) * (0.35 + 0.9 * u_high);
    return tonemap(c);
}
