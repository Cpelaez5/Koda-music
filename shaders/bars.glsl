// Barras: a clean spectrum analyser with glowing tips, haze and a reflection on the floor.
vec3 scene(vec2 uv, vec2 p) {
    float n = 64.0;
    float x = uv.x * n;
    float id = floor(x);
    float fx = fract(x);
    float level = band((id + 0.5) / n);
    float y = uv.y - 0.3;
    float h = level * 0.6;
    float bar = smoothstep(0.08, 0.14, fx) * smoothstep(0.92, 0.86, fx);
    vec3 col = pal(id / n * 0.7 + 0.1);
    vec3 c = col * bar * step(0.0, y) * step(y, h) * (0.55 + 0.8 * y / max(h, 0.01));
    c += col * 0.4 * exp(-abs(y - h) * 30.0) * bar;
    c += col * bar * step(y, 0.0) * step(-h * 0.5, y) * 0.18 * (1.0 + y / max(h * 0.5, 0.01));
    c += vec3(0.2) * 0.002 / (abs(y) + 0.002);
    c += col * 0.06 * exp(-abs(y - h * 0.5) * 6.0) * level;
    return tonemap(c);
}
