//! The GPU's route on Android (DIL's dil_video_mediacodec.cpp, D92 stage 4): FFmpeg's
//! MediaCodec decoders (h264_mediacodec, ...: the NDK's codec) rendering into an
//! AImageReader's window -- one a file, the device's -- whose images are AHardwareBuffers,
//! imported as EGL images and drawn into the element's texture through an external sampler,
//! which converts the colours itself. A small shader turns the picture and keeps the crop.
//! OpenGL ES only, Android 8 (API 26) and later: elsewhere videos decode on the CPU. Any
//! step that fails makes the player fall back to the CPU.

use crate::ff::{File, GpuDevice, TakenFrame};
use rdil_render::draw::TextureId;
use rdil_render::gpu;
use rdil_sys::android::imagereader::{Image, ImageReader};
use rdil_sys::gl::{self, Gl};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The frames are drawn with OpenGL, as last noted.
static GL: AtomicBool = AtomicBool::new(false);

const TEXTURE_EXTERNAL_OES: u32 = 0x8D65;
const TEXTURE_BINDING_EXTERNAL_OES: u32 = 0x8D67;

pub fn note_renderer() {
    GL.store(gpu::gl_selected() && gpu::ready(), Ordering::Relaxed);
}

thread_local! {
    /// The reader decoder_device() made on this (decoding) thread, for its Convert.
    static READER: RefCell<Option<Arc<Mutex<ImageReader>>>> = const { RefCell::new(None) };
}

/// Decoding thread: a device of this file's own, over a new reader's window.
pub fn decoder_device() -> Option<GpuDevice> {
    if !GL.load(Ordering::Relaxed) {
        return None;
    }
    let Some(reader) = ImageReader::new() else {
        rdil_core::log::info("video", "no image reader (Android 8 and later): videos decode on the CPU");
        return None;
    };
    let device = GpuDevice::mediacodec(reader.window())?;
    READER.with(|r| *r.borrow_mut() = Some(Arc::new(Mutex::new(reader))));
    Some(device)
}

/// A decoded picture, still the decoder's buffer, and the reader it goes to.
pub struct Picture {
    frame: Mutex<TakenFrame>,
    reader: Arc<Mutex<ImageReader>>,
    /// the target's size
    w: i32,
    h: i32,
    rotation: i32,
}

/// The decoding thread's side: the reader its device renders into.
#[derive(Default)]
pub struct Convert {
    reader: Option<Arc<Mutex<ImageReader>>>,
}

impl Convert {
    pub fn picture(&mut self, f: &mut File, w: i32, h: i32, rotation: i32) -> Option<Picture> {
        if self.reader.is_none() {
            self.reader = READER.with(|r| r.borrow_mut().take());
        }
        Some(Picture { frame: Mutex::new(f.take()?), reader: self.reader.clone()?, w, h, rotation })
    }
}

const VERTEX: &str = "
out vec2 vUv;
uniform vec4 uTurn;
uniform vec4 uCrop;   // the picture's part of the buffer: x0, y0, x1, y1 in [0, 1]
void main()
{
    vec2 p = vec2(float((gl_VertexID & 1) * 2 - 1), float((gl_VertexID & 2) - 1));
    vec2 t = mat2(uTurn.xy, uTurn.zw) * p * 0.5 + 0.5;
    vUv = mix(uCrop.xy, uCrop.zw, t);
    gl_Position = vec4(p, 0.0, 1.0);
}
";

const FRAGMENT: &str = "
in vec2 vUv;
out vec4 fragColor;
uniform samplerExternalOES uTex;
void main() { fragColor = vec4(texture(uTex, vUv).rgb, 1.0); }
";

struct Blit {
    program: u32,
    fbo: u32,
    vao: u32,
    tex: u32,
    turn: i32,
    crop: i32,
}

fn compile(g: &Gl, kind: u32, text: &str) -> Option<u32> {
    let head = "#version 300 es\n#extension GL_OES_EGL_image_external_essl3 : require\nprecision mediump float;\n";
    let s = g.create_shader(kind);
    g.shader_source(s, &[head, text]);
    g.compile_shader(s);
    if g.get_shader(s, gl::COMPILE_STATUS) != 0 {
        return Some(s);
    }
    rdil_core::log::error("video", &format!("the MediaCodec shader did not compile: {}", g.get_shader_info_log(s)));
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
        for s in [vs, fs] {
            g.delete_shader(s);
        }
        if g.get_program(program, gl::LINK_STATUS) == 0 {
            g.delete_program(program);
            return None;
        }
        let at = |name| g.get_uniform_location(program, name);
        let before = g.get_integer(gl::CURRENT_PROGRAM);
        g.use_program(program);
        g.uniform_1i(at(c"uTex"), 0);
        g.use_program(before as u32);
        let bound = g.get_integer(TEXTURE_BINDING_EXTERNAL_OES);
        let tex = g.gen_texture();
        g.bind_texture(TEXTURE_EXTERNAL_OES, tex);
        for (name, v) in [(gl::TEXTURE_MIN_FILTER, gl::LINEAR), (gl::TEXTURE_MAG_FILTER, gl::LINEAR), (gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE), (gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE)] {
            g.tex_parameter(TEXTURE_EXTERNAL_OES, name, v);
        }
        g.bind_texture(TEXTURE_EXTERNAL_OES, bound as u32);
        Some(Blit { program, fbo: g.gen_framebuffer(), vao: g.gen_vertex_array(), tex, turn: at(c"uTurn"), crop: at(c"uCrop") })
    }

    /// Draws `img` into `target`, `w` x `h`, and puts every state back.
    fn draw(&self, g: &Gl, img: &Image, rotation: i32, target: u32, w: i32, h: i32) -> bool {
        let Some(ext) = img.import() else { return false };
        let (_, crop) = img.size_and_crop();
        const OFF: [u32; 4] = [gl::BLEND, gl::SCISSOR_TEST, gl::STENCIL_TEST, gl::DEPTH_TEST];
        let (fbo, program, vao, active) = (g.get_integer(gl::FRAMEBUFFER_BINDING), g.get_integer(gl::CURRENT_PROGRAM), g.get_integer(gl::VERTEX_ARRAY_BINDING), g.get_integer(gl::ACTIVE_TEXTURE));
        let viewport = g.get_integer4(gl::VIEWPORT);
        let were = OFF.map(|cap| g.is_enabled(cap));
        OFF.iter().for_each(|&cap| g.disable(cap));
        g.active_texture(gl::TEXTURE0);
        let bound = g.get_integer(TEXTURE_BINDING_EXTERNAL_OES);
        g.bind_texture(TEXTURE_EXTERNAL_OES, self.tex);
        ext.bind();
        g.bind_framebuffer(gl::FRAMEBUFFER, self.fbo);
        g.framebuffer_texture_2d(gl::FRAMEBUFFER, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, target, 0);
        let ok = g.check_framebuffer_status(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
        if ok {
            g.viewport(0, 0, w, h);
            g.use_program(self.program);
            g.bind_vertex_array(self.vao);
            // From the target's position to the picture's, as gpu_vaapi.rs's.
            let [a, b, c, e] = match rotation {
                90 => [0.0, -1.0, 1.0, 0.0],
                180 => [-1.0, 0.0, 0.0, -1.0],
                270 => [0.0, 1.0, -1.0, 0.0],
                _ => [1.0, 0.0, 0.0, 1.0],
            };
            g.uniform_4f(self.turn, a, b, c, e);
            g.uniform_4f(self.crop, crop[0], crop[1], crop[2], crop[3]);
            g.draw_arrays(gl::TRIANGLE_STRIP, 0, 4);
        }
        g.bind_texture(TEXTURE_EXTERNAL_OES, bound as u32);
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
        g.delete_texture(self.tex);
    }
}

/// The frame thread's side, one an element.
#[derive(Default)]
pub struct Show {
    blit: Option<Blit>,
    /// the last picture's image: given back at the next, once the GPU is past it
    held: Option<Image>,
    target: TextureId,
    generation: i32,
}

impl Show {
    /// The context went, and what was made in it.
    pub fn lost(&mut self) {
        self.blit = None;
        self.held = None;
    }

    pub fn show(&mut self, p: &Picture, tex: TextureId) -> bool {
        // the decoder's buffer to its window; the image comes to the reader a moment later
        if !p.frame.lock().unwrap_or_else(|e| e.into_inner()).render() {
            return false;
        }
        let Some(img) = p.reader.lock().unwrap_or_else(|e| e.into_inner()).latest(100) else { return false };
        let drawn = gpu::draw_into_gl(tex, |g, target| {
            if self.blit.is_none() {
                self.blit = Blit::new(g);
                self.generation = gpu::generation();
            }
            self.target = tex;
            self.blit.as_ref().is_some_and(|b| b.draw(g, &img, p.rotation, target, p.w, p.h))
        });
        self.held = Some(img);
        drawn
    }
}

impl Drop for Show {
    fn drop(&mut self) {
        self.held = None;
        if let Some(b) = self.blit.take().filter(|_| self.generation == gpu::generation()) {
            gpu::draw_into_gl(self.target, |g, _| {
                b.delete(g);
                true
            });
        }
    }
}
