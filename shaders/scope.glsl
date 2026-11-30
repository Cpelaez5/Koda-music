// Osciloscopio: the waveform as a glowing trace that leaves a slow, widening echo behind it.
vec3 scene(vec2 uv, vec2 p) {
    float y = wave(uv.x) * 0.55;
    float d = abs(p.y - y);
    vec3 c = pal(uv.x * 0.5 + u_time * 0.03) * (0.006 / (d + 0.004)) * (0.45 + u_energy);
    vec2 src = (uv - 0.5) * 0.985 + 0.5;
    return min(texture2D(u_prev, src).rgb * 0.84 + c * 0.5, vec3(1.0));
}
