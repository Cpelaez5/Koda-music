// Liquido: waveform ribbons fed back into themselves, the way Milkdrop (projectM) flows. The last
// frame drifts in a slow swirl that breathes with the bass; three ribbons of the waveform cross
// it at turning angles and leave long, fading trails.
vec3 scene(vec2 uv, vec2 p) {
    float a = 0.006 + 0.01 * sin(u_time * 0.2) + 0.012 * u_bass;
    vec2 q = mat2(cos(a), -sin(a), sin(a), cos(a)) * p;
    q *= 0.992 - 0.01 * u_bass;
    q += 0.004 * vec2(sin(p.y * 3.0 + u_time * 0.7), cos(p.x * 3.0 - u_time * 0.5));
    vec2 src = q * (0.5 * u_res.y) / u_res + 0.5;
    vec3 prev = texture2D(u_prev, src).rgb * (0.94 + 0.04 * u_energy);
    vec3 light = vec3(0.0);
    for (int i = 0; i < 3; i++) {
        float fi = float(i);
        float ang = u_time * (0.15 + 0.07 * fi) + fi * 2.1;
        vec2 dir = vec2(cos(ang), sin(ang));
        vec2 nrm = vec2(-dir.y, dir.x);
        float along = dot(p, dir);
        float across = dot(p, nrm);
        float w = wave(along * 0.35 + 0.5 + fi * 0.33) * (0.18 + 0.35 * u_energy);
        light += pal(fi * 0.33 + u_time * 0.02) * (0.0035 / (abs(across - w) + 0.003)) * smoothstep(1.8, 0.2, abs(along));
    }
    return min(prev + light * 0.25 * (0.4 + u_energy), vec3(1.0));
}
