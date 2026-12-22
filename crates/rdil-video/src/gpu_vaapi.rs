//! The GPU's route on Linux (DIL's dil_video_vaapi.cpp): VA-API decoding, each picture's
//! planes exported as DMABUFs, imported as EGL images and drawn into the element's texture
//! by a small shader that also does the colour conversion, the rotation and, for HDR, the
//! tone mapping. On the frame thread: the import is into the renderer's own GL context.
//! OpenGL only: under Vulkan there is no device here and videos decode on the CPU. Any step
//! that fails makes the player fall back to the CPU.

use crate::ff::{DmaBuf, File, GpuDevice, TakenFrame};
use rdil_render::draw::TextureId;
use rdil_render::gpu;
use rdil_sys::gl::{self, Gl};
use rdil_sys::linux::egl::{DmaPlane, PlaneImage};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The frames are drawn with OpenGL, as last noted.
static GL: AtomicBool = AtomicBool::new(false);

pub fn note_renderer() {
    GL.store(gpu::gl_selected() && gpu::ready(), Ordering::Relaxed);
}

/// Decoding thread: the one device, opened the first time.
pub fn decoder_device() -> Option<GpuDevice> {
    /// A OnceLock's value is shared: each thread clones it under the lock.
    static DEVICE: OnceLock<Option<std::sync::Mutex<GpuDevice>>> = OnceLock::new();
    if !GL.load(Ordering::Relaxed) {
        return None;
    }
    let d = DEVICE.get_or_init(|| {
        let d = GpuDevice::vaapi();
        if d.is_none() {
            rdil_core::log::info("video", "no VA-API device: videos decode on the CPU");
        }
        d.map(std::sync::Mutex::new)
    });
    d.as_ref().map(|d| d.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// A decoded picture, still the decoder's surface.
pub struct Picture {
    frame: TakenFrame,
    w: i32,
    h: i32,
    rotation: i32,
}

/// Nothing to keep: the frame thread converts.
#[derive(Default)]
pub struct Convert;

impl Convert {
    pub fn picture(&mut self, f: &mut File, w: i32, h: i32, rotation: i32) -> Option<Picture> {
        Some(Picture { frame: f.take()?, w, h, rotation })
    }
}

const VERTEX: &str = "
out vec2 vUv;
uniform vec4 uTurn;
void main()
{
    vec2 p = vec2(float((gl_VertexID & 1) * 2 - 1), float((gl_VertexID & 2) - 1));
    vUv = mat2(uTurn.xy, uTurn.zw) * p * 0.5 + 0.5;
    gl_Position = vec4(p, 0.0, 1.0);
}
";

const FRAGMENT: &str = "
in vec2 vUv;
out vec4 fragColor;
uniform sampler2D uY;
uniform sampler2D uUV;
uniform int uSpace;   // 0 BT.601, 1 BT.709, 2 BT.2020
uniform int uFull;
uniform int uTransfer;   // 0 SDR, 1 PQ, 2 HLG
vec3 pq(vec3 e)
{
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    vec3 p = pow(max(e, vec3(0.0)), vec3(1.0 / m2));
    return pow(max(p - c1, vec3(0.0)) / (c2 - c3 * p), vec3(1.0 / m1)) * 10000.0 / 203.0;
}
vec3 hlg(vec3 e)
{
    const float a = 0.17883277, b = 0.28466892, c = 0.55991073;
    vec3 s = mix(e * e / 3.0, (exp((e - c) / a) + b) / 12.0, step(0.5, e));
    return pow(s, vec3(1.2)) * 1000.0 / 203.0;
}
vec3 tone(vec3 c)
{
    const float peak = 1000.0 / 203.0;
    c = max(mat3(1.6605, -0.1246, -0.0182, -0.5876, 1.1329, -0.1006, -0.0728, -0.0083, 1.1187) * c, vec3(0.0));
    c = c * (1.0 + c / (peak * peak)) / (1.0 + c);
    return mix(12.92 * c, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
void main()
{
    float y = texture(uY, vUv).r;
    vec2 uv = texture(uUV, vUv).rg - vec2(0.5);
    if (uFull == 0) { y = (y - 16.0 / 255.0) * 255.0 / 219.0; uv *= 255.0 / 224.0; }
    float kr = uSpace == 0 ? 0.299 : uSpace == 1 ? 0.2126 : 0.2627;
    float kb = uSpace == 0 ? 0.114 : uSpace == 1 ? 0.0722 : 0.0593;
    float kg = 1.0 - kr - kb;
    vec3 rgb = vec3(y + (2.0 - 2.0 * kr) * uv.y,
                    y - (kb * (2.0 - 2.0 * kb) * uv.x + kr * (2.0 - 2.0 * kr) * uv.y) / kg,
                    y + (2.0 - 2.0 * kb) * uv.x);
    if (uTransfer == 1) rgb = tone(pq(rgb));
    else if (uTransfer == 2) rgb = tone(hlg(rgb));
    fragColor = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
";

/// The shader and what it draws with, in the renderer's context.
struct Blit {
    program: u32,
    fbo: u32,
    vao: u32,
    tex: [u32; 2],
    turn: i32,
    space: i32,
    full: i32,
    transfer: i32,
}

fn compile(g: &Gl, kind: u32, text: &str) -> Option<u32> {
    let head = if g.gles() { "#version 300 es\nprecision highp float;\n" } else { "#version 330 core\n" };
    let s = g.create_shader(kind);
    g.shader_source(s, &[head, text]);
    g.compile_shader(s);
    if g.get_shader(s, gl::COMPILE_STATUS) != 0 {
        return Some(s);
    }
    rdil_core::log::error("video", &format!("the video shader did not compile: {}", g.get_shader_info_log(s)));
    g.delete_shader(s);
    None
}

impl Blit {
    fn new(g: &Gl) -> Option<Blit> {
        let vs = compile(g, gl::VERTEX_SHADER, VERTEX)?;
        let Some(fs) = compile(g, gl::FRAGMENT_SHADER, FRAGMENT) else {
            g.delete_shader(vs);
            return None;
        };
        let program = g.create_program();
        for s in [vs, fs] {
            g.attach_shader(program, s);
        }
        g.link_program(program);
        // the program keeps them while it lives
        for s in [vs, fs] {
            g.delete_shader(s);
        }
        if g.get_program(program, gl::LINK_STATUS) == 0 {
            rdil_core::log::error("video", &format!("the video shader did not link: {}", g.get_program_info_log(program)));
            g.delete_program(program);
            return None;
        }
        let at = |name| g.get_uniform_location(program, name);
        // the planes' units never change
        let before = g.get_integer(gl::CURRENT_PROGRAM);
        g.use_program(program);
        g.uniform_1i(at(c"uY"), 0);
        g.uniform_1i(at(c"uUV"), 1);
        g.use_program(before as u32);
        let bound = g.get_integer(gl::TEXTURE_BINDING_2D);
        let tex = [g.gen_texture(), g.gen_texture()];
        for t in tex {
            g.bind_texture(gl::TEXTURE_2D, t);
            for (name, v) in [(gl::TEXTURE_MIN_FILTER, gl::LINEAR), (gl::TEXTURE_MAG_FILTER, gl::LINEAR), (gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE), (gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE)] {
                g.tex_parameter(gl::TEXTURE_2D, name, v);
            }
        }
        g.bind_texture(gl::TEXTURE_2D, bound as u32);
        Some(Blit { program, fbo: g.gen_framebuffer(), vao: g.gen_vertex_array(), tex, turn: at(c"uTurn"), space: at(c"uSpace"), full: at(c"uFull"), transfer: at(c"uTransfer") })
    }

    /// Draws the two planes into `target`, `w` x `h`, and puts every state back.
    fn draw(&self, g: &Gl, planes: &[PlaneImage; 2], d: &DmaBuf, p: &Picture, target: u32) -> bool {
        const OFF: [u32; 4] = [gl::BLEND, gl::SCISSOR_TEST, gl::STENCIL_TEST, gl::DEPTH_TEST];
        let (fbo, program, vao, active) = (g.get_integer(gl::FRAMEBUFFER_BINDING), g.get_integer(gl::CURRENT_PROGRAM), g.get_integer(gl::VERTEX_ARRAY_BINDING), g.get_integer(gl::ACTIVE_TEXTURE));
        let viewport = g.get_integer4(gl::VIEWPORT);
        let were = OFF.map(|cap| g.is_enabled(cap));
        OFF.iter().for_each(|&cap| g.disable(cap));
        let units = [gl::TEXTURE0, gl::TEXTURE0 + 1];
        let bound = std::array::from_fn::<_, 2, _>(|i| {
            g.active_texture(units[i]);
            let was = g.get_integer(gl::TEXTURE_BINDING_2D);
            g.bind_texture(gl::TEXTURE_2D, self.tex[i]);
            planes[i].bind_to_texture();
            was
        });

        g.bind_framebuffer(gl::FRAMEBUFFER, self.fbo);
        g.framebuffer_texture_2d(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, target, 0);
        let ok = g.check_framebuffer_status(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
        if ok {
            g.viewport(0, 0, p.w, p.h);
            g.use_program(self.program);
            g.bind_vertex_array(self.vao);
            g.uniform_1i(self.space, d.matrix);
            g.uniform_1i(self.full, d.full);
            g.uniform_1i(self.transfer, d.transfer);
            // From the target's position to the picture's, in [-1, 1], column by column. Row
            // 0 of both is the picture's top and sits at clip y = -1, so no flip is in here;
            // a turn is a rotation (determinant 1).
            let [a, b, c, e] = match p.rotation {
                90 => [0.0, -1.0, 1.0, 0.0],
                180 => [-1.0, 0.0, 0.0, -1.0],
                270 => [0.0, 1.0, -1.0, 0.0],
                _ => [1.0, 0.0, 0.0, 1.0],
            };
            g.uniform_4f(self.turn, a, b, c, e);
            g.draw_arrays(gl::TRIANGLE_STRIP, 0, 4);
        }

        for i in 0..2 {
            g.active_texture(units[i]);
            g.bind_texture(gl::TEXTURE_2D, bound[i] as u32);
        }
        g.active_texture(active as u32);
        g.bind_vertex_array(vao as u32);
        g.use_program(program as u32);
        g.bind_framebuffer(gl::FRAMEBUFFER, fbo as u32);
        g.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
        OFF.iter().zip(were).filter(|(_, on)| *on).for_each(|(&cap, _)| g.enable(cap));
        ok
    }

    fn delete(&self, g: &Gl) {
        g.delete_program(self.program);
        g.delete_framebuffer(self.fbo);
        g.delete_vertex_array(self.vao);
        self.tex.iter().for_each(|&t| g.delete_texture(t));
    }
}

/// The frame thread's side, one an element.
#[derive(Default)]
pub struct Show {
    blit: Option<Blit>,
    /// the texture drawn into last: what reaches GL when this goes
    target: TextureId,
    generation: i32,
}

fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

impl Show {
    /// The context went, and what was made in it.
    pub fn lost(&mut self) {
        self.blit = None;
    }

    pub fn show(&mut self, p: &Picture, tex: TextureId) -> bool {
        let Some((d, _mapping)) = p.frame.map() else { return false };
        let formats = if d.ten != 0 { [fourcc(b"R16 "), fourcc(b"GR32")] } else { [fourcc(b"R8  "), fourcc(b"GR88")] };
        let plane = |i: usize, w: i32, h: i32| PlaneImage::import(&DmaPlane { fd: d.fd[i], offset: d.offset[i], pitch: d.pitch[i], fourcc: formats[i], w, h });
        gpu::draw_into_gl(tex, |g, target| {
            let (Some(y), Some(uv)) = (plane(0, d.w, d.h), plane(1, (d.w + 1) / 2, (d.h + 1) / 2)) else { return false };
            if self.blit.is_none() {
                self.blit = Blit::new(g);
                self.generation = gpu::generation();
            }
            self.target = tex;
            self.blit.as_ref().is_some_and(|b| b.draw(g, &[y, uv], &d, p, target))
        })
    }
}

impl Drop for Show {
    /// Every Video makes one of these: left, each would keep a program, a framebuffer and
    /// two textures that hold the last picture's surface.
    fn drop(&mut self) {
        if let Some(b) = self.blit.take().filter(|_| self.generation == gpu::generation()) {
            gpu::draw_into_gl(self.target, |g, _| {
                b.delete(g);
                true
            });
        }
    }
}
