// Caleidoscopio: eight mirrored slices of flowing noise, rings pulsing outward with the bands.
vec3 scene(vec2 uv, vec2 p) {
    float r = length(p);
    float k = TAU / 8.0;
    float a = abs(mod(atan(p.y, p.x), k) - k * 0.5);
    vec2 q = vec2(cos(a), sin(a)) * r * (1.5 - 0.3 * u_bass) + vec2(u_time * 0.08, 0.0);
    float n = fbm(q * 2.0 + fbm(q * 3.0 - u_time * 0.1));
    float rings = abs(sin(r * 12.0 - u_time * 1.5 + n * 4.0));
    vec3 c = pal(n + r * 0.3 + u_time * 0.03) * (0.25 / (rings + 0.25)) * (0.35 + 1.3 * band(r));
    c *= smoothstep(1.7, 0.2, r);
    return tonemap(c * 1.2);
}
