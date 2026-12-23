// Koda's own scenes, drawn by the same shaders as the app, behind the page.
const VERTEX = "attribute vec2 a_pos;varying vec2 v_uv;void main(){v_uv=a_pos*.5+.5;gl_Position=vec4(a_pos,0.,1.);}";
const BANDS = 36, POINTS = 256;
const canvas = document.querySelector(".backdrop");
const gl = canvas.getContext("webgl", { alpha: false, antialias: false, powerPreference: "low-power" });
const levels = new Float32Array(BANDS), data = new Uint8Array(POINTS * 2 * 4).fill(128);
const programs = {}, colours = { u_c1: [0.18, 0.83, 0.75], u_c2: [0.3, 0.55, 0.9], u_c3: [0.5, 0.8, 0.45] }, goals = structuredClone(colours);
let common, current, clock = 12, travel = 4, average = 0, kick = 0;

export const drawable = !!gl;
export const mean = (from = 0, to = BANDS) => levels.subarray(from, to).reduce((a, b) => a + b, 0) / (to - from);
export const paint = (c1, c2, c3) => Object.assign(goals, { u_c1: c1, u_c2: c2, u_c3: c3 });

async function load(name) {
	common ??= fetch("/shaders/common.glsl").then((r) => r.text());
	const [head, body] = await Promise.all([common, fetch(`/shaders/${name}.glsl`).then((r) => r.text())]);
	const program = gl.createProgram();
	for (const [kind, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, `precision highp float;\n${head}\n${body}`]]) {
		const shader = gl.createShader(kind);
		gl.shaderSource(shader, source);
		gl.compileShader(shader);
		gl.attachShader(program, shader);
	}
	gl.bindAttribLocation(program, 0, "a_pos");
	gl.linkProgram(program);
	if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(name);
	const at = {};
	for (let i = gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); i--;) {
		const { name: key } = gl.getActiveUniform(program, i);
		at[key] = gl.getUniformLocation(program, key);
	}
	return { program, at };
}

export async function choose(name) {
	programs[name] ??= load(name);
	current = await programs[name];
}

/// The same reading of the music as the app: 36 bands from 40 Hz to 16 kHz that rise fast and fall
/// slowly. Without music, a slow swell keeps the scene breathing.
function listen(sound, idle) {
	for (let b = 0; b < BANDS; b++) {
		let goal = 0;
		if (sound) {
			const step = sound.rate / sound.size, low = 40 * 400 ** (b / BANDS), high = 40 * 400 ** ((b + 1) / BANDS);
			let peak = -200;
			for (let i = Math.max(1, Math.floor(low / step)); i <= Math.max(1, Math.ceil(high / step) - 1) && i < sound.spectrum.length; i++) peak = Math.max(peak, sound.spectrum[i]);
			goal = Math.min(1, Math.max(0, (peak + 13.5 + Math.min(10, Math.max(-2, 2.5 * Math.log2(Math.sqrt(low * high) / 1000))) + 64) / 56));
		} else if (idle) goal = 0.36 - b * 0.006 + 0.16 * Math.sin(clock * 0.9 + b * 0.55) + 0.07 * Math.sin(clock * 1.7 - b * 1.3);
		levels[b] = goal > levels[b] ? levels[b] + (goal - levels[b]) * (sound ? 0.6 : 0.05) : Math.max(levels[b] * (sound ? 0.9 : 0.97), goal);
	}
	for (let x = 0; x < POINTS; x++) {
		const f = (x / (POINTS - 1)) * (BANDS - 1), i = Math.floor(f), t = f - i;
		data[x * 4] = 255 * (levels[i] * (1 - t) + levels[Math.min(i + 1, BANDS - 1)] * t);
		data[(POINTS + x) * 4] = sound ? sound.wave[x * 4] : 128;
	}
	const bass = mean(0, 5), rising = bass - average;
	average = average * 0.94 + bass * 0.06;
	kick *= 0.9;
	if (sound && rising > 0.1 && kick < 0.35) kick = 1;
}

export function step(dt, sound, idle) {
	clock += dt;
	listen(sound, idle);
	travel += dt * (0.5 + 0.8 * mean());
	if (!current) return;
	const most = Math.min(1, (innerWidth < 700 ? 900 : 1280) / Math.max(canvas.clientWidth, canvas.clientHeight));
	const w = Math.round(canvas.clientWidth * most), h = Math.round(canvas.clientHeight * most);
	if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
	gl.viewport(0, 0, w, h);
	gl.useProgram(current.program);
	gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, POINTS, 2, gl.RGBA, gl.UNSIGNED_BYTE, data);
	const { at } = current;
	gl.uniform2f(at.u_res ?? null, w, h);
	gl.uniform1i(at.u_data ?? null, 0);
	for (const [key, value] of Object.entries({ u_time: clock, u_travel: travel, u_bass: mean(0, 5), u_mid: mean(8, 20), u_high: mean(24), u_energy: mean(), u_kick: kick, u_soft: 0 })) gl.uniform1f(at[key] ?? null, value);
	for (const key in colours) {
		colours[key] = colours[key].map((v, i) => v + (goals[key][i] - v) * Math.min(1, dt * 4));
		gl.uniform3fv(at[key] ?? null, colours[key]);
	}
	gl.uniform3fv(at.u_accent ?? null, colours.u_c1);
	gl.drawArrays(gl.TRIANGLES, 0, 6);
}

if (gl) {
	gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
	gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]), gl.STATIC_DRAW);
	gl.enableVertexAttribArray(0);
	gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
	gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
	gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, POINTS, 2, 0, gl.RGBA, gl.UNSIGNED_BYTE, data);
	for (const [key, value] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, key, value);
	levels.forEach((_, b) => { levels[b] = 0.42 - b * 0.006 + 0.12 * Math.sin(b * 1.7); });
}
