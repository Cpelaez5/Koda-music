// Tunel: neon rings rushing at you; the bass pushes the speed, each angle lights with its band.
vec3 scene(vec2 uv, vec2 p) {
    float r = length(p);
    float a = atan(p.y, p.x);
    float z = 0.35 / max(r, 0.02) + u_travel * 0.6 + u_bass * 0.12;
    float rings = abs(fract(z * 1.5) - 0.5);
    float spokes = abs(fract(a / TAU * 16.0 + z * 0.05) - 0.5);
    float level = band(abs(a) / PI);
    vec3 c = pal(z * 0.06) * (0.02 / (rings + 0.02)) * (0.35 + 1.6 * level);
    c += pal(z * 0.06 + 0.3) * (0.012 / (spokes + 0.012)) * 0.25;
    c *= smoothstep(0.0, 0.3, r);
    c += pal(0.6) * 0.05 / (r + 0.05) * (0.3 + u_bass);
    return tonemap(c * 0.6);
}
