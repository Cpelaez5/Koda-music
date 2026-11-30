// Orbe: a lit sphere with a living surface, a spectrum corona and a ring in orbit.
vec3 scene(vec2 uv, vec2 p) {
    float R = 0.4 + 0.06 * u_bass;
    float r = length(p);
    float a = atan(p.y, p.x);
    float x = abs(a) / PI;
    float level = band(x);
    vec3 c = vec3(0.0);
    float rays = pow(abs(cos(a * 40.0 + u_time)), 8.0);
    c += pal(x * 0.5) * smoothstep(R + 0.32 * level + 0.05, R, r) * step(R, r) * (0.3 + 0.7 * rays) * level * 1.5;
    c += pal(0.2) * 0.25 * exp(-(r - R) * 6.0) * step(R, r) * (0.5 + u_energy);
    if (r < R) {
        float z = sqrt(R * R - r * r) / R;
        vec3 n = normalize(vec3(p / R, z));
        float f = fbm(vec2(atan(n.x, n.z) + u_time * 0.3, n.y * 2.0) * 2.5 + u_time * 0.1);
        float light = max(dot(n, normalize(vec3(-0.5, 0.6, 0.8))), 0.0);
        c = pal(f + 0.3) * (0.25 + 1.1 * light) * (0.6 + 0.6 * f) + vec3(pow(light, 24.0) * 0.8);
        c += pal(0.6) * pow(1.0 - z, 3.0) * 1.2;
    }
    float s = sin(0.4);
    float co = cos(0.4);
    vec2 e = vec2(p.x * co + p.y * s, -p.x * s + p.y * co);
    float tilt = 0.28;
    float er = length(vec2(e.x, e.y / tilt));
    float ring = 0.004 / (abs(er - (R + 0.22)) * tilt + 0.003);
    float hidden = step(0.0, e.y) * step(r, R);
    c += pal(0.7) * ring * (1.0 - hidden) * (0.5 + u_energy);
    return tonemap(c);
}
