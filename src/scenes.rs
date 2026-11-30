//! GPU scenes for Big Picture: each scene is a fragment shader (shaders/*.glsl) run in the same
//! OpenGL context Slint draws the UI with, just before Slint draws each frame. The result goes
//! into a texture that Slint shows as an ordinary image, so there is no copy between CPU and GPU
//! and every pixel is computed at the screen's own resolution: smooth and sharp at little cost.
//!
//! Per frame the CPU only uploads 2 KB (spectrum and waveform) and a few numbers. Programs are
//! compiled the first time a scene shows; textures are made once per size and reused. Scenes
//! that leave trails read their own previous frame (two textures used in turn). A scene change
//! dissolves: both scenes render for a moment and the UI fades one into the other.

use std::num::NonZeroU32;

use glow::HasContext;

pub struct SceneInfo {
    pub name: &'static str,
    source: &'static str,
}

/// The scenes, in the order the settings list them: Órbita, then VLC's classics made again here (Goom,
/// its spectrum and spectrometer as Barras, its scope, projectM as Líquido), then the new ones.
pub const SCENES: [SceneInfo; 14] = [
    SceneInfo { name: "Órbita", source: include_str!("../shaders/orbit.glsl") },
    SceneInfo { name: "Goom", source: include_str!("../shaders/goom.glsl") },
    SceneInfo { name: "Barras", source: include_str!("../shaders/bars.glsl") },
    SceneInfo { name: "Osciloscopio", source: include_str!("../shaders/scope.glsl") },
    SceneInfo { name: "Líquido", source: include_str!("../shaders/liquid.glsl") },
    SceneInfo { name: "Nebulosa", source: include_str!("../shaders/nebula.glsl") },
    SceneInfo { name: "Halo", source: include_str!("../shaders/halo.glsl") },
    SceneInfo { name: "Túnel", source: include_str!("../shaders/tunnel.glsl") },
    SceneInfo { name: "Horizonte", source: include_str!("../shaders/horizon.glsl") },
    SceneInfo { name: "Warp", source: include_str!("../shaders/warp.glsl") },
    SceneInfo { name: "Caleidoscopio", source: include_str!("../shaders/kaleido.glsl") },
    SceneInfo { name: "Orbe", source: include_str!("../shaders/orb.glsl") },
    SceneInfo { name: "Plasma", source: include_str!("../shaders/plasma.glsl") },
    SceneInfo { name: "Láseres", source: include_str!("../shaders/lasers.glsl") },
];

const COMMON: &str = include_str!("../shaders/common.glsl");
const VERTEX: &str = "attribute vec2 a_pos;\nvarying vec2 v_uv;\nvoid main() {\n    v_uv = a_pos * 0.5 + 0.5;\n    gl_Position = vec4(a_pos, 0.0, 1.0);\n}\n";

/// Width of the data texture: spectrum and waveform resampled to this many points.
pub const DATA: usize = 256;

/// What a frame needs from the app.
#[derive(Clone)]
pub struct Frame {
    pub scene: usize,
    /// The scene fading out and how far the new one is in (1 when there is none).
    pub previous: Option<usize>,
    pub time: f32,
    pub travel: f32,
    pub bass: f32,
    pub mid: f32,
    pub high: f32,
    pub energy: f32,
    pub kick: f32,
    pub soft: bool,
    pub colours: [[f32; 3]; 3],
    /// Koda's accent, 0..1 (Órbita's metallic accent).
    pub accent: [f32; 3],
    /// Row 0 spectrum, row 1 waveform (0..255), `DATA` bytes each, as RGBA texels (R used).
    pub data: Vec<u8>,
}

/// The textures to show, for the scene and the one fading out.
pub struct Output {
    pub texture: NonZeroU32,
    pub previous: Option<NonZeroU32>,
    pub size: (u32, u32),
}

struct Program {
    id: glow::NativeProgram,
    position: u32,
    uniforms: Vec<(&'static str, Option<glow::NativeUniformLocation>)>,
}

const UNIFORMS: [&str; 15] =
    ["u_res", "u_time", "u_travel", "u_bass", "u_mid", "u_high", "u_energy", "u_kick", "u_soft", "u_c1", "u_c2", "u_c3", "u_accent", "u_data", "u_prev"];

/// Two textures a scene draws into in turn (the other one is its previous frame).
struct Target {
    scene: usize,
    textures: [glow::NativeTexture; 2],
    framebuffers: [glow::NativeFramebuffer; 2],
    current: usize,
}

pub struct Renderer {
    gl: glow::Context,
    embedded: bool,
    vertex_array: Option<glow::NativeVertexArray>,
    quad: glow::NativeBuffer,
    data: glow::NativeTexture,
    programs: Vec<Option<Result<Program, String>>>,
    targets: Vec<Target>,
    size: (i32, i32),
}

impl Renderer {
    /// # Safety
    /// Must be called with Slint's OpenGL context current (the rendering notifier's setup).
    pub unsafe fn new(gl: glow::Context) -> Result<Self, String> {
        let version = gl.version();
        let embedded = version.is_embedded;
        let vertex_array = if version.major >= 3 { gl.create_vertex_array().ok() } else { None };
        let quad = gl.create_buffer()?;
        let saved = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING);
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad));
        let corners: [f32; 12] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 1.0];
        let bytes: Vec<u8> = corners.iter().flat_map(|v| v.to_ne_bytes()).collect();
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        gl.bind_buffer(glow::ARRAY_BUFFER, NonZeroU32::new(saved as u32).map(glow::NativeBuffer));
        let data = new_texture(&gl, DATA as i32, 2)?;
        Ok(Self { gl, embedded, vertex_array, quad, data, programs: (0..SCENES.len()).map(|_| None).collect(), targets: Vec::new(), size: (0, 0) })
    }

    fn program(&mut self, scene: usize) -> Result<&Program, String> {
        if self.programs[scene].is_none() {
            let compiled = unsafe { self.compile(scene) };
            if let Err(error) = &compiled {
                crate::engine::debug!("scene {} failed: {error}", SCENES[scene].name);
            }
            self.programs[scene] = Some(compiled);
        }
        self.programs[scene].as_ref().expect("just set").as_ref().map_err(Clone::clone)
    }

    unsafe fn compile(&self, scene: usize) -> Result<Program, String> {
        let gl = &self.gl;
        let header = if self.embedded { "#version 100\nprecision highp float;\n" } else { "#version 120\n" };
        let fragment = format!("{header}{COMMON}\n{}", SCENES[scene].source);
        let vertex = format!("{header}{VERTEX}");
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, source) in [(glow::VERTEX_SHADER, vertex.as_str()), (glow::FRAGMENT_SHADER, fragment.as_str())] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(log);
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.bind_attrib_location(program, 0, "a_pos");
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(log);
        }
        let uniforms = UNIFORMS.iter().filter(|n| !n.is_empty()).map(|&name| (name, gl.get_uniform_location(program, name))).collect();
        Ok(Program { id: program, position: 0, uniforms })
    }

    /// Makes (or remakes, at a new size) the textures of a scene.
    unsafe fn target(&mut self, scene: usize) -> Result<usize, String> {
        if let Some(i) = self.targets.iter().position(|t| t.scene == scene) {
            return Ok(i);
        }
        let gl = &self.gl;
        let mut textures = Vec::new();
        let mut framebuffers = Vec::new();
        for _ in 0..2 {
            let texture = new_texture(gl, self.size.0, self.size.1)?;
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            textures.push(texture);
            framebuffers.push(framebuffer);
        }
        self.targets.push(Target { scene, textures: [textures[0], textures[1]], framebuffers: [framebuffers[0], framebuffers[1]], current: 0 });
        Ok(self.targets.len() - 1)
    }

    unsafe fn drop_target(&mut self, index: usize) {
        let target = self.targets.remove(index);
        for i in 0..2 {
            self.gl.delete_framebuffer(target.framebuffers[i]);
            self.gl.delete_texture(target.textures[i]);
        }
    }

    /// Renders the frame's scene (and the one fading out) at `width` × `height`.
    ///
    /// # Safety
    /// Must be called with Slint's OpenGL context current (the rendering notifier, before
    /// rendering). Leaves the GL state as it found it.
    pub unsafe fn render(&mut self, frame: &Frame, width: u32, height: u32) -> Option<Output> {
        let size = (width.max(16) as i32, height.max(16) as i32);
        let saved = SavedState::take(&self.gl, self.vertex_array.is_some());
        if size != self.size {
            while !self.targets.is_empty() {
                self.drop_target(0);
            }
            self.size = size;
        }
        // Textures of scenes that are not on screen any more are freed.
        let mut i = 0;
        while i < self.targets.len() {
            let scene = self.targets[i].scene;
            if scene != frame.scene && Some(scene) != frame.previous {
                self.drop_target(i);
            } else {
                i += 1;
            }
        }
        let gl = &self.gl;
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.data));
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, DATA as i32, 2, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&frame.data)));
        let texture = self.draw(frame, frame.scene);
        let previous = frame.previous.and_then(|scene| self.draw(frame, scene));
        saved.restore(&self.gl);
        texture.map(|texture| Output { texture, previous, size: (size.0 as u32, size.1 as u32) })
    }

    unsafe fn draw(&mut self, frame: &Frame, scene: usize) -> Option<NonZeroU32> {
        let target = self.target(scene).ok()?;
        let (size, vertex_array, quad, data) = (self.size, self.vertex_array, self.quad, self.data);
        let program = self.program(scene).ok()?;
        let (id, position) = (program.id, program.position);
        let uniforms = program.uniforms.clone();
        let gl = &self.gl;
        let t = &mut self.targets[target];
        let (read, write) = (t.current, 1 - t.current);
        t.current = write;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.framebuffers[write]));
        gl.viewport(0, 0, size.0, size.1);
        gl.disable(glow::BLEND);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.use_program(Some(id));
        if let Some(vao) = vertex_array {
            gl.bind_vertex_array(Some(vao));
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad));
        gl.enable_vertex_attrib_array(position);
        gl.vertex_attrib_pointer_f32(position, 2, glow::FLOAT, false, 8, 0);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(data));
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(t.textures[read]));
        let colour = |i: usize| frame.colours[i];
        for (name, location) in &uniforms {
            let location = location.as_ref();
            match *name {
                "u_res" => gl.uniform_2_f32(location, size.0 as f32, size.1 as f32),
                "u_time" => gl.uniform_1_f32(location, frame.time),
                "u_travel" => gl.uniform_1_f32(location, frame.travel),
                "u_bass" => gl.uniform_1_f32(location, frame.bass),
                "u_mid" => gl.uniform_1_f32(location, frame.mid),
                "u_high" => gl.uniform_1_f32(location, frame.high),
                "u_energy" => gl.uniform_1_f32(location, frame.energy),
                "u_kick" => gl.uniform_1_f32(location, frame.kick),
                "u_soft" => gl.uniform_1_f32(location, if frame.soft { 1.0 } else { 0.0 }),
                "u_c1" => gl.uniform_3_f32(location, colour(0)[0], colour(0)[1], colour(0)[2]),
                "u_c2" => gl.uniform_3_f32(location, colour(1)[0], colour(1)[1], colour(1)[2]),
                "u_c3" => gl.uniform_3_f32(location, colour(2)[0], colour(2)[1], colour(2)[2]),
                "u_accent" => gl.uniform_3_f32(location, frame.accent[0], frame.accent[1], frame.accent[2]),
                "u_data" => gl.uniform_1_i32(location, 0),
                "u_prev" => gl.uniform_1_i32(location, 1),
                _ => {}
            }
        }
        gl.draw_arrays(glow::TRIANGLES, 0, 6);
        gl.disable_vertex_attrib_array(position);
        Some(t.textures[write].0)
    }
}

unsafe fn new_texture(gl: &glow::Context, width: i32, height: i32) -> Result<glow::NativeTexture, String> {
    let texture = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA as i32, width, height, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    Ok(texture)
}

/// The GL state Slint's renderer relies on, put back after the scenes draw.
struct SavedState {
    framebuffer: i32,
    viewport: [i32; 4],
    program: i32,
    array_buffer: i32,
    vertex_array: Option<i32>,
    active_texture: i32,
    textures: [i32; 2],
    blend: bool,
    scissor: bool,
    stencil: bool,
    depth: bool,
}

impl SavedState {
    unsafe fn take(gl: &glow::Context, vertex_arrays: bool) -> Self {
        let mut viewport = [0; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        let mut textures = [0; 2];
        for (i, unit) in [glow::TEXTURE0, glow::TEXTURE1].into_iter().enumerate() {
            gl.active_texture(unit);
            textures[i] = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
        }
        gl.active_texture(active_texture as u32);
        Self {
            framebuffer: gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING),
            viewport,
            program: gl.get_parameter_i32(glow::CURRENT_PROGRAM),
            array_buffer: gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING),
            vertex_array: vertex_arrays.then(|| gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING)),
            active_texture,
            textures,
            blend: gl.is_enabled(glow::BLEND),
            scissor: gl.is_enabled(glow::SCISSOR_TEST),
            stencil: gl.is_enabled(glow::STENCIL_TEST),
            depth: gl.is_enabled(glow::DEPTH_TEST),
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        let id = |raw: i32| NonZeroU32::new(raw as u32);
        gl.bind_framebuffer(glow::FRAMEBUFFER, id(self.framebuffer).map(glow::NativeFramebuffer));
        gl.viewport(self.viewport[0], self.viewport[1], self.viewport[2], self.viewport[3]);
        gl.use_program(id(self.program).map(glow::NativeProgram));
        if let Some(vao) = self.vertex_array {
            gl.bind_vertex_array(id(vao).map(glow::NativeVertexArray));
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, id(self.array_buffer).map(glow::NativeBuffer));
        for (i, unit) in [glow::TEXTURE0, glow::TEXTURE1].into_iter().enumerate() {
            gl.active_texture(unit);
            gl.bind_texture(glow::TEXTURE_2D, id(self.textures[i]).map(glow::NativeTexture));
        }
        gl.active_texture(self.active_texture as u32);
        for (cap, on) in [(glow::BLEND, self.blend), (glow::SCISSOR_TEST, self.scissor), (glow::STENCIL_TEST, self.stencil), (glow::DEPTH_TEST, self.depth)] {
            if on {
                gl.enable(cap);
            } else {
                gl.disable(cap);
            }
        }
    }
}

/// The three scene colours: the cover's own (as many as it has), completed from the first one
/// or, for a grey cover, from the accent.
pub fn palette(cover: &[[f32; 3]], accent: (u8, u8, u8)) -> [[f32; 3]; 3] {
    let base = match cover.first() {
        Some(c) => ((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8),
        None => accent,
    };
    let mut out = colours(base);
    for (slot, colour) in out.iter_mut().zip(cover) {
        *slot = *colour;
    }
    out
}

/// The three scene colours from one colour: it, a lighter one turned toward cyan, and a deeper
/// one turned the other way (all bright enough to glow on black).
pub fn colours(accent: (u8, u8, u8)) -> [[f32; 3]; 3] {
    let (h, s, l) = rgb_to_hsl(accent);
    let s = s.max(0.55);
    [hsl_to_rgb(h, s, l.clamp(0.45, 0.65)), hsl_to_rgb((h + 0.14).fract(), s, 0.72), hsl_to_rgb((h + 0.8).fract(), s, 0.5)]
}

fn rgb_to_hsl((r, g, b): (u8, u8, u8)) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

/// Fills the 256×2 data texture: the 36 bands stretched smoothly across row 0, the waveform in
/// row 1 (both as 0..255 in the red channel).
pub fn fill_data(data: &mut Vec<u8>, bands: &[f32], wave: &[f32]) {
    data.resize(DATA * 2 * 4, 0);
    for x in 0..DATA {
        let f = x as f32 / (DATA - 1) as f32 * (bands.len() - 1) as f32;
        let (i, t) = (f.floor() as usize, f.fract());
        let level = bands[i] * (1.0 - t) + bands[(i + 1).min(bands.len() - 1)] * t;
        data[x * 4] = (level.clamp(0.0, 1.0) * 255.0) as u8;
        let w = wave[x * wave.len() / DATA];
        data[(DATA + x) * 4] = ((w.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_stretches_bands_and_wave() {
        let mut data = Vec::new();
        let mut bands = [0.0; 36];
        bands[35] = 1.0;
        fill_data(&mut data, &bands, &[1.0; 256]);
        assert_eq!(data.len(), 256 * 2 * 4);
        assert_eq!(data[0], 0);
        assert_eq!(data[255 * 4], 255, "the last band reaches the right edge");
        assert_eq!(data[256 * 4], 255, "a full-scale wave is at the top");
    }

    #[test]
    fn colours_stay_bright_and_distinct() {
        let [a, b, c] = colours((45, 212, 191));
        for colour in [a, b, c] {
            assert!(colour.iter().cloned().fold(0.0, f32::max) > 0.4, "{colour:?} glows");
        }
        assert!(a != b && b != c);
        // Grey accents still give coloured light.
        let [g, ..] = colours((128, 128, 128));
        assert!(g[0] != g[1] || g[1] != g[2]);
    }

    #[test]
    fn every_scene_has_a_scene_function() {
        for scene in &SCENES {
            assert!(scene.source.contains("vec3 scene(vec2 uv, vec2 p)"), "{}", scene.name);
        }
    }
}
