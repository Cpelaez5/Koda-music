// Shared by every scene (the version line and precision are added by src/scenes.rs, so the same
// source runs on desktop OpenGL and on OpenGL ES 2.0+).
//
// Inputs: u_res is the render size in pixels; u_data is a 256x2 texture, row 0 the spectrum
// (lows left), row 1 the waveform; u_prev is the scene's previous frame (for trails); the three
// colours come from Koda's accent, so scenes follow the cover when the adaptive accent is on.
uniform vec2 u_res;
uniform float u_time;
// Distance travelled: grows faster while the music is loud, but smoothly (scenes that move
// "with the music" use this, never u_time multiplied by a level, which would jump).
uniform float u_travel;
uniform float u_bass;
uniform float u_mid;
uniform float u_high;
uniform float u_energy;
uniform float u_kick;
uniform float u_soft;
uniform vec3 u_c1;
uniform vec3 u_c2;
uniform vec3 u_c3;
// Koda's accent colour (follows the cover when the adaptive accent is on), 0..1.
uniform vec3 u_accent;
uniform sampler2D u_data;
uniform sampler2D u_prev;
varying vec2 v_uv;

const float TAU = 6.2831853;
const float PI = 3.14159265;

// Spectrum level at x (0 lows .. 1 highs), smoothly interpolated between bands.
float band(float x) { return texture2D(u_data, vec2(clamp(x, 0.0, 1.0) * 0.99609 + 0.00195, 0.25)).r; }
// Waveform at x (wraps), -1..1.
float wave(float x) { return texture2D(u_data, vec2(fract(x) * 0.99609 + 0.00195, 0.75)).r * 2.0 - 1.0; }

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}
float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}
float fbm(vec2 p) {
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 5; i++) {
        v += a * noise(p);
        p = p * 2.03 + vec2(17.1, 9.2);
        a *= 0.5;
    }
    return v;
}
// The palette: accent, then second, then third colour, looping.
vec3 pal(float t) {
    t = fract(t);
    return t < 0.5 ? mix(u_c1, u_c2, t * 2.0) : mix(u_c2, u_c3, t * 2.0 - 1.0);
}
// Soft roll-off so glows add up into light instead of clipping into flat white.
vec3 tonemap(vec3 c) { return vec3(1.0) - exp(-c * 1.25); }

vec3 scene(vec2 uv, vec2 p);

void main() {
    // p: centred, y from -1 to 1, x scaled by the aspect.
    vec2 p = (gl_FragCoord.xy - 0.5 * u_res) / (0.5 * u_res.y);
    vec3 c = scene(v_uv, p);
    gl_FragColor = vec4(c * (1.0 - 0.3 * u_soft), 1.0);
}
