// Goom: light that keeps flowing. Each frame is the last one moved (out, around, in or rippled,
// changing every few seconds) and dimmed, with the waveform drawn as a glowing ring on top.
vec3 scene(vec2 uv, vec2 p) {
    float m = mod(floor(u_time / 14.0), 4.0);
    vec2 q = p;
    float r = length(p);
    if (m < 1.0) {
        q *= 0.975 - 0.012 * r;
    } else if (m < 2.0) {
        float a = 0.02 + 0.03 * u_bass;
        q = mat2(cos(a), -sin(a), sin(a), cos(a)) * q * 0.988;
    } else if (m < 3.0) {
        q *= 1.018;
    } else {
        q += 0.012 * vec2(sin(q.y * 6.0 + u_time), cos(q.x * 5.0 - u_time));
    }
    vec2 src = q * (0.5 * u_res.y) / u_res + 0.5;
    vec3 prev = texture2D(u_prev, src).rgb * (0.9 + 0.07 * u_energy);
    float ang = atan(p.y, p.x) / TAU + 0.5;
    float ring = 0.32 + 0.22 * u_bass + 0.16 * wave(ang + u_time * 0.05);
    vec3 light = pal(ang + u_time * 0.05) * (0.01 / (abs(r - ring) + 0.004)) * (0.35 + 0.9 * u_energy);
    light += pal(0.5 + u_time * 0.03) * u_kick * 0.2 * smoothstep(0.9, 0.0, r);
    return min(prev + light * 0.32, vec3(1.0));
}
