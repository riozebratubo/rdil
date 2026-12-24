//! OpenGL 3.3 / OpenGL ES 3, as rdil's GL backend calls it (DIL's dil_gl.cpp): the entry
//! points it uses, fetched at run time through whatever loader the host's window system
//! has (wglGetProcAddress, eglGetProcAddress, dlsym on the Mac's framework), so no GL
//! library is linked and a machine without one still starts the app.
//!
//! [`Gl::load`] is the one unsafe step: it vouches that a context is current on this
//! thread and that the loader hands back that context's functions. The calls themselves
//! are then safe wrappers: every pointer GL is given comes from a slice whose length is
//! checked against what the call reads or writes.

// One safety argument serves every wrapper (it is written above `impl Gl`), so the
// blocks do not each repeat it.
#![allow(non_snake_case, clippy::too_many_arguments, clippy::undocumented_unsafe_blocks)]

use core::ffi::{CStr, c_char, c_void};

pub type GLenum = u32;
pub type GLuint = u32;
pub type GLint = i32;
pub type GLsizei = i32;

macro_rules! consts {
    ($($name:ident = $v:expr;)*) => { $(pub const $name: GLenum = $v;)* };
}

consts! {
    ZERO = 0; ONE = 1; TRIANGLES = 0x0004; TRIANGLE_STRIP = 0x0005;
    ALWAYS = 0x0207; EQUAL = 0x0202; NOTEQUAL = 0x0205;
    SRC_ALPHA = 0x0302; ONE_MINUS_SRC_ALPHA = 0x0303; DST_ALPHA = 0x0304; ONE_MINUS_DST_ALPHA = 0x0305;
    DST_COLOR = 0x0306; ONE_MINUS_SRC_COLOR = 0x0301;
    FRONT = 0x0404; BACK = 0x0405;
    CULL_FACE = 0x0B44; DEPTH_TEST = 0x0B71; STENCIL_TEST = 0x0B90; BLEND = 0x0BE2; SCISSOR_TEST = 0x0C11;
    STENCIL_CLEAR_VALUE = 0x0B91; STENCIL_FUNC = 0x0B92; STENCIL_VALUE_MASK = 0x0B93; STENCIL_FAIL = 0x0B94;
    STENCIL_PASS_DEPTH_FAIL = 0x0B95; STENCIL_PASS_DEPTH_PASS = 0x0B96; STENCIL_REF = 0x0B97; STENCIL_WRITEMASK = 0x0B98;
    VIEWPORT = 0x0BA2; SCISSOR_BOX = 0x0C10; COLOR_WRITEMASK = 0x0C23;
    UNPACK_ROW_LENGTH = 0x0CF2; UNPACK_ALIGNMENT = 0x0CF5; PACK_ALIGNMENT = 0x0D05; MAX_TEXTURE_SIZE = 0x0D33;
    TEXTURE_2D = 0x0DE1; UNSIGNED_BYTE = 0x1401; UNSIGNED_INT = 0x1405; FLOAT = 0x1406;
    INVERT = 0x150A; RED = 0x1903; RGB = 0x1907; RGBA = 0x1908; KEEP = 0x1E00; VERSION = 0x1F02;
    NEAREST = 0x2600; LINEAR = 0x2601; LINEAR_MIPMAP_LINEAR = 0x2703;
    TEXTURE_MAG_FILTER = 0x2800; TEXTURE_MIN_FILTER = 0x2801; TEXTURE_WRAP_S = 0x2802; TEXTURE_WRAP_T = 0x2803;
    COLOR_BUFFER_BIT = 0x4000; STENCIL_BUFFER_BIT = 0x0400;
    FUNC_ADD = 0x8006; MAX = 0x8008; BLEND_EQUATION_RGB = 0x8009; TEXTURE_BINDING_2D = 0x8069;
    BLEND_DST_RGB = 0x80C8; BLEND_SRC_RGB = 0x80C9; BLEND_DST_ALPHA = 0x80CA; BLEND_SRC_ALPHA = 0x80CB;
    CLAMP_TO_EDGE = 0x812F; FRAMEBUFFER_ATTACHMENT_ALPHA_SIZE = 0x8215; DEPTH_STENCIL_ATTACHMENT = 0x821A; R8 = 0x8229;
    TEXTURE0 = 0x84C0; ACTIVE_TEXTURE = 0x84E0; INCR_WRAP = 0x8507; DECR_WRAP = 0x8508; VERTEX_ARRAY_BINDING = 0x85B5;
    STENCIL_BACK_FUNC = 0x8800; STENCIL_BACK_FAIL = 0x8801; STENCIL_BACK_PASS_DEPTH_FAIL = 0x8802;
    STENCIL_BACK_PASS_DEPTH_PASS = 0x8803; BLEND_EQUATION_ALPHA = 0x883D; STREAM_DRAW = 0x88E0; DEPTH24_STENCIL8 = 0x88F0;
    ARRAY_BUFFER = 0x8892; ELEMENT_ARRAY_BUFFER = 0x8893; ARRAY_BUFFER_BINDING = 0x8894;
    FRAGMENT_SHADER = 0x8B30; VERTEX_SHADER = 0x8B31; COMPILE_STATUS = 0x8B81; LINK_STATUS = 0x8B82; CURRENT_PROGRAM = 0x8B8D;
    STENCIL_BACK_REF = 0x8CA3; STENCIL_BACK_VALUE_MASK = 0x8CA4; STENCIL_BACK_WRITEMASK = 0x8CA5;
    FRAMEBUFFER_BINDING = 0x8CA6; FRAMEBUFFER_COMPLETE = 0x8CD5; COLOR_ATTACHMENT0 = 0x8CE0;
    FRAMEBUFFER = 0x8D40; RENDERBUFFER = 0x8D41;
    TEXTURE_SWIZZLE_R = 0x8E42; TEXTURE_SWIZZLE_G = 0x8E43; TEXTURE_SWIZZLE_B = 0x8E44; TEXTURE_SWIZZLE_A = 0x8E45;
}

/// The entry points, as function pointers: every one fetched by name ("gl" + the field),
/// through one loop over a table of the names (one lookup written out per entry was 2.4 KB
/// of code; the size work after R12).
macro_rules! entries {
    ($($name:ident : fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[repr(C)]
        struct Entries { $($name: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)* }

        /// The names, in the fields' order, each with its NUL.
        const NAMES: &[&str] = &[$(concat!("gl", stringify!($name), "\0"),)*];
        const COUNT: usize = NAMES.len();
        const _: () = assert!(core::mem::size_of::<Entries>() == COUNT * core::mem::size_of::<*const c_void>());

        impl Entries {
            /// # Safety
            /// `get` returns, for a name, that function of the current context or null.
            unsafe fn load(get: &mut dyn FnMut(&CStr) -> *const c_void) -> Result<Entries, &'static str> {
                let mut ptrs = [core::ptr::null::<c_void>(); COUNT];
                for (p, name) in ptrs.iter_mut().zip(NAMES) {
                    let Ok(c) = CStr::from_bytes_with_nul(name.as_bytes()) else { return Err("a GL name") };
                    *p = get(c);
                    if p.is_null() {
                        return Err(name.trim_end_matches('\0'));
                    }
                }
                // SAFETY: Entries is repr(C) with one pointer-sized field per name, in the
                // names' order (asserted above); each pointer is non-null and is the named
                // function, whose signature is the one declared (gl.h / glext.h).
                Ok(unsafe { core::mem::transmute::<[*const c_void; COUNT], Entries>(ptrs) })
            }
        }
    };
}

entries! {
    // OpenGL 1.1
    BindTexture: fn(GLenum, GLuint);
    Clear: fn(u32);
    ClearColor: fn(f32, f32, f32, f32);
    ClearStencil: fn(GLint);
    ColorMask: fn(u8, u8, u8, u8);
    CopyTexImage2D: fn(GLenum, GLint, GLenum, GLint, GLint, GLsizei, GLsizei, GLint);
    CopyTexSubImage2D: fn(GLenum, GLint, GLint, GLint, GLint, GLint, GLsizei, GLsizei);
    DeleteTextures: fn(GLsizei, *const GLuint);
    Disable: fn(GLenum);
    DrawArrays: fn(GLenum, GLint, GLsizei);
    DrawElements: fn(GLenum, GLsizei, GLenum, *const c_void);
    Enable: fn(GLenum);
    GenTextures: fn(GLsizei, *mut GLuint);
    GetIntegerv: fn(GLenum, *mut GLint);
    GetString: fn(GLenum) -> *const u8;
    IsEnabled: fn(GLenum) -> u8;
    PixelStorei: fn(GLenum, GLint);
    ReadPixels: fn(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *mut c_void);
    Scissor: fn(GLint, GLint, GLsizei, GLsizei);
    StencilFunc: fn(GLenum, GLint, GLuint);
    StencilMask: fn(GLuint);
    StencilOp: fn(GLenum, GLenum, GLenum);
    TexImage2D: fn(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, *const c_void);
    TexParameteri: fn(GLenum, GLenum, GLint);
    TexSubImage2D: fn(GLenum, GLint, GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *const c_void);
    Viewport: fn(GLint, GLint, GLsizei, GLsizei);
    // past 1.1
    ActiveTexture: fn(GLenum);
    AttachShader: fn(GLuint, GLuint);
    BindBuffer: fn(GLenum, GLuint);
    BindFramebuffer: fn(GLenum, GLuint);
    BindRenderbuffer: fn(GLenum, GLuint);
    BindSampler: fn(GLuint, GLuint);
    BindVertexArray: fn(GLuint);
    BlendEquation: fn(GLenum);
    BlendEquationSeparate: fn(GLenum, GLenum);
    BlendFuncSeparate: fn(GLenum, GLenum, GLenum, GLenum);
    BufferData: fn(GLenum, isize, *const c_void, GLenum);
    BufferSubData: fn(GLenum, isize, isize, *const c_void);
    CheckFramebufferStatus: fn(GLenum) -> GLenum;
    CompileShader: fn(GLuint);
    CreateProgram: fn() -> GLuint;
    CreateShader: fn(GLenum) -> GLuint;
    DeleteBuffers: fn(GLsizei, *const GLuint);
    DeleteFramebuffers: fn(GLsizei, *const GLuint);
    DeleteProgram: fn(GLuint);
    DeleteRenderbuffers: fn(GLsizei, *const GLuint);
    DeleteSamplers: fn(GLsizei, *const GLuint);
    DeleteShader: fn(GLuint);
    DeleteVertexArrays: fn(GLsizei, *const GLuint);
    DisableVertexAttribArray: fn(GLuint);
    EnableVertexAttribArray: fn(GLuint);
    FramebufferRenderbuffer: fn(GLenum, GLenum, GLenum, GLuint);
    FramebufferTexture2D: fn(GLenum, GLenum, GLenum, GLuint, GLint);
    GenBuffers: fn(GLsizei, *mut GLuint);
    GenFramebuffers: fn(GLsizei, *mut GLuint);
    GenRenderbuffers: fn(GLsizei, *mut GLuint);
    GenSamplers: fn(GLsizei, *mut GLuint);
    GenVertexArrays: fn(GLsizei, *mut GLuint);
    GenerateMipmap: fn(GLenum);
    GetFramebufferAttachmentParameteriv: fn(GLenum, GLenum, GLenum, *mut GLint);
    GetProgramInfoLog: fn(GLuint, GLsizei, *mut GLsizei, *mut c_char);
    GetProgramiv: fn(GLuint, GLenum, *mut GLint);
    GetShaderInfoLog: fn(GLuint, GLsizei, *mut GLsizei, *mut c_char);
    GetShaderiv: fn(GLuint, GLenum, *mut GLint);
    GetUniformLocation: fn(GLuint, *const c_char) -> GLint;
    LinkProgram: fn(GLuint);
    RenderbufferStorage: fn(GLenum, GLenum, GLsizei, GLsizei);
    SamplerParameteri: fn(GLuint, GLenum, GLint);
    ShaderSource: fn(GLuint, GLsizei, *const *const c_char, *const GLint);
    StencilFuncSeparate: fn(GLenum, GLenum, GLint, GLuint);
    StencilMaskSeparate: fn(GLenum, GLuint);
    StencilOpSeparate: fn(GLenum, GLenum, GLenum, GLenum);
    Uniform1f: fn(GLint, f32);
    Uniform1i: fn(GLint, GLint);
    Uniform2f: fn(GLint, f32, f32);
    Uniform4f: fn(GLint, f32, f32, f32, f32);
    Uniform4fv: fn(GLint, GLsizei, *const f32);
    UniformMatrix4fv: fn(GLint, GLsizei, u8, *const f32);
    UseProgram: fn(GLuint);
    VertexAttrib4f: fn(GLuint, f32, f32, f32, f32);
    VertexAttribPointer: fn(GLuint, GLint, GLenum, u8, GLsizei, *const c_void);
}

/// The GL of the context that was current when it was loaded.
pub struct Gl {
    e: Entries,
    /// the context is OpenGL ES, whatever the build
    gles: bool,
}

/// Bytes a pixel in the formats rdil uploads and reads (all UNSIGNED_BYTE).
fn bytes_per_pixel(format: GLenum) -> usize {
    match format {
        RED => 1,
        RGB => 3,
        _ => 4,
    }
}

// SAFETY, for every wrapper below: the entry points are the current context's (the
// promise `load` was given); arguments that are plain numbers cannot break memory -- GL
// answers a wrong one with an error -- and every pointer comes from a slice at least as
// long as the call reads or writes (checked where it is not plain from the types).
impl Gl {
    /// Fetches every entry point through `get`.
    ///
    /// # Safety
    /// A GL 3.3 or GL ES 3 context is current on this thread and stays so for as long as
    /// this `Gl` is used; `get` returns that context's function for a name, or null.
    pub unsafe fn load(get: &mut dyn FnMut(&CStr) -> *const c_void) -> Result<Gl, &'static str> {
        // SAFETY: the caller's promise, passed on.
        let e = unsafe { Entries::load(get)? };
        // SAFETY: GetString answers a NUL-terminated string of the context's, or null.
        let gles = unsafe {
            let v = (e.GetString)(VERSION);
            !v.is_null() && CStr::from_ptr(v as *const c_char).to_bytes().starts_with(b"OpenGL ES")
        };
        Ok(Gl { e, gles })
    }

    /// Whether the context is OpenGL ES (the shaders' `#version 300 es`).
    pub fn gles(&self) -> bool {
        self.gles
    }

    pub fn active_texture(&self, unit: GLenum) {
        unsafe { (self.e.ActiveTexture)(unit) }
    }
    pub fn attach_shader(&self, program: GLuint, shader: GLuint) {
        unsafe { (self.e.AttachShader)(program, shader) }
    }
    pub fn bind_buffer(&self, target: GLenum, buffer: GLuint) {
        unsafe { (self.e.BindBuffer)(target, buffer) }
    }
    pub fn bind_framebuffer(&self, target: GLenum, fbo: GLuint) {
        unsafe { (self.e.BindFramebuffer)(target, fbo) }
    }
    pub fn bind_renderbuffer(&self, target: GLenum, rb: GLuint) {
        unsafe { (self.e.BindRenderbuffer)(target, rb) }
    }
    pub fn bind_sampler(&self, unit: GLuint, sampler: GLuint) {
        unsafe { (self.e.BindSampler)(unit, sampler) }
    }
    pub fn bind_texture(&self, target: GLenum, tex: GLuint) {
        unsafe { (self.e.BindTexture)(target, tex) }
    }
    pub fn bind_vertex_array(&self, vao: GLuint) {
        unsafe { (self.e.BindVertexArray)(vao) }
    }
    pub fn blend_equation(&self, mode: GLenum) {
        unsafe { (self.e.BlendEquation)(mode) }
    }
    pub fn blend_equation_separate(&self, rgb: GLenum, alpha: GLenum) {
        unsafe { (self.e.BlendEquationSeparate)(rgb, alpha) }
    }
    pub fn blend_func_separate(&self, src_rgb: GLenum, dst_rgb: GLenum, src_a: GLenum, dst_a: GLenum) {
        unsafe { (self.e.BlendFuncSeparate)(src_rgb, dst_rgb, src_a, dst_a) }
    }
    /// The whole of `data` as the bound buffer's contents.
    pub fn buffer_data(&self, target: GLenum, data: &[u8], usage: GLenum) {
        unsafe { (self.e.BufferData)(target, data.len() as isize, data.as_ptr() as *const c_void, usage) }
    }
    /// The bound buffer given a store of `bytes`, its contents undefined: a new store each
    /// time, so a buffer the GPU is still reading is not waited for.
    pub fn buffer_orphan(&self, target: GLenum, bytes: usize, usage: GLenum) {
        unsafe { (self.e.BufferData)(target, bytes as isize, std::ptr::null(), usage) }
    }
    /// `data` written at the start of the bound buffer's store, which holds at least that much.
    pub fn buffer_sub_data(&self, target: GLenum, data: &[u8]) {
        unsafe { (self.e.BufferSubData)(target, 0, data.len() as isize, data.as_ptr() as *const c_void) }
    }
    pub fn check_framebuffer_status(&self, target: GLenum) -> GLenum {
        unsafe { (self.e.CheckFramebufferStatus)(target) }
    }
    pub fn clear(&self, mask: u32) {
        unsafe { (self.e.Clear)(mask) }
    }
    pub fn clear_color(&self, r: f32, g: f32, b: f32, a: f32) {
        unsafe { (self.e.ClearColor)(r, g, b, a) }
    }
    pub fn clear_stencil(&self, s: GLint) {
        unsafe { (self.e.ClearStencil)(s) }
    }
    pub fn color_mask(&self, r: bool, g: bool, b: bool, a: bool) {
        unsafe { (self.e.ColorMask)(r as u8, g as u8, b as u8, a as u8) }
    }
    pub fn compile_shader(&self, shader: GLuint) {
        unsafe { (self.e.CompileShader)(shader) }
    }
    pub fn copy_tex_image_2d(&self, target: GLenum, level: GLint, internal: GLenum, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        unsafe { (self.e.CopyTexImage2D)(target, level, internal, x, y, w, h, 0) }
    }
    pub fn copy_tex_sub_image_2d(&self, target: GLenum, level: GLint, xoff: GLint, yoff: GLint, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        unsafe { (self.e.CopyTexSubImage2D)(target, level, xoff, yoff, x, y, w, h) }
    }
    pub fn create_program(&self) -> GLuint {
        unsafe { (self.e.CreateProgram)() }
    }
    pub fn create_shader(&self, kind: GLenum) -> GLuint {
        unsafe { (self.e.CreateShader)(kind) }
    }
    pub fn delete_buffer(&self, b: GLuint) {
        unsafe { (self.e.DeleteBuffers)(1, &b) }
    }
    pub fn delete_framebuffer(&self, f: GLuint) {
        unsafe { (self.e.DeleteFramebuffers)(1, &f) }
    }
    pub fn delete_program(&self, p: GLuint) {
        unsafe { (self.e.DeleteProgram)(p) }
    }
    pub fn delete_renderbuffer(&self, r: GLuint) {
        unsafe { (self.e.DeleteRenderbuffers)(1, &r) }
    }
    pub fn delete_sampler(&self, s: GLuint) {
        unsafe { (self.e.DeleteSamplers)(1, &s) }
    }
    pub fn delete_shader(&self, s: GLuint) {
        unsafe { (self.e.DeleteShader)(s) }
    }
    pub fn delete_texture(&self, t: GLuint) {
        unsafe { (self.e.DeleteTextures)(1, &t) }
    }
    pub fn delete_vertex_array(&self, v: GLuint) {
        unsafe { (self.e.DeleteVertexArrays)(1, &v) }
    }
    pub fn disable(&self, cap: GLenum) {
        unsafe { (self.e.Disable)(cap) }
    }
    pub fn disable_vertex_attrib_array(&self, i: GLuint) {
        unsafe { (self.e.DisableVertexAttribArray)(i) }
    }
    pub fn draw_arrays(&self, mode: GLenum, first: GLint, count: GLsizei) {
        unsafe { (self.e.DrawArrays)(mode, first, count) }
    }
    /// `count` 32-bit indices of the bound element buffer, from byte `offset` of it.
    pub fn draw_elements_u32(&self, mode: GLenum, count: GLsizei, offset: usize) {
        unsafe { (self.e.DrawElements)(mode, count, UNSIGNED_INT, offset as *const c_void) }
    }
    pub fn enable(&self, cap: GLenum) {
        unsafe { (self.e.Enable)(cap) }
    }
    pub fn enable_vertex_attrib_array(&self, i: GLuint) {
        unsafe { (self.e.EnableVertexAttribArray)(i) }
    }
    pub fn framebuffer_renderbuffer(&self, target: GLenum, attachment: GLenum, rb_target: GLenum, rb: GLuint) {
        unsafe { (self.e.FramebufferRenderbuffer)(target, attachment, rb_target, rb) }
    }
    pub fn framebuffer_texture_2d(&self, target: GLenum, attachment: GLenum, tex_target: GLenum, tex: GLuint, level: GLint) {
        unsafe { (self.e.FramebufferTexture2D)(target, attachment, tex_target, tex, level) }
    }
    pub fn gen_buffer(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenBuffers)(1, &mut v) };
        v
    }
    pub fn gen_framebuffer(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenFramebuffers)(1, &mut v) };
        v
    }
    pub fn gen_renderbuffer(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenRenderbuffers)(1, &mut v) };
        v
    }
    pub fn gen_sampler(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenSamplers)(1, &mut v) };
        v
    }
    pub fn gen_texture(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenTextures)(1, &mut v) };
        v
    }
    pub fn gen_vertex_array(&self) -> GLuint {
        let mut v = 0;
        unsafe { (self.e.GenVertexArrays)(1, &mut v) };
        v
    }
    pub fn generate_mipmap(&self, target: GLenum) {
        unsafe { (self.e.GenerateMipmap)(target) }
    }
    /// A state value of one number.
    pub fn get_integer(&self, pname: GLenum) -> GLint {
        self.get_integer4(pname)[0]
    }
    /// A state value of up to four numbers (a viewport, a scissor box, the colour mask).
    pub fn get_integer4(&self, pname: GLenum) -> [GLint; 4] {
        // sixteen, so a name with more values than four (none rdil asks) cannot overrun
        let mut v = [0; 16];
        unsafe { (self.e.GetIntegerv)(pname, v.as_mut_ptr()) };
        [v[0], v[1], v[2], v[3]]
    }
    pub fn get_framebuffer_attachment_parameter(&self, target: GLenum, attachment: GLenum, pname: GLenum) -> GLint {
        let mut v = [0; 4];
        unsafe { (self.e.GetFramebufferAttachmentParameteriv)(target, attachment, pname, v.as_mut_ptr()) };
        v[0]
    }
    pub fn get_program(&self, p: GLuint, pname: GLenum) -> GLint {
        let mut v = [0; 4];
        unsafe { (self.e.GetProgramiv)(p, pname, v.as_mut_ptr()) };
        v[0]
    }
    pub fn get_program_info_log(&self, p: GLuint) -> String {
        let mut log = [0u8; 1024];
        unsafe { (self.e.GetProgramInfoLog)(p, log.len() as GLsizei - 1, core::ptr::null_mut(), log.as_mut_ptr() as *mut c_char) };
        let n = log.iter().position(|&c| c == 0).unwrap_or(log.len());
        String::from_utf8_lossy(&log[..n]).into_owned()
    }
    pub fn get_shader(&self, s: GLuint, pname: GLenum) -> GLint {
        let mut v = [0; 4];
        unsafe { (self.e.GetShaderiv)(s, pname, v.as_mut_ptr()) };
        v[0]
    }
    pub fn get_shader_info_log(&self, s: GLuint) -> String {
        let mut log = [0u8; 1024];
        unsafe { (self.e.GetShaderInfoLog)(s, log.len() as GLsizei - 1, core::ptr::null_mut(), log.as_mut_ptr() as *mut c_char) };
        let n = log.iter().position(|&c| c == 0).unwrap_or(log.len());
        String::from_utf8_lossy(&log[..n]).into_owned()
    }
    pub fn get_uniform_location(&self, p: GLuint, name: &CStr) -> GLint {
        unsafe { (self.e.GetUniformLocation)(p, name.as_ptr()) }
    }
    pub fn is_enabled(&self, cap: GLenum) -> bool {
        unsafe { (self.e.IsEnabled)(cap) != 0 }
    }
    pub fn link_program(&self, p: GLuint) {
        unsafe { (self.e.LinkProgram)(p) }
    }
    pub fn pixel_store(&self, pname: GLenum, v: GLint) {
        unsafe { (self.e.PixelStorei)(pname, v) }
    }
    /// A `w` x `h` rectangle of the framebuffer into `out`, as tightly packed
    /// UNSIGNED_BYTE pixels of `format` (the pack alignment has to be 1). False, with
    /// nothing read, when `out` is too short.
    pub fn read_pixels(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei, format: GLenum, out: &mut [u8]) -> bool {
        if w <= 0 || h <= 0 || out.len() < w as usize * h as usize * bytes_per_pixel(format) || self.get_integer(PACK_ALIGNMENT) != 1 {
            return false;
        }
        unsafe { (self.e.ReadPixels)(x, y, w, h, format, UNSIGNED_BYTE, out.as_mut_ptr() as *mut c_void) };
        true
    }
    pub fn renderbuffer_storage(&self, target: GLenum, format: GLenum, w: GLsizei, h: GLsizei) {
        unsafe { (self.e.RenderbufferStorage)(target, format, w, h) }
    }
    pub fn sampler_parameter(&self, s: GLuint, pname: GLenum, v: GLenum) {
        unsafe { (self.e.SamplerParameteri)(s, pname, v as GLint) }
    }
    pub fn scissor(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        unsafe { (self.e.Scissor)(x, y, w, h) }
    }
    /// A shader's source: the parts one after another.
    pub fn shader_source(&self, s: GLuint, parts: &[&str]) {
        let ptrs: Vec<*const c_char> = parts.iter().map(|p| p.as_ptr() as *const c_char).collect();
        let lens: Vec<GLint> = parts.iter().map(|p| p.len() as GLint).collect();
        unsafe { (self.e.ShaderSource)(s, parts.len() as GLsizei, ptrs.as_ptr(), lens.as_ptr()) }
    }
    pub fn stencil_func(&self, func: GLenum, r: GLint, mask: GLuint) {
        unsafe { (self.e.StencilFunc)(func, r, mask) }
    }
    pub fn stencil_func_separate(&self, face: GLenum, func: GLenum, r: GLint, mask: GLuint) {
        unsafe { (self.e.StencilFuncSeparate)(face, func, r, mask) }
    }
    pub fn stencil_mask(&self, mask: GLuint) {
        unsafe { (self.e.StencilMask)(mask) }
    }
    pub fn stencil_mask_separate(&self, face: GLenum, mask: GLuint) {
        unsafe { (self.e.StencilMaskSeparate)(face, mask) }
    }
    pub fn stencil_op(&self, fail: GLenum, zfail: GLenum, zpass: GLenum) {
        unsafe { (self.e.StencilOp)(fail, zfail, zpass) }
    }
    pub fn stencil_op_separate(&self, face: GLenum, fail: GLenum, zfail: GLenum, zpass: GLenum) {
        unsafe { (self.e.StencilOpSeparate)(face, fail, zfail, zpass) }
    }
    /// A `w` x `h` texture image of UNSIGNED_BYTE pixels of `format`, tightly packed (the
    /// unpack alignment has to be 1, the row length 0), or with no pixels yet. False,
    /// with nothing made, when `pixels` is too short.
    pub fn tex_image_2d(&self, target: GLenum, level: GLint, internal: GLenum, w: GLsizei, h: GLsizei, format: GLenum, pixels: Option<&[u8]>) -> bool {
        let ptr = match pixels {
            None => core::ptr::null(),
            Some(p) => {
                if w < 0 || h < 0 || p.len() < w as usize * h as usize * bytes_per_pixel(format) || self.get_integer(UNPACK_ALIGNMENT) != 1 || self.get_integer(UNPACK_ROW_LENGTH) != 0 {
                    return false;
                }
                p.as_ptr() as *const c_void
            }
        };
        unsafe { (self.e.TexImage2D)(target, level, internal as GLint, w, h, 0, format, UNSIGNED_BYTE, ptr) };
        true
    }
    pub fn tex_parameter(&self, target: GLenum, pname: GLenum, v: GLenum) {
        unsafe { (self.e.TexParameteri)(target, pname, v as GLint) }
    }
    /// Part of a texture replaced, under the same rules as [`Gl::tex_image_2d`].
    pub fn tex_sub_image_2d(&self, target: GLenum, level: GLint, x: GLint, y: GLint, w: GLsizei, h: GLsizei, format: GLenum, pixels: &[u8]) -> bool {
        if w < 0 || h < 0 || pixels.len() < w as usize * h as usize * bytes_per_pixel(format) || self.get_integer(UNPACK_ALIGNMENT) != 1 || self.get_integer(UNPACK_ROW_LENGTH) != 0 {
            return false;
        }
        unsafe { (self.e.TexSubImage2D)(target, level, x, y, w, h, format, UNSIGNED_BYTE, pixels.as_ptr() as *const c_void) };
        true
    }
    pub fn uniform_1f(&self, loc: GLint, v: f32) {
        unsafe { (self.e.Uniform1f)(loc, v) }
    }
    pub fn uniform_1i(&self, loc: GLint, v: GLint) {
        unsafe { (self.e.Uniform1i)(loc, v) }
    }
    pub fn uniform_2f(&self, loc: GLint, x: f32, y: f32) {
        unsafe { (self.e.Uniform2f)(loc, x, y) }
    }
    pub fn uniform_4f(&self, loc: GLint, x: f32, y: f32, z: f32, w: f32) {
        unsafe { (self.e.Uniform4f)(loc, x, y, z, w) }
    }
    /// Four-number vectors: `v.len() / 4` of them.
    pub fn uniform_4fv(&self, loc: GLint, v: &[f32]) {
        unsafe { (self.e.Uniform4fv)(loc, (v.len() / 4) as GLsizei, v.as_ptr()) }
    }
    pub fn uniform_matrix_4fv(&self, loc: GLint, m: &[f32; 16]) {
        unsafe { (self.e.UniformMatrix4fv)(loc, 1, 0, m.as_ptr()) }
    }
    pub fn use_program(&self, p: GLuint) {
        unsafe { (self.e.UseProgram)(p) }
    }
    pub fn vertex_attrib_4f(&self, i: GLuint, x: f32, y: f32, z: f32, w: f32) {
        unsafe { (self.e.VertexAttrib4f)(i, x, y, z, w) }
    }
    /// An attribute read from the bound array buffer: `size` components of `ty`, `stride`
    /// bytes apart, from byte `offset` of the buffer.
    pub fn vertex_attrib_pointer(&self, i: GLuint, size: GLint, ty: GLenum, normalized: bool, stride: GLsizei, offset: usize) {
        unsafe { (self.e.VertexAttribPointer)(i, size, ty, normalized as u8, stride, offset as *const c_void) }
    }
    pub fn viewport(&self, x: GLint, y: GLint, w: GLsizei, h: GLsizei) {
        unsafe { (self.e.Viewport)(x, y, w, h) }
    }
}
