//! The GLSL subset's options, types and tree (dil_glsl_subset.h 120..392). Where dilc's tree
//! points (a Var*, a Func*), this one holds an index into the Shader: `VarId` into
//! `Shader::vars`, `FuncId` into `Shader::funcs`.

use super::EffectIface;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// DIL's own built-in shaders: also `uniform`, `in`, `out`, `layout`, sampler2D, mat4 and
    /// gl_Position.
    pub builtin: bool,
    /// A ShaderEffect's vertex stage: gl_Position may be written.
    pub vertex: bool,
    /// A ShaderEffect's own uniforms and samplers, laid out.
    pub iface: Option<&'a EffectIface>,
    /// The text is a rewrite dilc made of the shader (dil_hlsl's lower_do_while()): a
    /// variable called dil_... in it is dilc's own.
    pub own_names: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Base {
    #[default]
    Void,
    Bool,
    Int,
    UInt,
    Float,
    Sampler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Type {
    pub base: Base,
    /// vector size 1..4 (1 is a scalar)
    pub n: i32,
    /// a 4x4 float matrix (builtin mode only); n is 4
    pub mat4: bool,
}

impl Default for Type {
    fn default() -> Self {
        Type { base: Base::Void, n: 1, mat4: false }
    }
}

impl Type {
    pub const fn new(base: Base, n: i32) -> Type {
        Type { base, n, mat4: false }
    }
    pub fn is_void(&self) -> bool {
        self.base == Base::Void
    }
    pub fn is_scalar(&self) -> bool {
        self.base != Base::Void && self.base != Base::Sampler && self.n == 1 && !self.mat4
    }
    pub fn is_vector(&self) -> bool {
        self.n > 1 && !self.mat4
    }
    pub fn is_numeric(&self) -> bool {
        matches!(self.base, Base::Int | Base::UInt | Base::Float)
    }
    pub fn with_base(&self, b: Base) -> Type {
        Type { base: b, ..*self }
    }
    pub fn with_n(&self, k: i32) -> Type {
        Type { n: k, ..*self }
    }
    /// "vec3", "ivec2", "float", ...
    pub fn name(&self) -> String {
        if self.mat4 {
            return "mat4".into();
        }
        let (pre, sc) = match self.base {
            Base::Void => return "void".into(),
            Base::Sampler => return "sampler2D".into(),
            Base::Bool => ("b", "bool"),
            Base::Int => ("i", "int"),
            Base::UInt => ("u", "uint"),
            Base::Float => ("", "float"),
        };
        if self.n == 1 { sc.into() } else { format!("{pre}vec{}", self.n) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Storage {
    /// a local variable (or a function's `in` parameter, copied to one)
    #[default]
    Local,
    /// a module-scope variable the shader declared (Private)
    Global,
    /// a function parameter
    Param,
    /// `in` (location), or dil_TexCoord0
    Input,
    /// `out` (location), fColor, gl_Position
    Output,
    /// a loose `uniform` (builtin mode): a member of the uniform block
    Uniform,
    /// `source`, or a `uniform sampler2D`
    Sampler,
    /// u0..u7 of a ShaderEffect (a float in the uniform block)
    EffectU,
    /// dil_Opacity
    EffectOpacity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParamDir {
    #[default]
    In,
    Out,
    InOut,
}

pub type VarId = usize;
pub type FuncId = usize;

#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub ty: Type,
    pub storage: Storage,
    pub is_const: bool,
    pub line: i32,
    /// Input / Output
    pub location: i32,
    /// Sampler
    pub binding: i32,
    /// EffectU: its first float in the block, 0..15 (n of them)
    pub index: i32,
    /// Output: gl_Position
    pub position: bool,
    /// Param
    pub dir: ParamDir,
    /// Local / Global
    pub init: Option<Box<Expr>>,
    /// emitter: the OpVariable (or OpFunctionParameter)
    pub id: u32,
    /// Uniform: the member's index in the block
    pub member: i32,
}

impl Default for Var {
    fn default() -> Self {
        Var {
            name: String::new(),
            ty: Type::default(),
            storage: Storage::Local,
            is_const: false,
            line: 0,
            location: -1,
            binding: -1,
            index: 0,
            position: false,
            dir: ParamDir::In,
            init: None,
            id: 0,
            member: -1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ek {
    /// value in `u`/`f`, type float/int/uint/bool
    #[default]
    Lit,
    /// `var`
    Var,
    /// op = "-", "!", "~", "+"; args[0]
    Unary,
    /// op; args[0], args[1] of one type (or both float vec for mat4 * vec4)
    Binary,
    /// op = "&&" or "||"; bool operands
    Logic,
    /// op = "=" or the compound's operator without '='; args[0] lvalue, args[1]
    Assign,
    /// args[0] ? args[1] : args[2]
    Cond,
    /// `fn`, args matched to its parameters
    Call,
    /// type(args...)
    Ctor,
    /// `name`, args already converted to the types the instruction wants
    Builtin,
    /// args[0].comps
    Swizzle,
    /// args[0][args[1]] on a vector
    Index,
    /// texture(sampler var, coord): `var`, args[0]
    Texture,
    /// op = "++" or "--", `prefix`; args[0] lvalue
    IncDec,
    /// args[0], args[1]
    Comma,
    /// args[0] converted to `type` (scalar or vector of the same size)
    Convert,
    /// scalar args[0] widened to a vector of `type`
    Splat,
}

#[derive(Clone, Debug, Default)]
pub struct Expr {
    pub kind: Ek,
    pub ty: Type,
    pub line: i32,
    pub op: String,
    /// Builtin
    pub name: String,
    /// Lit (float)
    pub f: f64,
    /// Lit (int, uint), bool as 0/1
    pub i: i64,
    pub var: Option<VarId>,
    pub func: Option<FuncId>,
    pub prefix: bool,
    pub comps: Vec<i32>,
    pub args: Vec<Expr>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sk {
    Block,
    Decl,
    Expr,
    If,
    For,
    While,
    DoWhile,
    Return,
    Break,
    Continue,
    Discard,
    #[default]
    Empty,
}

#[derive(Clone, Debug, Default)]
pub struct Stmt {
    pub kind: Sk,
    pub line: i32,
    /// Block; For: [init] when present
    pub body: Vec<Stmt>,
    /// Decl: each with its initialiser in var.init
    pub vars: Vec<VarId>,
    /// Expr, Return (may be None), If / While / DoWhile / For condition
    pub expr: Option<Box<Expr>>,
    /// For
    pub step: Option<Box<Expr>>,
    /// If; the body of a loop is then_s
    pub then_s: Option<Box<Stmt>>,
    pub else_s: Option<Box<Stmt>>,
    /// For
    pub init: Option<Box<Stmt>>,
}

#[derive(Clone, Debug, Default)]
pub struct Func {
    pub name: String,
    pub ret: Type,
    pub line: i32,
    pub params: Vec<VarId>,
    pub defined: bool,
    pub body: Option<Box<Stmt>>,
    /// every Local declared in the body, in order
    pub locals: Vec<VarId>,
    /// the byte offset of the body's closing `}`
    pub body_end: usize,
    /// emitter
    pub id: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Shader {
    /// storage for every Var (stable indices)
    pub vars: Vec<Var>,
    /// declaration order: interface, uniforms, Private
    pub globals: Vec<VarId>,
    pub funcs: Vec<Func>,
    pub main: Option<FuncId>,
    pub builtin: bool,
    pub vertex: bool,
}

/// A whole-vector `==` / `!=`: GLSL folds the lanes into ONE bool, HLSL's operator compares
/// per component, so the token rewrite wraps it in all() / any() (dilc review pass 2,
/// 2026-10-18). [begin, end) is the byte range of `a == b` in the source text.
#[derive(Clone, Copy, Debug, Default)]
pub struct VecCompare {
    pub begin: usize,
    pub end: usize,
    /// `==`; false is `!=`
    pub eq: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FactKind {
    /// the name of a call to, or a declaration of, `fn`
    #[default]
    UserFn,
    /// the name of a call to the built-in `name`
    Builtin,
    /// an int literal whose 32-bit value is `value`
    IntLit,
    /// an unsigned `/` or `%` between two operands a TokenWrap puts the call around
    UDivComma,
    /// `/=` and `%=`: `name` the function and `value` the byte where the left side starts
    UDivAssign,
}

/// What the token rewrite into HLSL needs to know about one token that only the tree can
/// tell (dilc review 2026-10-19). `pos` is the token's first byte.
#[derive(Clone, Debug, Default)]
pub struct TokenFact {
    pub pos: usize,
    pub kind: FactKind,
    pub func: Option<FuncId>,
    pub name: String,
    /// Builtin: the first argument's type, as converted
    pub arg: Type,
    pub value: i64,
}

/// Text the HLSL rewrite puts around a source range [begin, end).
#[derive(Clone, Debug, Default)]
pub struct TokenWrap {
    pub begin: usize,
    pub end: usize,
    pub open: String,
    pub close: String,
}

/// A do-while that a `break` or a `return` can leave, as byte offsets into the source text.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoLoopRange {
    pub do_pos: usize,
    pub while_pos: usize,
    pub cond_begin: usize,
    pub cond_end: usize,
    pub semi_pos: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ParseResult {
    pub ok: bool,
    /// "line N: ..." when !ok
    pub error: String,
    pub shader: Shader,
    /// every vector == / != in the text
    pub vec_compares: Vec<VecCompare>,
    /// for the HLSL writer
    pub facts: Vec<TokenFact>,
    pub wraps: Vec<TokenWrap>,
    pub do_loops: Vec<DoLoopRange>,
}
