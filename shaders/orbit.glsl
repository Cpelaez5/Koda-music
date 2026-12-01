// Orbita: a slow, hypnotic piece of polished metal built only from rings, after the lyric
// visualizers in reference/ (an original procedural recreation: no masks, glyphs or text).
//
// Everything is a ring and everything is concentric: every part lives on its own spherical shell
// (or, on the medallion, its own radius in the plane), so nothing ever passes through anything
// else, however the rings turn. Four shots of 27 s follow each other on their own timeline:
//   0 Corona    - the camera among huge dark gunmetal rings (the accent only on the small teeth
//                 of one band, which crosses on a slant as the camera arrives and then frames the
//                 edges), and the spectrum as a big ring of 150 thin 3D bars that tilts edge-on
//                 and back (around 7.5 s and 21 s). Ends fading to black.
//   1 Medallon  - face on, slightly turned: accent ring, a dark band of pyramid teeth, silver
//                 wires, the spectrum, and decorations inside it that change every 4 s (radial
//                 bars, a centre starburst, twelve groups, inward teeth, twelve spokes). One crown
//                 of 36 fangs lies in its plane, outside it; at 9.5 s and 19.5 s it shoots outward
//                 while the next fades in at its place (half a fang turned, so they never touch).
//                 A gyroscope (two silver bands, one outside, one in the hole) turns from 14 s to
//                 25 s. Ends with the outer silver bands expanding toward the camera and the crown
//                 shooting out, then a cut.
//   2 Coronas   - an abstract core (a dark orb in a thin gimbal) with four concentric crowns of
//                 fangs in one plane, turning together while the plane leans from facing the
//                 camera to nearly edge-on and back; every 6.5 s the outer crown shoots away, the
//                 others move out one place and a new crown is born next to the core.
//   3 Armilar   - three nested gimbals tumbling inside a tilted ring of 3D spectrum bars, with the
//                 toothed band and big framing rings further out. Ends fading to black.
// Fangs are faceted shards (three flat long faces, a slanted base, a sharp point), always the same
// size: the crown turns and every fang also spins on its own long axis, so its faces catch the key
// light in turn. Nothing jumps or pulses with the beat: only the spectrum bars follow the music;
// turning speeds come from u_travel, which is smooth. Colour: silver and gunmetal stay neutral,
// and what was gold in the videos is Koda's accent rendered as polished metal.

mat3 rotX(float a) { float c = cos(a); float s = sin(a); return mat3(1.0, 0.0, 0.0, 0.0, c, -s, 0.0, s, c); }
mat3 rotY(float a) { float c = cos(a); float s = sin(a); return mat3(c, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, c); }
mat3 rotZ(float a) { float c = cos(a); float s = sin(a); return mat3(c, -s, 0.0, s, c, 0.0, 0.0, 0.0, 1.0); }
float ease(float x) { x = clamp(x, 0.0, 1.0); return x * x * (3.0 - 2.0 * x); }
// A smooth bump: 0 away from c, 1 at c, w wide on each side.
float bump(float x, float c, float w) { return ease(1.0 - abs(x - c) / w); }

const float SHOT = 27.0;
const float T_OFFSET = 0.0;   // for testing a shot: e.g. 27.0 starts on the medallion

// Materials: the integer part says which, the fraction (x 0.9) how lit it is (crowns fade in).
const float M_GUN = 1.0;   // dark gunmetal bands
const float M_SIL = 2.0;   // silver
const float M_ACC = 3.0;   // accent metal (the videos' gold)
const float M_BAR = 4.0;   // spectrum bars
const float M_ORB = 5.0;   // the dark core
const float M_FANG = 6.0;  // fangs

// Per frame (set in scene()).
float SH;      // which shot
float ST;      // seconds into it
float SPIN;    // slow turning (from u_travel: a little quicker when loud, never jumping)
vec3 ACC;      // the accent as a metal tint
vec3 RD;       // the ray (for the flat parts' shading)
mat3 MR;       // medallion / rig orientation (local = MR * world)
mat3 MA; mat3 MB; mat3 MC; mat3 MD; mat3 ME; mat3 MF; mat3 MG;
float CR0; float CR1; float CR2; float CR3;   // crown radii
float CF0; float CF1; float CF2; float CF3;   // crown light (fade)
float CI0;                                    // birth index of the newest crown
float GYRO;    // the medallion's gyroscope, 0..1
float EXPAND;  // the medallion's closing expansion, 0..1
float TILT;    // the corona's spectrum tilt

// The spectrum position (0 lows .. 1 highs) for an angle: mirrored left/right, lows on top.
float specX(float a) { return abs(fract(a / TAU + 0.25) - 0.5) * 2.0; }

// ---- solid pieces (signed distances) ------------------------------------------------------------

// A band ring around the z axis: radius r, radial half thickness t, half depth along the axis w.
float sdBand(vec3 p, float r, float t, float w) {
    vec2 d = abs(vec2(length(p.xy) - r, p.z)) - vec2(t, w);
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - 0.002;
}

// A flat annulus in the xy plane between radii r0 and r1, half thickness h.
float sdDisc(vec3 p, float r0, float r1, float h) {
    vec2 d = abs(vec2(length(p.xy) - (r0 + r1) * 0.5, p.z)) - vec2((r1 - r0) * 0.5, h);
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
}

// A fang in its own frame: from its base (x = 0) to its point (x = L), three flat long faces
// (base circumradius W), the base cut on a slant; spun by `spin` about its long axis.
float sdFang(vec3 q, float L, float W, float spin) {
    float c = cos(spin);
    float s = sin(spin);
    vec2 yz = vec2(c * q.y - s * q.z, s * q.y + c * q.z);
    float inr = 0.5 * W * (1.0 - q.x / L);
    float k = 0.5 * W / L;
    float d = max(yz.y, max(dot(yz, vec2(0.8660254, -0.5)), dot(yz, vec2(-0.8660254, -0.5)))) - inr;
    d *= inversesqrt(1.0 + k * k);
    float base = (0.55 * yz.x - q.x) * 0.876;
    return max(d, base);
}

// A crown of n fangs around the z axis, their bases at radius r, pointing outward.
float sdCrown(vec3 p, float r, float n, float L, float W, float spin, float phase) {
    float a = atan(p.y, p.x) - phase;
    float sec = TAU / n;
    float id = floor(a / sec + 0.5);
    float b = a - id * sec;
    float len = length(p.xy);
    vec3 q = vec3(len * cos(b) - r, len * sin(b), p.z);
    return sdFang(q, L, W, spin + id * 2.39);
}

// The toothed band: a dark annulus with n small accent pyramids on both faces. Returns (d, mat).
vec2 sdToothRing(vec3 q, float r0, float r1, float n) {
    float r = length(q.xy);
    float rm = (r0 + r1) * 0.5;
    float H = 0.045;
    float bnd = max(abs(r - rm) - (r1 - r0) * 0.5, abs(q.z) - 0.008 - H);
    if (bnd > 0.06) return vec2(bnd, M_GUN + 0.9);
    float ring = sdDisc(q, r0, r1, 0.008);
    float a = atan(q.y, q.x);
    float sec = TAU / n;
    float id = floor(a / sec + 0.5);
    float b = a - id * sec;
    vec3 c = vec3(r * cos(b) - rm, r * sin(b), abs(q.z) - 0.008);
    float hb = min(0.36 * sec * rm, (r1 - r0) * 0.4);
    float tooth = max((max(abs(c.x), abs(c.y)) * H + c.z * hb - hb * H) * inversesqrt(H * H + hb * hb), -c.z);
    return tooth < ring ? vec2(tooth, M_ACC + 0.9) : vec2(ring, M_GUN + 0.9);
}

// The spectrum as a ring of n 3D bars standing out from radius r0 (half thickness h).
float sdSpectrum(vec3 q, float r0, float reach, float n, float h, float wf) {
    float r = length(q.xy);
    float bnd = max(abs(r - r0 - reach * 0.5) - reach * 0.5, abs(q.z) - h);
    if (bnd > 0.05) return bnd;
    float a = atan(q.y, q.x);
    float sec = TAU / n;
    float id = floor(a / sec + 0.5);
    float b = a - id * sec;
    float len = reach * (0.06 + 0.94 * band(specX(id * sec)));
    vec3 c = vec3(r * cos(b) - r0 - len * 0.5, r * sin(b), q.z);
    vec3 d = abs(c) - vec3(len * 0.5, wf * sec * r0, h);
    return length(max(d, 0.0)) + min(max(d.x, max(d.y, d.z)), 0.0);
}

vec2 pick(vec2 a, float d, float m) { return d < a.x ? vec2(d, m) : a; }

// A crown with a shell bound (cheap away from it).
float crownB(vec3 q, float r, float n, float L, float W, float spin, float phase) {
    float bnd = max(abs(length(q.xy) - r - L * 0.5) - L * 0.5, abs(q.z) - W) - 0.02;
    if (bnd > 0.04) return bnd;
    return sdCrown(q, r, n, L, W, spin, phase);
}

// Distance to everything solid and its material.
vec2 map(vec3 p) {
    vec2 m = vec2(1e5, 0.0);
    if (SH < 0.5) {
        // Corona. Shells: spectrum 0.9-1.26, gunmetal frame 1.6, teeth 1.85-2.05, frames 2.3 /
        // 2.9. The accent is only on the teeth.
        m = pick(m, sdSpectrum(MA * p, 0.9, 0.36, 150.0, 0.01, 0.2), M_BAR + 0.9);
        m = pick(m, sdBand(MB * p, 1.6, 0.016, 0.09), M_GUN + 0.9);
        vec2 t = sdToothRing(MC * p, 1.85, 2.05, 124.0);
        if (t.x < m.x) m = t;
        m = pick(m, sdBand(MD * p, 2.3, 0.02, 0.11), M_GUN + 0.9);
        m = pick(m, sdBand(ME * p, 2.9, 0.025, 0.14), M_GUN + 0.9);
    } else if (SH < 1.5) {
        // Medallion: crowns just in front of the face, the gyroscope, the closing bands.
        // One crown of 36 fangs in the medallion's plane, outside it (1.45); when it shoots out
        // the next one fades in at the same place, half a fang apart, so they never touch.
        vec3 q = MR * p;
        float ph = SPIN * 0.05;
        if (CF0 > 0.0) m = pick(m, crownB(q, CR0, 36.0, 0.2, 0.018, SPIN * 1.5 + CI0, ph + CI0 * TAU / 72.0), M_FANG + 0.9 * CF0);
        if (CF1 > 0.0) m = pick(m, crownB(q, CR1, 36.0, 0.2, 0.018, SPIN * 1.5 + CI0 - 1.0, ph + (CI0 - 1.0) * TAU / 72.0), M_FANG + 0.9 * CF1);
        if (GYRO > 0.0) {
            m = pick(m, sdBand(MA * q, 1.3, 0.012, 0.05), M_SIL + 0.9 * GYRO);
            m = pick(m, sdBand(MB * q, 0.42, 0.008, 0.032), M_SIL + 0.9 * GYRO);
        }
        if (EXPAND > 0.0) {
            float e = EXPAND * EXPAND;
            m = pick(m, sdBand(q + vec3(0.0, 0.0, 1.2 * e), 1.13 + 1.6 * e, 0.012, 0.05 + 0.04 * e), M_SIL + 0.9);
            m = pick(m, sdBand(q + vec3(0.0, 0.0, 1.9 * e), 1.13 + 2.6 * e, 0.012, 0.05 + 0.06 * e), M_SIL + 0.9);
        }
    } else if (SH < 2.5) {
        // Crowns: the core (orb 0.38, gimbal 0.47) and four crowns on their own shells.
        float r = length(p);
        m = pick(m, r - 0.38, M_ORB + 0.9);
        m = pick(m, sdBand(MR * p, 0.47, 0.006, 0.03), M_SIL + 0.9);
        // The crowns share one tilted plane (MA) and turn together; each keeps its own phase.
        vec3 q = MA * p;
        if (CF0 > 0.0) m = pick(m, crownB(q, CR0, 24.0, 0.27, 0.024, SPIN * 1.6 + CI0, CI0 * 0.37), M_FANG + 0.9 * CF0);
        m = pick(m, crownB(q, CR1, 24.0, 0.27, 0.024, SPIN * 1.6 + CI0 - 1.0, (CI0 - 1.0) * 0.37), M_FANG + 0.9 * CF1);
        m = pick(m, crownB(q, CR2, 24.0, 0.27, 0.024, SPIN * 1.6 + CI0 - 2.0, (CI0 - 2.0) * 0.37), M_FANG + 0.9 * CF2);
        if (CF3 > 0.0) m = pick(m, crownB(q, CR3, 24.0, 0.27, 0.024, SPIN * 1.6 + CI0 - 3.0, (CI0 - 3.0) * 0.37), M_FANG + 0.9 * CF3);
    } else {
        // Armilar. Shells: gimbals 0.82 / 0.95 / 1.08, spectrum 1.25-1.67, teeth 1.85-2.0,
        // frames 2.35 / 2.95.
        float r = length(p);
        if (r < 1.2) {
            m = pick(m, sdBand(MA * p, 0.82, 0.012, 0.055), M_GUN + 0.9);
            m = pick(m, sdBand(MB * p, 0.95, 0.012, 0.06), M_SIL + 0.9);
            m = pick(m, sdBand(MC * p, 1.08, 0.012, 0.065), M_GUN + 0.9);
        } else {
            m = vec2(r - 1.16, M_GUN + 0.9);
        }
        m = pick(m, sdSpectrum(MD * p, 1.25, 0.42, 110.0, 0.02, 0.3), M_BAR + 0.9);
        m = pick(m, sdBand(MD * p, 1.215, 0.005, 0.012), M_ACC + 0.9);
        vec2 t = sdToothRing(ME * p, 1.85, 2.0, 120.0);
        if (t.x < m.x) m = t;
        m = pick(m, sdBand(MF * p, 2.35, 0.02, 0.1), M_GUN + 0.9);
        m = pick(m, sdBand(MG * p, 2.95, 0.025, 0.13), M_GUN + 0.9);
    }
    return m;
}

vec3 normalAt(vec3 p, float t) {
    vec2 e = vec2(1.0, -1.0) * max(0.0008, 0.0006 * t);
    return normalize(e.xyy * map(p + e.xyy).x + e.yyx * map(p + e.yyx).x + e.yxy * map(p + e.yxy).x + e.xxx * map(p + e.xxx).x);
}

// ---- light ---------------------------------------------------------------------------------------

// A dark studio: a key light above left, a strip on the right, a soft glow overhead. Metals
// reflect it tinted by their colour (alb); `gloss` is the sharpness of the highlights.
vec3 shadeMetal(vec3 n, vec3 rd, vec3 alb, float gloss) {
    vec3 r = reflect(rd, n);
    float env = 0.02 + 0.3 * smoothstep(-0.2, 1.0, r.y) * smoothstep(-0.9, 0.2, -r.z);
    float key = pow(max(dot(r, vec3(-0.4963, 0.7444, -0.4467)), 0.0), gloss) * 2.2;
    float rim = pow(max(dot(r, vec3(0.9373, 0.1103, -0.3308)), 0.0), gloss * 0.5) * 0.8;
    float dif = 0.04 + 0.22 * max(dot(n, vec3(-0.4963, 0.7444, -0.4467)), 0.0);
    float fres = pow(1.0 - abs(dot(rd, n)), 4.0);
    return alb * (dif + env + key + rim + 0.25 * fres);
}

vec3 shadeSolid(vec3 n, vec3 rd, float mat) {
    float kind = floor(mat);
    float lit = fract(mat) / 0.9;
    vec3 c;
    if (kind < 1.5) c = shadeMetal(n, rd, vec3(0.2), 28.0);
    else if (kind < 2.5) c = shadeMetal(n, rd, vec3(0.78), 40.0);
    else if (kind < 3.5) c = shadeMetal(n, rd, ACC, 30.0);
    else if (kind < 4.5) c = shadeMetal(n, rd, vec3(0.8), 14.0);
    else if (kind < 5.5) c = shadeMetal(n, rd, vec3(0.06), 60.0);
    else {
        // Fangs: polished faces, one turned to the key light much brighter than the others.
        c = shadeMetal(n, rd, vec3(0.85), 18.0) + vec3(0.75) * pow(max(dot(n, vec3(-0.4963, 0.7444, -0.4467)), 0.0), 2.0);
    }
    return c * lit;
}

// ---- the medallion's face (flat, drawn analytically, with bevelled normals) ----------------------

// Premultiplied layer `l` over `d`.
vec4 over(vec4 d, vec4 l) { return l + d * (1.0 - l.a); }

// Coverage of the band |x| < w at pixel size aa (thin ones fade instead of aliasing).
float cov(float x, float w, float aa) { return (1.0 - smoothstep(w - aa, w + aa, abs(x))) * min(1.0, w / aa); }
float span(float x, float a, float b, float aa) { return smoothstep(a - aa, a + aa, x) * (1.0 - smoothstep(b - aa, b + aa, x)); }

vec3 lit2(vec3 nL, vec3 alb, float gloss) { return shadeMetal(normalize(nL) * MR, RD, alb, gloss); }

// A round wire ring at r0 (half width w).
vec4 wire(float r, vec2 dir, float r0, float w, float aa, vec3 alb) {
    float a = cov(r - r0, w, aa);
    if (a <= 0.0) return vec4(0.0);
    float t = clamp((r - r0) / w, -1.0, 1.0);
    return vec4(lit2(vec3(dir * t, -sqrt(1.0 - t * t) - 0.2), alb, 36.0), 1.0) * a;
}

// The spectrum on the face in one of three styles: 0 radial bars, 1 twelve groups of parallel
// bars, 2 twelve spokes. Bars run from r0 = 0.64 outward.
vec4 faceSpectrum(vec2 q, float r, float a, vec2 dir, float style, float aa) {
    vec2 tang = vec2(-dir.y, dir.x);
    float X;
    float Y;
    float len;
    float hw;
    vec2 across;
    if (style < 0.5) {
        float sec = TAU / 96.0;
        float id = floor(a / sec + 0.5);
        float b = a - id * sec;
        X = r * cos(b);
        Y = r * sin(b);
        len = 0.3 * (0.06 + 0.94 * band(specX(id * sec)));
        hw = 0.0075;
        across = tang;
    } else {
        float sec = TAU / 12.0;
        float id = floor(a / sec + 0.5);
        float c = id * sec;
        vec2 u = vec2(cos(c), sin(c));
        X = dot(q, u);
        Y = dot(q, vec2(-u.y, u.x));
        across = vec2(-u.y, u.x);
        if (style < 1.5) {
            float j = floor(Y / 0.024 + 0.5);
            if (abs(j) > 4.5) return vec4(0.0);
            Y -= j * 0.024;
            len = 0.28 * (0.1 + 0.9 * band(specX(c + j * 0.03)));
            hw = 0.0065;
        } else {
            len = 0.3 * (0.3 + 0.7 * band(specX(c)));
            hw = 0.012;
        }
    }
    float on = cov(Y, hw, aa) * span(X, 0.64, 0.64 + len, aa);
    if (on <= 0.0) return vec4(0.0);
    float tone = mix(0.55, 1.0, clamp((X - 0.64) / max(len, 0.01), 0.0, 1.0));
    return vec4(lit2(vec3(across * (Y / hw) * 0.7, -1.0), vec3(0.8 * tone), 16.0), 1.0) * on;
}

// The changing inner decoration: 1 a starburst at the centre, 2 small teeth pointing inward.
vec4 faceExtra(float r, float a, vec2 dir, float extra, float aa) {
    vec2 tang = vec2(-dir.y, dir.x);
    if (extra > 0.5 && extra < 1.5) {
        float sec = TAU / 40.0;
        float id = floor(a / sec + 0.5);
        float b = a - id * sec;
        float len = 0.16 * (0.25 + 0.75 * band(specX(id * sec)));
        float on = cov(r * sin(b), 0.004, aa) * span(r * cos(b), 0.05, 0.05 + len, aa);
        if (on <= 0.0) return vec4(0.0);
        return vec4(lit2(vec3(0.0, 0.0, -1.0), vec3(0.85), 16.0), 1.0) * on;
    }
    if (extra > 1.5) {
        float sec = TAU / 30.0;
        float u = fract(a / sec + 0.5) - 0.5;
        float v = (0.552 - r) / 0.06;
        float aaU = aa / (sec * max(r, 0.1));
        float on = (1.0 - smoothstep(-aaU, aaU, abs(u) - 0.42 * (1.0 - v))) * span(v, 0.0, 1.0, aa / 0.06);
        if (on <= 0.0) return vec4(0.0);
        return vec4(lit2(vec3(tang * sign(u) * 0.75 - dir * 0.35, -1.0), vec3(0.8), 20.0), 1.0) * on;
    }
    return vec4(0.0);
}

void decoAt(float k, out float style, out float extra) {
    float m = mod(k, 6.0);
    style = 0.0;
    extra = 0.0;
    if (m > 0.5 && m < 1.5) extra = 1.0;
    else if (m > 1.5 && m < 2.5) style = 1.0;
    else if (m > 2.5 && m < 3.5) extra = 2.0;
    else if (m > 3.5 && m < 4.5) style = 2.0;
    else if (m > 4.5) { style = 1.0; extra = 1.0; }
}

vec4 medallionFace(vec2 q, float aa) {
    float r = length(q);
    float a = atan(q.y, q.x);
    vec2 dir = q / max(r, 1e-4);
    vec2 tang = vec2(-dir.y, dir.x);
    vec4 c = vec4(0.0);
    // Inner silver wires.
    c = over(c, wire(r, dir, 0.575, 0.004, aa, vec3(0.7)));
    c = over(c, wire(r, dir, 0.6, 0.007, aa, vec3(0.75)));
    // Spectrum and decorations, crossfading into the next pattern every 4 s.
    float k = floor(ST / 4.0);
    float f = ease((ST - k * 4.0 - 3.3) / 0.7);
    float s0;
    float e0;
    float s1;
    float e1;
    decoAt(k, s0, e0);
    decoAt(k + 1.0, s1, e1);
    if (r > 0.62 && r < 0.97) {
        vec4 l = faceSpectrum(q, r, a, dir, s0, aa) * (1.0 - f);
        if (f > 0.0) l += faceSpectrum(q, r, a, dir, s1, aa) * f;
        c = over(c, l);
    }
    if (r < 0.57) {
        vec4 l = faceExtra(r, a, dir, e0, aa) * (1.0 - f);
        if (f > 0.0) l += faceExtra(r, a, dir, e1, aa) * f;
        c = over(c, l);
    }
    // The accent ring (a fine one inside a thick one).
    c = over(c, wire(r, dir, 0.985, 0.004, aa, ACC));
    c = over(c, wire(r, dir, 1.0, 0.011, aa, ACC));
    // The dark band and its pyramid teeth (a lit face and a shaded one).
    if (r > 1.01 && r < 1.11) {
        float bed = span(r, 1.02, 1.1, aa);
        vec4 l = vec4(lit2(vec3(0.0, 0.0, -1.0), vec3(0.07), 30.0), 1.0) * bed;
        float sec = TAU / 96.0;
        float u = fract(a / sec + 0.5) - 0.5;
        float v = (r - 1.03) / 0.055;
        float aaU = aa / (sec * r);
        float on = (1.0 - smoothstep(-aaU, aaU, abs(u) - 0.4 * (1.0 - v))) * span(v, 0.0, 1.0, aa / 0.055);
        if (on > 0.0) l = over(l, vec4(lit2(vec3(tang * sign(u) * 0.8 + dir * 0.35, -1.0), ACC, 22.0), 1.0) * on);
        c = over(c, l);
    }
    // The outer silver wire (lifts off as a band at the end of the shot).
    c = over(c, wire(r, dir, 1.125, 0.01, aa, vec3(0.75)) * (1.0 - ease(EXPAND * 8.0)));
    return c;
}

// Ray-march steps for the solids. Phones (OpenGL ES) take fewer: at their smaller render size
// the difference doesn't show, and it is most of this scene's cost.
#ifdef GL_ES
#define SOLID_STEPS 48
#else
#define SOLID_STEPS 80
#endif

// ---- background ------------------------------------------------------------------------------------

// Soft, out-of-focus specks of light drifting slowly and steadily (neutral).
vec3 stars(vec2 p) {
    vec3 c = vec3(0.0);
    for (int i = 0; i < 2; i++) {
        float fi = float(i);
        vec2 q = p * (3.5 + 3.0 * fi) + vec2(u_time * (0.025 + 0.015 * fi), u_time * (0.008 - 0.012 * fi)) + fi * 7.3;
        vec2 id = floor(q);
        vec2 f = fract(q) - 0.5;
        float h = hash(id + fi * 13.0);
        vec2 o = (vec2(hash(id + 3.1), hash(id + 7.7)) - 0.5) * 0.5;
        float d = length(f - o);
        float glow = exp(-d * d * (22.0 + 26.0 * fi)) * step(0.78, h);
        float breathe = 0.7 + 0.3 * sin(u_time * (0.3 + 0.3 * h) + h * 40.0);
        c += vec3(0.75) * glow * breathe * (0.07 + 0.04 * fi);
    }
    return c;
}

// ---- the shots ------------------------------------------------------------------------------------

// Crown positions: pos -1 is the newest crown being born, then 0, 1, ...; the radius for a
// position, for the medallion (m) or the crown shot.
float crownR(float pos, float med) {
    if (pos < 2.0) return 0.95 + 0.35 * pos;
    return 1.65 + 0.35 * (pos - 2.0) + 5.0 * (pos - 2.0) * (pos - 2.0);
}


vec3 scene(vec2 uv, vec2 p) {
    float t = u_time + T_OFFSET;
    float k = floor(t / SHOT);
    SH = mod(k, 4.0);
    ST = t - k * SHOT;
    SPIN = u_travel * 0.6;
    // The accent as metal: full brightness with its hue; very dark or grey accents lifted a little.
    vec3 acc = max(u_accent, vec3(0.0));
    float mx = max(max(acc.r, acc.g), acc.b);
    acc = mx > 0.002 ? acc / mx : vec3(1.0);
    float lum = dot(acc, vec3(0.299, 0.587, 0.114));
    ACC = mix(acc, vec3(1.0), clamp((0.45 - lum) * 0.6, 0.0, 0.25)) * 0.9;
    GYRO = 0.0;
    EXPAND = 0.0;
    CF0 = 0.0; CF1 = 0.0; CF2 = 0.0; CF3 = 0.0;
    CR0 = 1.0; CR1 = 1.0; CR2 = 1.0; CR3 = 1.0;
    CI0 = 0.0;
    MR = mat3(1.0);

    float vis;
    float dist;
    float focal = 1.8;
    float yaw = 0.0;
    float pitch = 0.0;
    if (SH < 0.5) {
        vis = ease(ST / 1.5) * ease((26.3 - ST) / 1.8);
        dist = mix(4.6, 2.4, ease(ST / 6.5));
        yaw = 0.2 * sin(ST * 0.09 + 0.5);
        pitch = 0.07 * sin(ST * 0.07);
        // The spectrum ring: nearly face-on, tilting edge-on around 7.5 s and 21 s.
        TILT = 0.25 + 0.06 * sin(ST * 0.4) + 1.27 * (bump(ST, 7.5, 2.6) + bump(ST, 21.0, 3.2));
        MA = rotZ(SPIN * 0.04) * rotX(TILT) * rotY(0.2 * sin(ST * 0.13));
        MB = rotY(0.35 + 0.1 * sin(SPIN * 0.05)) * rotX(0.15);
        // The toothed band crosses the frame on a slant as the camera arrives, then settles to
        // frame the edges.
        MC = rotZ(SPIN * 0.1) * rotX(mix(1.15, 0.42, ease(ST / 9.0)) + 0.08 * sin(SPIN * 0.06)) * rotY(0.35 + 0.15 * sin(SPIN * 0.04));
        MD = rotY(-0.5 + 0.15 * sin(SPIN * 0.05)) * rotX(0.2);
        ME = rotX(0.6 + 0.2 * sin(SPIN * 0.04)) * rotY(0.7);
    } else if (SH < 1.5) {
        vis = ease((ST - 0.3) / 2.5) * ease((27.0 - ST) / 0.5);
        dist = mix(4.8, 2.5, ease(ST / 4.5));
        MR = rotX(0.16 * sin(SPIN * 0.11)) * rotY(0.22 * sin(SPIN * 0.08 + 1.0));
        // The crown: at 9.5 s and 19.5 s it shoots outward while the next fades in at its place;
        // at 24.8 s it shoots out with the expanding bands.
        float e = floor((ST - 9.5) / 10.0);
        float le = ST - 9.5 - e * 10.0;
        float g = clamp(le / 1.6, 0.0, 1.0);
        CI0 = e;
        CR0 = 1.45;
        CF0 = e < -0.5 ? 1.0 : ease(le / 1.4);
        CR1 = 1.45 + 3.0 * g * g;
        CF1 = e < -0.5 ? 0.0 : 1.0 - ease(g * 1.3);
        float g2 = clamp((ST - 24.8) / 1.6, 0.0, 1.0);
        CR0 += 3.0 * g2 * g2;
        CF0 *= 1.0 - ease(g2 * 1.3);
        GYRO = ease((ST - 14.0) / 1.5) * ease((24.5 - ST) / 1.5);
        MA = rotY(SPIN * 0.45);
        MB = rotX(SPIN * 0.38 + 1.2);
        EXPAND = clamp((ST - 24.8) / 2.2, 0.0, 1.0);
    } else if (SH < 2.5) {
        vis = ease(ST / 1.5) * ease((27.0 - ST) / 1.0);
        dist = mix(4.2, 3.2, ease(ST / 4.5));
        yaw = 0.15 * sin(ST * 0.1);
        MR = rotX(SPIN * 0.2 + 0.4) * rotY(0.5);
        // Every 6.5 s the outer crown shoots away and a new one is born by the core.
        float ph = ST - 2.0;
        float e = floor(ph / 6.5);
        float f = ease((ph - e * 6.5) / 1.8);
        CI0 = e;
        CR0 = crownR(-1.0 + f, 0.0);
        CR1 = crownR(f, 0.0);
        CR2 = crownR(1.0 + f, 0.0);
        CR3 = crownR(2.0 + f, 0.0);
        CF0 = f;
        CF1 = 1.0;
        CF2 = 1.0;
        CF3 = 1.0 - ease(f * 1.4);
        // One plane for all the crowns: it leans slowly from nearly facing the camera to nearly
        // edge-on and back (as in the video), while the crowns turn together inside it.
        float lean = 0.8 + 0.55 * sin(ST * 0.24 - 1.3);
        MA = rotZ(SPIN * 0.15) * rotX(lean) * rotY(0.35 * sin(ST * 0.17 + 0.6));
    } else {
        vis = ease(ST / 1.5) * ease((26.3 - ST) / 1.8);
        dist = mix(3.8, 2.5, ease(ST / 5.0));
        focal = 2.0;
        yaw = 0.18 * sin(ST * 0.08);
        pitch = 0.06 * sin(ST * 0.06 + 1.0);
        // Nested gimbals: each ring turns inside the frame of the one around it.
        mat3 g0 = rotX(SPIN * 0.31) * rotY(0.3);
        mat3 g1 = rotY(SPIN * 0.43 + 1.0) * g0;
        mat3 g2 = rotX(SPIN * 0.27 + 2.0) * g1;
        MC = g0;
        MB = g1;
        MA = g2;
        MD = rotZ(SPIN * 0.05) * rotX(1.0 + 0.35 * sin(SPIN * 0.1)) * rotY(0.25 * sin(SPIN * 0.07));
        ME = rotZ(-SPIN * 0.08) * rotX(0.9 + 0.2 * sin(SPIN * 0.05)) * rotY(-0.6);
        MF = rotY(0.55 + 0.12 * sin(SPIN * 0.04)) * rotX(0.2);
        MG = rotX(0.5 + 0.2 * sin(SPIN * 0.03)) * rotY(-0.7);
    }

    // Camera, looking at the centre.
    vec3 ro = rotY(yaw) * rotX(pitch) * vec3(0.0, 0.0, -dist);
    vec3 fwd = normalize(-ro);
    vec3 right = normalize(cross(vec3(0.0, 1.0, 0.0), fwd));
    vec3 up = cross(fwd, right);
    vec3 rd = normalize(p.x * right + p.y * up + focal * fwd);
    RD = rd;
    float aaRay = 1.5 * (2.0 / u_res.y) / focal;

    vec3 c = stars(p);
    if (vis <= 0.0) return vec3(0.0);

    // The medallion's flat face.
    vec4 face = vec4(0.0);
    float tp = -1.0;
    if (SH > 0.5 && SH < 1.5) {
        vec3 roL = MR * ro;
        vec3 rdL = MR * rd;
        if (abs(rdL.z) > 1e-4) {
            float th = -roL.z / rdL.z;
            if (th > 0.0) {
                tp = th;
                face = medallionFace((roL + rdL * th).xy, aaRay * th / max(abs(rdL.z), 0.3));
            }
        }
    }

    // The solids, with a soft edge from the ray's closest pass.
    float tt = 0.25;
    float hit = -1.0;
    float best = 1e5;
    float bestT = 0.0;
    float mat = 0.0;
    for (int i = 0; i < SOLID_STEPS; i++) {
        vec2 m = map(ro + rd * tt);
        float ratio = m.x / tt;
        if (ratio < best) {
            best = ratio;
            bestT = tt;
            mat = m.y;
        }
        if (m.x < 0.0005 * tt) {
            hit = tt;
            mat = m.y;
            break;
        }
        tt += m.x * 0.9;
        if (tt > 9.0) break;
    }
    float cover = hit > 0.0 ? 1.0 : 1.0 - smoothstep(0.0, aaRay, best);
    float solidT = hit > 0.0 ? hit : bestT;
    vec3 solid = vec3(0.0);
    if (cover > 0.0) {
        vec3 pos = ro + rd * solidT;
        solid = shadeSolid(normalAt(pos, solidT), rd, mat);
    }

    if (tp > 0.0 && (cover <= 0.0 || tp < solidT)) {
        c = mix(c, solid, cover);
        c = c * (1.0 - face.a) + face.rgb;
    } else {
        c = c * (1.0 - face.a) + face.rgb;
        c = mix(c, solid, cover);
    }
    return tonemap(c * 1.15) * vis;
}
