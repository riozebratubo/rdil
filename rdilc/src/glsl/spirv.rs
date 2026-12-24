//! SPIR-V from the checked GLSL front end (dil_spirv.cpp). Nothing here knows GLSL's typing
//! rules: the front end wrote every conversion and widening into the tree, so each node maps
//! to a few instructions.
//!
//! The shape of the output:
//!   * every local variable is an OpVariable in the function's first block;
//!   * `in` parameters are copied into such a variable on entry; `out` and `inout` ones are
//!     pointers, and the caller copies in and out through a temporary;
//!   * globals are Private variables, initialised by the entry point before it calls the
//!     shader's main(); that wrapper also zeroes the outputs;
//!   * structured control flow: every if gets an OpSelectionMerge, every loop an OpLoopMerge
//!     with its continue block; code after a break / continue / return / discard goes into a
//!     fresh (unreachable) block.
//!
//! dilc keeps the ids on the tree's Var and Func (`id`, `member`); here they are side tables
//! of the generator, so the tree stays borrowed.

use super::EffectIface;
use super::ast::*;
use super::parser_stmts::parse;
use std::collections::HashMap;

type Words = Vec<u32>;
type R<T> = Result<T, String>;

/// A member of a built-in's uniform block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpirvUniform {
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

/// A translated module.
#[derive(Clone, Debug, Default)]
pub struct SpirvOut {
    pub words: Vec<u32>,
    /// builtin_to_spirv(): the block's members
    pub uniforms: Vec<SpirvUniform>,
    /// ...and the block's size in bytes
    pub uniform_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpirvStage {
    Vertex,
    Fragment,
}

// Opcodes used (SPIR-V 1.0).
const OP_NAME: u16 = 5;
const OP_EXT_INST_IMPORT: u16 = 11;
const OP_EXT_INST: u16 = 12;
const OP_MEMORY_MODEL: u16 = 14;
const OP_ENTRY_POINT: u16 = 15;
const OP_EXECUTION_MODE: u16 = 16;
const OP_CAPABILITY: u16 = 17;
const OP_TYPE_VOID: u16 = 19;
const OP_TYPE_BOOL: u16 = 20;
const OP_TYPE_INT: u16 = 21;
const OP_TYPE_FLOAT: u16 = 22;
const OP_TYPE_VECTOR: u16 = 23;
const OP_TYPE_MATRIX: u16 = 24;
const OP_TYPE_IMAGE: u16 = 25;
const OP_TYPE_SAMPLED_IMAGE: u16 = 27;
const OP_TYPE_ARRAY: u16 = 28;
const OP_TYPE_STRUCT: u16 = 30;
const OP_TYPE_POINTER: u16 = 32;
const OP_TYPE_FUNCTION: u16 = 33;
const OP_CONSTANT_TRUE: u16 = 41;
const OP_CONSTANT_FALSE: u16 = 42;
const OP_CONSTANT: u16 = 43;
const OP_CONSTANT_COMPOSITE: u16 = 44;
const OP_CONSTANT_NULL: u16 = 46;
const OP_FUNCTION: u16 = 54;
const OP_FUNCTION_PARAMETER: u16 = 55;
const OP_FUNCTION_END: u16 = 56;
const OP_FUNCTION_CALL: u16 = 57;
const OP_VARIABLE: u16 = 59;
const OP_LOAD: u16 = 61;
const OP_STORE: u16 = 62;
const OP_ACCESS_CHAIN: u16 = 65;
const OP_DECORATE: u16 = 71;
const OP_MEMBER_DECORATE: u16 = 72;
const OP_VECTOR_EXTRACT_DYNAMIC: u16 = 77;
const OP_VECTOR_SHUFFLE: u16 = 79;
const OP_COMPOSITE_CONSTRUCT: u16 = 80;
const OP_COMPOSITE_EXTRACT: u16 = 81;
const OP_IMAGE_SAMPLE_IMPLICIT_LOD: u16 = 87;
const OP_IMAGE_SAMPLE_EXPLICIT_LOD: u16 = 88;
const OP_CONVERT_F_TO_U: u16 = 109;
const OP_CONVERT_F_TO_S: u16 = 110;
const OP_CONVERT_S_TO_F: u16 = 111;
const OP_CONVERT_U_TO_F: u16 = 112;
const OP_BITCAST: u16 = 124;
const OP_S_NEGATE: u16 = 126;
const OP_F_NEGATE: u16 = 127;
const OP_I_ADD: u16 = 128;
const OP_F_ADD: u16 = 129;
const OP_I_SUB: u16 = 130;
const OP_F_SUB: u16 = 131;
const OP_I_MUL: u16 = 132;
const OP_F_MUL: u16 = 133;
const OP_U_DIV: u16 = 134;
const OP_S_DIV: u16 = 135;
const OP_F_DIV: u16 = 136;
const OP_U_MOD: u16 = 137;
const OP_S_REM: u16 = 138;
const OP_MATRIX_TIMES_VECTOR: u16 = 145;
const OP_DOT: u16 = 148;
const OP_ANY: u16 = 154;
const OP_ALL: u16 = 155;
const OP_IS_NAN: u16 = 156;
const OP_IS_INF: u16 = 157;
const OP_LOGICAL_EQUAL: u16 = 164;
const OP_LOGICAL_NOT_EQUAL: u16 = 165;
const OP_LOGICAL_OR: u16 = 166;
const OP_LOGICAL_AND: u16 = 167;
const OP_LOGICAL_NOT: u16 = 168;
const OP_SELECT: u16 = 169;
const OP_I_EQUAL: u16 = 170;
const OP_I_NOT_EQUAL: u16 = 171;
const OP_U_GREATER_THAN: u16 = 172;
const OP_S_GREATER_THAN: u16 = 173;
const OP_U_GREATER_THAN_EQUAL: u16 = 174;
const OP_S_GREATER_THAN_EQUAL: u16 = 175;
const OP_U_LESS_THAN: u16 = 176;
const OP_S_LESS_THAN: u16 = 177;
const OP_U_LESS_THAN_EQUAL: u16 = 178;
const OP_S_LESS_THAN_EQUAL: u16 = 179;
const OP_F_ORD_EQUAL: u16 = 180;
const OP_F_UNORD_NOT_EQUAL: u16 = 183;
const OP_F_ORD_LESS_THAN: u16 = 184;
const OP_F_ORD_GREATER_THAN: u16 = 186;
const OP_F_ORD_LESS_THAN_EQUAL: u16 = 188;
const OP_F_ORD_GREATER_THAN_EQUAL: u16 = 190;
const OP_SHIFT_RIGHT_LOGICAL: u16 = 194;
const OP_SHIFT_RIGHT_ARITHMETIC: u16 = 195;
const OP_SHIFT_LEFT_LOGICAL: u16 = 196;
const OP_BITWISE_OR: u16 = 197;
const OP_BITWISE_XOR: u16 = 198;
const OP_BITWISE_AND: u16 = 199;
const OP_NOT: u16 = 200;
const OP_DPDX: u16 = 207;
const OP_DPDY: u16 = 208;
const OP_FWIDTH: u16 = 209;
const OP_PHI: u16 = 245;
const OP_LOOP_MERGE: u16 = 246;
const OP_SELECTION_MERGE: u16 = 247;
const OP_LABEL: u16 = 248;
const OP_BRANCH: u16 = 249;
const OP_BRANCH_CONDITIONAL: u16 = 250;
const OP_KILL: u16 = 252;
const OP_RETURN: u16 = 253;
const OP_RETURN_VALUE: u16 = 254;
const OP_UNREACHABLE: u16 = 255;

const CAP_SHADER: u32 = 1;
const SC_UNIFORM_CONSTANT: u32 = 0;
const SC_INPUT: u32 = 1;
const SC_UNIFORM: u32 = 2;
const SC_OUTPUT: u32 = 3;
const SC_PRIVATE: u32 = 6;
const SC_FUNCTION: u32 = 7;
const DEC_BLOCK: u32 = 2;
const DEC_COL_MAJOR: u32 = 5;
const DEC_ARRAY_STRIDE: u32 = 6;
const DEC_MATRIX_STRIDE: u32 = 7;
const DEC_BUILT_IN: u32 = 11;
const DEC_FLAT: u32 = 14;
const DEC_LOCATION: u32 = 30;
const DEC_BINDING: u32 = 33;
const DEC_DESCRIPTOR_SET: u32 = 34;
const DEC_OFFSET: u32 = 35;
const BUILT_IN_POSITION: u32 = 0;
const MODEL_VERTEX: u32 = 0;
const MODEL_FRAGMENT: u32 = 4;
const MODE_ORIGIN_UPPER_LEFT: u32 = 7;

// GLSL.std.450
const G_ROUND: u32 = 1;
const G_ROUND_EVEN: u32 = 2;
const G_TRUNC: u32 = 3;
const G_F_ABS: u32 = 4;
const G_S_ABS: u32 = 5;
const G_F_SIGN: u32 = 6;
const G_S_SIGN: u32 = 7;
const G_FLOOR: u32 = 8;
const G_CEIL: u32 = 9;
const G_FRACT: u32 = 10;
const G_RADIANS: u32 = 11;
const G_DEGREES: u32 = 12;
const G_SIN: u32 = 13;
const G_COS: u32 = 14;
const G_TAN: u32 = 15;
const G_ASIN: u32 = 16;
const G_ACOS: u32 = 17;
const G_ATAN: u32 = 18;
const G_SINH: u32 = 19;
const G_COSH: u32 = 20;
const G_TANH: u32 = 21;
const G_ASINH: u32 = 22;
const G_ACOSH: u32 = 23;
const G_ATANH: u32 = 24;
const G_ATAN2: u32 = 25;
const G_POW: u32 = 26;
const G_EXP: u32 = 27;
const G_LOG: u32 = 28;
const G_EXP2: u32 = 29;
const G_LOG2: u32 = 30;
const G_SQRT: u32 = 31;
const G_INVERSE_SQRT: u32 = 32;
const G_MODF: u32 = 35;
const G_F_MIN: u32 = 37;
const G_U_MIN: u32 = 38;
const G_S_MIN: u32 = 39;
const G_F_MAX: u32 = 40;
const G_U_MAX: u32 = 41;
const G_S_MAX: u32 = 42;
const G_F_CLAMP: u32 = 43;
const G_U_CLAMP: u32 = 44;
const G_S_CLAMP: u32 = 45;
const G_F_MIX: u32 = 46;
const G_STEP: u32 = 48;
const G_SMOOTH_STEP: u32 = 49;
const G_FMA: u32 = 50;
const G_LENGTH: u32 = 66;
const G_DISTANCE: u32 = 67;
const G_CROSS: u32 = 68;
const G_NORMALIZE: u32 = 69;
const G_FACE_FORWARD: u32 = 70;
const G_REFLECT: u32 = 71;
const G_REFRACT: u32 = 72;

fn put(w: &mut Words, op: u16, operands: &[u32]) {
    w.push(((operands.len() as u32 + 1) << 16) | op as u32);
    w.extend_from_slice(operands);
}

fn str_words(s: &str) -> Words {
    let b = s.as_bytes();
    let mut out = vec![0u32; (b.len() + 4) / 4];
    for (i, &c) in b.iter().enumerate() {
        out[i / 4] |= (c as u32) << ((i % 4) * 8);
    }
    out
}

fn bail<T>(line: i32, what: impl AsRef<str>) -> R<T> {
    Err(format!("line {line}: {}", what.as_ref()))
}

const fn ty_of(base: Base, n: i32) -> Type {
    Type { base, n, mat4: false }
}

// ---- the module under construction ----

#[derive(Default)]
struct Module {
    bound: u32,
    caps: Words,
    imports: Words,
    memmodel: Words,
    entries: Words,
    modes: Words,
    names: Words,
    annots: Words,
    globals: Words,
    funcs: Words,
    /// types and constants
    cache: HashMap<String, u32>,
}

impl Module {
    fn fresh(&mut self) -> u32 {
        let id = self.bound;
        self.bound += 1;
        id
    }

    /// The id cached under `key`, or a fresh one `make` declares in `globals`.
    fn cached(&mut self, key: String, make: impl FnOnce(&mut Words, u32)) -> u32 {
        if let Some(&id) = self.cache.get(&key) {
            return id;
        }
        let id = self.fresh();
        make(&mut self.globals, id);
        self.cache.insert(key, id);
        id
    }

    fn type_void(&mut self) -> u32 {
        self.cached("void".into(), |g, id| put(g, OP_TYPE_VOID, &[id]))
    }

    fn scalar_type(&mut self, b: Base) -> u32 {
        match b {
            Base::Bool => self.cached("bool".into(), |g, id| put(g, OP_TYPE_BOOL, &[id])),
            Base::Int => self.cached("int".into(), |g, id| put(g, OP_TYPE_INT, &[id, 32, 1])),
            Base::UInt => self.cached("uint".into(), |g, id| put(g, OP_TYPE_INT, &[id, 32, 0])),
            Base::Float => self.cached("float".into(), |g, id| put(g, OP_TYPE_FLOAT, &[id, 32])),
            _ => self.type_void(),
        }
    }

    fn ty(&mut self, t: &Type) -> u32 {
        if t.base == Base::Void {
            return self.type_void();
        }
        if t.mat4 {
            let col = self.ty(&ty_of(Base::Float, 4));
            return self.cached("mat4".into(), |g, id| put(g, OP_TYPE_MATRIX, &[id, col, 4]));
        }
        let sc = self.scalar_type(t.base);
        if t.n == 1 {
            return sc;
        }
        let n = t.n as u32;
        self.cached(format!("vec{}_{}", t.base as i32, t.n), |g, id| put(g, OP_TYPE_VECTOR, &[id, sc, n]))
    }

    fn pointer(&mut self, sc: u32, to: u32) -> u32 {
        self.cached(format!("ptr{sc}_{to}"), |g, id| put(g, OP_TYPE_POINTER, &[id, sc, to]))
    }

    fn function_type(&mut self, ret: u32, params: &[u32]) -> u32 {
        let mut key = format!("fn{ret}");
        for p in params {
            key += &format!("_{p}");
        }
        self.cached(key, |g, id| {
            let mut w = vec![id, ret];
            w.extend_from_slice(params);
            put(g, OP_TYPE_FUNCTION, &w);
        })
    }

    fn const_u32(&mut self, v: u32) -> u32 {
        let t = self.scalar_type(Base::UInt);
        self.cached(format!("cu{v}"), |g, id| put(g, OP_CONSTANT, &[t, id, v]))
    }

    fn const_i32(&mut self, v: i32) -> u32 {
        let t = self.scalar_type(Base::Int);
        self.cached(format!("ci{v}"), |g, id| put(g, OP_CONSTANT, &[t, id, v as u32]))
    }

    fn const_f32(&mut self, v: f32) -> u32 {
        let t = self.scalar_type(Base::Float);
        let b = v.to_bits();
        self.cached(format!("cf{b}"), |g, id| put(g, OP_CONSTANT, &[t, id, b]))
    }

    fn const_bool(&mut self, v: bool) -> u32 {
        let t = self.scalar_type(Base::Bool);
        self.cached(if v { "ctrue" } else { "cfalse" }.into(), |g, id| put(g, if v { OP_CONSTANT_TRUE } else { OP_CONSTANT_FALSE }, &[t, id]))
    }

    fn const_null(&mut self, t: &Type) -> u32 {
        let ty = self.ty(t);
        self.cached(format!("null{ty}"), |g, id| put(g, OP_CONSTANT_NULL, &[ty, id]))
    }

    fn const_scalar(&mut self, b: Base, v: f64) -> u32 {
        match b {
            Base::Float => self.const_f32(v as f32),
            Base::Int => self.const_i32(v as i32),
            Base::UInt => self.const_u32(v as u32),
            _ => self.const_bool(v != 0.0),
        }
    }

    /// `v` in every component of a (vector) type.
    fn const_splat(&mut self, t: &Type, v: f64) -> u32 {
        let s = self.const_scalar(t.base, v);
        if t.n == 1 {
            return s;
        }
        let ty = self.ty(t);
        let n = t.n as usize;
        self.cached(format!("splat{ty}_{s}"), |g, id| {
            let mut w = vec![ty, id];
            w.extend(std::iter::repeat_n(s, n));
            put(g, OP_CONSTANT_COMPOSITE, &w);
        })
    }

    fn sampled_image_type(&mut self) -> u32 {
        let fl = self.scalar_type(Base::Float);
        let im = self.cached("image2d".into(), |g, id| put(g, OP_TYPE_IMAGE, &[id, fl, 1 /* 2D */, 0, 0, 0, 1, 0]));
        self.cached("simage2d".into(), |g, id| put(g, OP_TYPE_SAMPLED_IMAGE, &[id, im]))
    }
}

// ---- the generator ----

#[derive(Clone, Default)]
struct LValue {
    ptr: u32,
    sc: u32,
    base: Type,
    swz: bool,
    comps: Vec<i32>,
}

struct Gen<'s> {
    m: Module,
    sh: &'s Shader,
    stage: SpirvStage,
    /// texture() by the implicit lookup (a built-in fragment shader)
    implicit_lod: bool,
    // The current function.
    vars: Words,
    body: Words,
    cur: u32,
    terminated: bool,
    break_to: u32,
    continue_to: u32,
    glsl_ext: u32,
    /// the uniform block
    block_var: u32,
    interface_ids: Vec<u32>,
    uniforms: Vec<SpirvUniform>,
    block_size: u32,
    main_id: u32,
    /// dilc's Var::id and Var::member, Func::id
    var_id: Vec<u32>,
    var_member: Vec<i32>,
    fn_id: Vec<u32>,
}

/// True when evaluating `e` has no effect but its value, so both arms of a conditional may
/// be computed.
fn pure(e: &Expr) -> bool {
    if matches!(e.kind, Ek::Call | Ek::Assign | Ek::IncDec | Ek::Comma) || (e.kind == Ek::Builtin && e.name == "modf") {
        return false;
    }
    e.args.iter().all(pure)
}

fn align_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

impl Gen<'_> {
    // ---- the function builder ----

    fn raw(&mut self, op: u16, o: &[u32]) {
        put(&mut self.body, op, o);
    }

    /// Starts a fresh block if the last one ended, so what follows a `break` is still
    /// somewhere.
    fn open(&mut self) {
        if !self.terminated {
            return;
        }
        let l = self.m.fresh();
        put(&mut self.body, OP_LABEL, &[l]);
        self.cur = l;
        self.terminated = false;
    }

    fn emit(&mut self, op: u16, ty: u32, o: &[u32]) -> u32 {
        self.open();
        let id = self.m.fresh();
        let mut w = vec![ty, id];
        w.extend_from_slice(o);
        put(&mut self.body, op, &w);
        id
    }

    fn term(&mut self, op: u16, o: &[u32]) {
        self.open();
        put(&mut self.body, op, o);
        self.terminated = true;
    }

    fn start(&mut self, label: u32) {
        put(&mut self.body, OP_LABEL, &[label]);
        self.cur = label;
        self.terminated = false;
    }

    fn local_var(&mut self, t: &Type) -> u32 {
        let id = self.m.fresh();
        let tt = self.m.ty(t);
        let p = self.m.pointer(SC_FUNCTION, tt);
        put(&mut self.vars, OP_VARIABLE, &[p, id, SC_FUNCTION]);
        id
    }

    fn ext(&mut self, ty: u32, inst: u32, args: &[u32]) -> u32 {
        let mut w = vec![self.glsl_ext, inst];
        w.extend_from_slice(args);
        self.emit(OP_EXT_INST, ty, &w)
    }

    // ---- values ----

    fn ty(&mut self, t: &Type) -> u32 {
        self.m.ty(t)
    }

    /// `id`, a value of type `from`, with its components converted to `to`.
    fn convert(&mut self, id: u32, from: &Type, to: Base) -> u32 {
        if from.base == to {
            return id;
        }
        let target = from.with_base(to);
        let tt = self.ty(&target);
        if to == Base::Bool {
            let z = self.m.const_splat(from, 0.0);
            if from.base == Base::Float {
                return self.emit(OP_F_UNORD_NOT_EQUAL, tt, &[id, z]);
            }
            return self.emit(OP_I_NOT_EQUAL, tt, &[id, z]);
        }
        if from.base == Base::Bool {
            let one = self.m.const_splat(&target, 1.0);
            let zero = self.m.const_splat(&target, 0.0);
            return self.emit(OP_SELECT, tt, &[id, one, zero]);
        }
        if to == Base::Float {
            return self.emit(if from.base == Base::Int { OP_CONVERT_S_TO_F } else { OP_CONVERT_U_TO_F }, tt, &[id]);
        }
        if from.base == Base::Float {
            return self.emit(if to == Base::Int { OP_CONVERT_F_TO_S } else { OP_CONVERT_F_TO_U }, tt, &[id]);
        }
        self.emit(OP_BITCAST, tt, &[id]) // int <-> uint
    }

    fn splat(&mut self, id: u32, scalar: &Type, n: i32) -> u32 {
        let w = vec![id; n as usize];
        let t = self.ty(&scalar.with_n(n));
        self.emit(OP_COMPOSITE_CONSTRUCT, t, &w)
    }

    // ---- lvalues ----

    fn storage_class(v: &Var) -> u32 {
        match v.storage {
            Storage::Global => SC_PRIVATE,
            Storage::Output => SC_OUTPUT,
            _ => SC_FUNCTION,
        }
    }

    fn lvalue(&self, e: &Expr) -> LValue {
        if e.kind == Ek::Var {
            let v = e.var.expect("a var");
            let var = &self.sh.vars[v];
            return LValue { ptr: self.var_id[v], sc: Self::storage_class(var), base: var.ty, swz: false, comps: Vec::new() };
        }
        // Swizzle of a variable.
        let mut l = self.lvalue(&e.args[0]);
        l.swz = true;
        l.comps = e.comps.clone();
        l
    }

    fn lv_load(&mut self, l: &LValue) -> u32 {
        let bt = self.ty(&l.base);
        let v = self.emit(OP_LOAD, bt, &[l.ptr]);
        if !l.swz {
            return v;
        }
        let rt = l.base.with_n(l.comps.len() as i32);
        let rtt = self.ty(&rt);
        if l.comps.len() == 1 {
            return self.emit(OP_COMPOSITE_EXTRACT, rtt, &[v, l.comps[0] as u32]);
        }
        let mut w = vec![v, v];
        w.extend(l.comps.iter().map(|&c| c as u32));
        self.emit(OP_VECTOR_SHUFFLE, rtt, &w)
    }

    fn lv_store(&mut self, l: &LValue, val: u32) {
        if !l.swz {
            self.open();
            self.raw(OP_STORE, &[l.ptr, val]);
            return;
        }
        if l.comps.len() == 1 {
            let comp = self.ty(&l.base.with_n(1));
            let (pt, ci) = self.ptr_and_consts(l.sc, comp, &[l.comps[0]]);
            let p = self.emit(OP_ACCESS_CHAIN, pt, &[&[l.ptr][..], &ci].concat());
            self.raw(OP_STORE, &[p, val]);
            return;
        }
        let bt = self.ty(&l.base);
        let old = self.emit(OP_LOAD, bt, &[l.ptr]);
        let mut w = vec![old, val];
        for i in 0..l.base.n {
            let mut idx = i;
            for (k, &c) in l.comps.iter().enumerate() {
                if c == i {
                    idx = l.base.n + k as i32;
                }
            }
            w.push(idx as u32);
        }
        let nv = self.emit(OP_VECTOR_SHUFFLE, bt, &w);
        self.raw(OP_STORE, &[l.ptr, nv]);
    }

    /// `emit(OpAccessChain, m.pointer(sc, to), { base, m.const_i32(k)... })` in dilc: the
    /// pointer type and the index constants, in the order MSVC builds them (the braced list
    /// first, left to right, then the pointer -- arguments right to left).
    fn ptr_and_consts(&mut self, sc: u32, to: u32, idx: &[i32]) -> (u32, Words) {
        let ci: Words = idx.iter().map(|&k| self.m.const_i32(k)).collect();
        let pt = self.m.pointer(sc, to);
        (pt, ci)
    }

    // ---- expressions ----

    fn load_var(&mut self, v: VarId) -> R<u32> {
        let var = &self.sh.vars[v];
        let vt = var.ty;
        Ok(match var.storage {
            Storage::Uniform => {
                let t = self.ty(&vt);
                let (pt, ci) = self.ptr_and_consts(SC_UNIFORM, t, &[self.var_member[v]]);
                let p = self.emit(OP_ACCESS_CHAIN, pt, &[&[self.block_var][..], &ci].concat());
                self.emit(OP_LOAD, t, &[p])
            }
            Storage::EffectU => {
                let index = var.index;
                let fl = self.ty(&ty_of(Base::Float, 1));
                if vt.n == 1 {
                    let (pt, ci) = self.ptr_and_consts(SC_UNIFORM, fl, &[0, index / 4, index % 4]);
                    let p = self.emit(OP_ACCESS_CHAIN, pt, &[&[self.block_var][..], &ci].concat());
                    return Ok(self.emit(OP_LOAD, fl, &[p]));
                }
                // A vector of the shader's own: n floats of one vec4 of the
                // block, from its offset.
                let v4 = self.ty(&ty_of(Base::Float, 4));
                let (pt, ci) = self.ptr_and_consts(SC_UNIFORM, v4, &[0, index / 4]);
                let p = self.emit(OP_ACCESS_CHAIN, pt, &[&[self.block_var][..], &ci].concat());
                let whole = self.emit(OP_LOAD, v4, &[p]);
                if vt.n == 4 {
                    return Ok(whole);
                }
                let mut w = vec![whole, whole];
                w.extend((0..vt.n).map(|k| (index % 4 + k) as u32));
                let t = self.ty(&vt);
                self.emit(OP_VECTOR_SHUFFLE, t, &w)
            }
            Storage::EffectOpacity => {
                let fl = self.ty(&ty_of(Base::Float, 1));
                let (pt, ci) = self.ptr_and_consts(SC_UNIFORM, fl, &[1]);
                let p = self.emit(OP_ACCESS_CHAIN, pt, &[&[self.block_var][..], &ci].concat());
                self.emit(OP_LOAD, fl, &[p])
            }
            _ => {
                let t = self.ty(&vt);
                let id = self.var_id[v];
                self.emit(OP_LOAD, t, &[id])
            }
        })
    }

    fn arith(&mut self, op: &str, t: &Type, a: u32, b: u32) -> R<u32> {
        let tt = self.ty(t);
        let f = t.base == Base::Float;
        let u = t.base == Base::UInt;
        let code = match op {
            "+" => if f { OP_F_ADD } else { OP_I_ADD },
            "-" => if f { OP_F_SUB } else { OP_I_SUB },
            "*" => if f { OP_F_MUL } else { OP_I_MUL },
            "/" => if f { OP_F_DIV } else if u { OP_U_DIV } else { OP_S_DIV },
            "%" => if u { OP_U_MOD } else { OP_S_REM },
            "&" => OP_BITWISE_AND,
            "|" => OP_BITWISE_OR,
            "^" => OP_BITWISE_XOR,
            "<<" => OP_SHIFT_LEFT_LOGICAL,
            ">>" => if u { OP_SHIFT_RIGHT_LOGICAL } else { OP_SHIFT_RIGHT_ARITHMETIC },
            _ => return bail(0, format!("internal: no instruction for `{op}`")),
        };
        Ok(self.emit(code, tt, &[a, b]))
    }

    fn compare(&mut self, op: &str, t: &Type, a: u32, b: u32) -> u32 {
        let tt = self.ty(&ty_of(Base::Bool, t.n));
        let (f, u, bl) = (t.base == Base::Float, t.base == Base::UInt, t.base == Base::Bool);
        let code = match op {
            "==" => if bl { OP_LOGICAL_EQUAL } else if f { OP_F_ORD_EQUAL } else { OP_I_EQUAL },
            "!=" => if bl { OP_LOGICAL_NOT_EQUAL } else if f { OP_F_UNORD_NOT_EQUAL } else { OP_I_NOT_EQUAL },
            "<" => if f { OP_F_ORD_LESS_THAN } else if u { OP_U_LESS_THAN } else { OP_S_LESS_THAN },
            ">" => if f { OP_F_ORD_GREATER_THAN } else if u { OP_U_GREATER_THAN } else { OP_S_GREATER_THAN },
            "<=" => if f { OP_F_ORD_LESS_THAN_EQUAL } else if u { OP_U_LESS_THAN_EQUAL } else { OP_S_LESS_THAN_EQUAL },
            _ => if f { OP_F_ORD_GREATER_THAN_EQUAL } else if u { OP_U_GREATER_THAN_EQUAL } else { OP_S_GREATER_THAN_EQUAL },
        };
        let mut r = self.emit(code, tt, &[a, b]);
        if t.n > 1 {
            // == and != compare whole vectors
            let b1 = self.ty(&ty_of(Base::Bool, 1));
            r = self.emit(if op == "==" { OP_ALL } else { OP_ANY }, b1, &[r]);
        }
        r
    }

    fn builtin(&mut self, e: &Expr) -> R<u32> {
        // modf(x, out i): a Function temporary, then stored to whatever `i` is.
        if e.name == "modf" {
            let x = self.rv(&e.args[0])?;
            let l = self.lvalue(&e.args[1]);
            let tmp = self.local_var(&e.ty);
            let t = self.ty(&e.ty);
            let frac = self.ext(t, G_MODF, &[x, tmp]);
            let whole = self.emit(OP_LOAD, t, &[tmp]);
            self.lv_store(&l, whole);
            return Ok(frac);
        }
        let mut a = Vec::new();
        for x in &e.args {
            a.push(self.rv(x)?);
        }
        let nm = e.name.as_str();
        let rt = self.ty(&e.ty);
        let at = e.args[0].ty;
        let direct = match nm {
            "floor" => Some(G_FLOOR),
            "ceil" => Some(G_CEIL),
            "fract" => Some(G_FRACT),
            "sqrt" => Some(G_SQRT),
            "inversesqrt" => Some(G_INVERSE_SQRT),
            "exp" => Some(G_EXP),
            "log" => Some(G_LOG),
            "exp2" => Some(G_EXP2),
            "log2" => Some(G_LOG2),
            "sin" => Some(G_SIN),
            "cos" => Some(G_COS),
            "tan" => Some(G_TAN),
            "asin" => Some(G_ASIN),
            "acos" => Some(G_ACOS),
            "atan" => Some(G_ATAN),
            "sinh" => Some(G_SINH),
            "cosh" => Some(G_COSH),
            "tanh" => Some(G_TANH),
            "radians" => Some(G_RADIANS),
            "degrees" => Some(G_DEGREES),
            "trunc" => Some(G_TRUNC),
            "round" => Some(G_ROUND),
            "normalize" => Some(G_NORMALIZE),
            "length" => Some(G_LENGTH),
            "pow" => Some(G_POW),
            "atan2" => Some(G_ATAN2),
            "distance" => Some(G_DISTANCE),
            "cross" => Some(G_CROSS),
            "reflect" => Some(G_REFLECT),
            "step" => Some(G_STEP),
            "smoothstep" => Some(G_SMOOTH_STEP),
            "fma" => Some(G_FMA),
            "faceforward" => Some(G_FACE_FORWARD),
            "refract" => Some(G_REFRACT),
            "mix" => Some(G_F_MIX),
            "roundEven" => Some(G_ROUND_EVEN),
            "asinh" => Some(G_ASINH),
            "acosh" => Some(G_ACOSH),
            "atanh" => Some(G_ATANH),
            _ => None,
        };
        if let Some(d) = direct {
            return Ok(self.ext(rt, d, &a));
        }
        let (f, u) = (at.base == Base::Float, at.base == Base::UInt);
        Ok(match nm {
            "abs" => self.ext(rt, if f { G_F_ABS } else { G_S_ABS }, &a),
            "sign" => self.ext(rt, if f { G_F_SIGN } else { G_S_SIGN }, &a),
            "min" => self.ext(rt, if f { G_F_MIN } else if u { G_U_MIN } else { G_S_MIN }, &a),
            "max" => self.ext(rt, if f { G_F_MAX } else if u { G_U_MAX } else { G_S_MAX }, &a),
            "clamp" => self.ext(rt, if f { G_F_CLAMP } else if u { G_U_CLAMP } else { G_S_CLAMP }, &a),
            "dot" => {
                if at.n == 1 {
                    self.emit(OP_F_MUL, rt, &[a[0], a[1]])
                } else {
                    self.emit(OP_DOT, rt, &[a[0], a[1]])
                }
            }
            "mod" => {
                // x - y * floor(x / y)
                let q = self.emit(OP_F_DIV, rt, &[a[0], a[1]]);
                let fl = self.ext(rt, G_FLOOR, &[q]);
                let pr = self.emit(OP_F_MUL, rt, &[a[1], fl]);
                self.emit(OP_F_SUB, rt, &[a[0], pr])
            }
            "isnan" => self.emit(OP_IS_NAN, rt, &[a[0]]),
            "isinf" => self.emit(OP_IS_INF, rt, &[a[0]]),
            "dFdx" => self.emit(OP_DPDX, rt, &[a[0]]),
            "dFdy" => self.emit(OP_DPDY, rt, &[a[0]]),
            "fwidth" => self.emit(OP_FWIDTH, rt, &[a[0]]),
            "floatBitsToInt" | "floatBitsToUint" | "intBitsToFloat" | "uintBitsToFloat" => self.emit(OP_BITCAST, rt, &[a[0]]),
            _ => return bail(e.line, format!("internal: no instruction for `{nm}`")),
        })
    }

    fn ctor(&mut self, e: &Expr) -> R<u32> {
        let t = e.ty;
        if t.is_scalar() {
            let v = self.rv(&e.args[0])?;
            return Ok(self.convert(v, &e.args[0].ty, t.base));
        }
        if e.args.len() == 1 {
            let a = &e.args[0];
            let v = self.rv(a)?;
            let id = self.convert(v, &a.ty, t.base);
            if a.ty.n == 1 {
                return Ok(self.splat(id, &t.with_n(1), t.n));
            }
            if a.ty.n == t.n {
                return Ok(id);
            }
            let mut w = vec![id, id];
            w.extend((0..t.n).map(|i| i as u32));
            let tt = self.ty(&t);
            return Ok(self.emit(OP_VECTOR_SHUFFLE, tt, &w));
        }
        let mut parts = Vec::new();
        for a in &e.args {
            let v = self.rv(a)?;
            parts.push(self.convert(v, &a.ty, t.base));
        }
        let tt = self.ty(&t);
        Ok(self.emit(OP_COMPOSITE_CONSTRUCT, tt, &parts))
    }

    fn call(&mut self, e: &Expr) -> R<u32> {
        let fid = e.func.expect("a callee");
        let f = &self.sh.funcs[fid];
        let mut args = vec![self.fn_id[fid]];
        let mut outs = vec![LValue::default(); e.args.len()];
        let mut temps = vec![0u32; e.args.len()];
        for (i, a) in e.args.iter().enumerate() {
            let pv = &self.sh.vars[f.params[i]];
            if pv.dir == ParamDir::In {
                args.push(self.rv(a)?);
                continue;
            }
            outs[i] = self.lvalue(a);
            temps[i] = self.local_var(&pv.ty);
            self.open();
            let v = if pv.dir == ParamDir::InOut { self.lv_load(&outs[i]) } else { self.m.const_null(&pv.ty) };
            self.raw(OP_STORE, &[temps[i], v]);
            args.push(temps[i]);
        }
        let rt = self.ty(&f.ret);
        let r = self.emit(OP_FUNCTION_CALL, rt, &args);
        for i in 0..e.args.len() {
            let pv = &self.sh.vars[f.params[i]];
            if pv.dir != ParamDir::In {
                let t = self.ty(&pv.ty);
                let v = self.emit(OP_LOAD, t, &[temps[i]]);
                self.lv_store(&outs[i], v);
            }
        }
        Ok(r)
    }

    fn rv(&mut self, e: &Expr) -> R<u32> {
        Ok(match e.kind {
            Ek::Lit => match e.ty.base {
                Base::Float => self.m.const_f32(e.f as f32),
                Base::Int => self.m.const_i32(e.i as i32),
                Base::UInt => self.m.const_u32(e.i as u32),
                _ => self.m.const_bool(e.i != 0),
            },
            Ek::Var => self.load_var(e.var.expect("a var"))?,
            Ek::Unary => {
                let a = self.rv(&e.args[0])?;
                let t = self.ty(&e.ty);
                match e.op.as_str() {
                    "-" => self.emit(if e.ty.base == Base::Float { OP_F_NEGATE } else { OP_S_NEGATE }, t, &[a]),
                    "!" => self.emit(OP_LOGICAL_NOT, t, &[a]),
                    _ => self.emit(OP_NOT, t, &[a]),
                }
            }
            Ek::Binary => {
                let a = self.rv(&e.args[0])?;
                let b = self.rv(&e.args[1])?;
                if e.args[0].ty.mat4 {
                    let t = self.ty(&e.ty);
                    return Ok(self.emit(OP_MATRIX_TIMES_VECTOR, t, &[a, b]));
                }
                let ot = e.args[0].ty;
                if matches!(e.op.as_str(), "<" | ">" | "<=" | ">=" | "==" | "!=") {
                    self.compare(&e.op, &ot, a, b)
                } else {
                    self.arith(&e.op, &e.ty, a, b)?
                }
            }
            Ek::Logic => {
                let b1 = self.ty(&ty_of(Base::Bool, 1));
                let is_and = e.op == "&&";
                if pure(&e.args[1]) {
                    let a = self.rv(&e.args[0])?;
                    let b = self.rv(&e.args[1])?;
                    return Ok(self.emit(if is_and { OP_LOGICAL_AND } else { OP_LOGICAL_OR }, b1, &[a, b]));
                }
                let a = self.rv(&e.args[0])?;
                // The block the branch leaves from (dilc review 2026-10-19).
                self.open();
                let lhs_blk = self.cur;
                let rhs_blk = self.m.fresh();
                let merge = self.m.fresh();
                self.term_select(a, merge, if is_and { rhs_blk } else { merge }, if is_and { merge } else { rhs_blk });
                self.start(rhs_blk);
                let b = self.rv(&e.args[1])?;
                let rhs_end = self.cur;
                self.term(OP_BRANCH, &[merge]);
                self.start(merge);
                self.emit(OP_PHI, b1, &[a, lhs_blk, b, rhs_end])
            }
            Ek::Cond => {
                if pure(&e.args[1]) && pure(&e.args[2]) {
                    let mut c = self.rv(&e.args[0])?;
                    let a = self.rv(&e.args[1])?;
                    let b = self.rv(&e.args[2])?;
                    if e.ty.n > 1 {
                        // SPIR-V 1.0: a vector select takes a vector condition
                        c = self.splat(c, &ty_of(Base::Bool, 1), e.ty.n);
                    }
                    let t = self.ty(&e.ty);
                    return Ok(self.emit(OP_SELECT, t, &[c, a, b]));
                }
                let c = self.rv(&e.args[0])?;
                let then_blk = self.m.fresh();
                let else_blk = self.m.fresh();
                let merge = self.m.fresh();
                self.term_select(c, merge, then_blk, else_blk);
                self.start(then_blk);
                let a = self.rv(&e.args[1])?;
                let then_end = self.cur;
                self.term(OP_BRANCH, &[merge]);
                self.start(else_blk);
                let b = self.rv(&e.args[2])?;
                let else_end = self.cur;
                self.term(OP_BRANCH, &[merge]);
                self.start(merge);
                let t = self.ty(&e.ty);
                self.emit(OP_PHI, t, &[a, then_end, b, else_end])
            }
            Ek::Assign => {
                let l = self.lvalue(&e.args[0]);
                if e.op == "=" {
                    let v = self.rv(&e.args[1])?;
                    self.lv_store(&l, v);
                    return Ok(v);
                }
                let old = self.lv_load(&l);
                let rhs = self.rv(&e.args[1])?;
                let v = self.arith(&e.op, &e.ty, old, rhs)?;
                self.lv_store(&l, v);
                v
            }
            Ek::IncDec => {
                let l = self.lvalue(&e.args[0]);
                let old = self.lv_load(&l);
                let one = self.m.const_splat(&e.ty, 1.0);
                let nv = self.arith(if e.op == "++" { "+" } else { "-" }, &e.ty, old, one)?;
                self.lv_store(&l, nv);
                if e.prefix { nv } else { old }
            }
            Ek::Comma => {
                self.rv(&e.args[0])?;
                self.rv(&e.args[1])?
            }
            Ek::Call => self.call(e)?,
            Ek::Ctor => self.ctor(e)?,
            Ek::Builtin => self.builtin(e)?,
            Ek::Convert => {
                let a = self.rv(&e.args[0])?;
                self.convert(a, &e.args[0].ty, e.ty.base)
            }
            Ek::Splat => {
                let a = self.rv(&e.args[0])?;
                self.splat(a, &e.args[0].ty, e.ty.n)
            }
            Ek::Swizzle => {
                let v = self.rv(&e.args[0])?;
                let t = self.ty(&e.ty);
                if e.comps.len() == 1 {
                    return Ok(self.emit(OP_COMPOSITE_EXTRACT, t, &[v, e.comps[0] as u32]));
                }
                let mut w = vec![v, v];
                w.extend(e.comps.iter().map(|&c| c as u32));
                self.emit(OP_VECTOR_SHUFFLE, t, &w)
            }
            Ek::Index => {
                let v = self.rv(&e.args[0])?;
                let i = self.rv(&e.args[1])?;
                let i = self.convert(i, &e.args[1].ty, Base::UInt);
                let t = self.ty(&e.ty);
                self.emit(OP_VECTOR_EXTRACT_DYNAMIC, t, &[v, i])
            }
            Ek::Texture => {
                let uv = self.rv(&e.args[0])?;
                let simg = self.m.sampled_image_type();
                let id = self.var_id[e.var.expect("a sampler")];
                let img = self.emit(OP_LOAD, simg, &[id]);
                // A built-in fragment shader draws the pictures, and a picture may have
                // a mip chain (Sampler::Mipmap): the level is the implicit lookup's, as
                // GL's texture() is. With Lod 0 for these too, Vulkan never read a level
                // past the first -- a mipmapped picture drawn small was as aliased as one
                // without (samples/gfx, "mipmap off / on": the same tile twice).
                if self.implicit_lod {
                    let t = self.ty(&e.ty);
                    return Ok(self.emit(OP_IMAGE_SAMPLE_IMPLICIT_LOD, t, &[img, uv]));
                }
                // Explicit Lod 0 on purpose: an effect's source has no mip chain. In
                // MSVC's order: the constant, then the type.
                let z = self.m.const_f32(0.0);
                let t = self.ty(&e.ty);
                self.emit(OP_IMAGE_SAMPLE_EXPLICIT_LOD, t, &[img, uv, 2 /* Lod */, z])
            }
        })
    }

    /// if (c) goto then_l else goto else_l, merging at `merge`.
    fn term_select(&mut self, c: u32, merge: u32, then_l: u32, else_l: u32) {
        self.open();
        self.raw(OP_SELECTION_MERGE, &[merge, 0]);
        self.term(OP_BRANCH_CONDITIONAL, &[c, then_l, else_l]);
    }

    // ---- statements ----

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        match s.kind {
            Sk::Empty => {}
            Sk::Block => {
                for c in &s.body {
                    self.stmt(c)?;
                }
            }
            Sk::Decl => {
                for &v in &s.vars {
                    if let Some(init) = &self.sh.vars[v].init {
                        let val = self.rv(init)?;
                        self.open();
                        let id = self.var_id[v];
                        self.raw(OP_STORE, &[id, val]);
                    }
                }
            }
            Sk::Expr => {
                self.rv(s.expr.as_ref().expect("an expression"))?;
            }
            Sk::If => {
                let c = self.rv(s.expr.as_ref().expect("a condition"))?;
                let then_blk = self.m.fresh();
                let else_blk = if s.else_s.is_some() { self.m.fresh() } else { 0 };
                let merge = self.m.fresh();
                self.term_select(c, merge, then_blk, if else_blk != 0 { else_blk } else { merge });
                self.start(then_blk);
                self.stmt(s.then_s.as_ref().expect("a body"))?;
                if !self.terminated {
                    self.term(OP_BRANCH, &[merge]);
                }
                if let Some(es) = &s.else_s {
                    self.start(else_blk);
                    self.stmt(es)?;
                    if !self.terminated {
                        self.term(OP_BRANCH, &[merge]);
                    }
                }
                self.start(merge);
            }
            Sk::For | Sk::While | Sk::DoWhile => self.loop_(s)?,
            Sk::Return => {
                if let Some(x) = &s.expr {
                    let v = self.rv(x)?;
                    self.term(OP_RETURN_VALUE, &[v]);
                } else {
                    self.term(OP_RETURN, &[]);
                }
            }
            Sk::Break => {
                // A branch to id 0 would be an invalid module, so a front-end regression
                // fails here rather than in the Vulkan driver.
                if self.break_to == 0 {
                    return bail(s.line, "internal: `break` outside a loop reached the emitter");
                }
                let b = self.break_to;
                self.term(OP_BRANCH, &[b]);
            }
            Sk::Continue => {
                if self.continue_to == 0 {
                    return bail(s.line, "internal: `continue` outside a loop reached the emitter");
                }
                let c = self.continue_to;
                self.term(OP_BRANCH, &[c]);
            }
            Sk::Discard => {
                if self.stage != SpirvStage::Fragment {
                    return bail(s.line, "`discard` is for fragment shaders");
                }
                self.term(OP_KILL, &[]);
            }
        }
        Ok(())
    }

    fn loop_(&mut self, s: &Stmt) -> R<()> {
        if s.kind == Sk::For
            && let Some(i) = &s.init
        {
            self.stmt(i)?;
        }
        let header = self.m.fresh();
        let cond_blk = self.m.fresh();
        let body_blk = self.m.fresh();
        let cont = self.m.fresh();
        let merge = self.m.fresh();
        let (saved_break, saved_continue) = (self.break_to, self.continue_to);
        self.open();
        self.term(OP_BRANCH, &[header]);
        self.start(header);
        self.raw(OP_LOOP_MERGE, &[merge, cont, 0]);
        if s.kind == Sk::DoWhile {
            self.term(OP_BRANCH, &[body_blk]);
        } else {
            self.term(OP_BRANCH, &[cond_blk]);
            self.start(cond_blk);
            if let Some(x) = &s.expr {
                let c = self.rv(x)?;
                self.term(OP_BRANCH_CONDITIONAL, &[c, body_blk, merge]);
            } else {
                self.term(OP_BRANCH, &[body_blk]);
            }
        }
        self.break_to = merge;
        self.continue_to = cont;
        self.start(body_blk);
        self.stmt(s.then_s.as_ref().expect("a body"))?;
        if !self.terminated {
            self.term(OP_BRANCH, &[cont]);
        }
        self.start(cont);
        if s.kind == Sk::DoWhile {
            let c = self.rv(s.expr.as_ref().expect("a condition"))?;
            self.term(OP_BRANCH_CONDITIONAL, &[c, header, merge]);
        } else {
            if let Some(st) = &s.step {
                self.rv(st)?;
            }
            self.term(OP_BRANCH, &[header]);
        }
        self.break_to = saved_break;
        self.continue_to = saved_continue;
        self.start(merge);
        Ok(())
    }

    // ---- functions ----

    fn param_type(&mut self, v: &Var) -> u32 {
        let t = self.ty(&v.ty);
        if v.dir == ParamDir::In { t } else { self.m.pointer(SC_FUNCTION, t) }
    }

    fn begin(&mut self) {
        self.vars.clear();
        self.body.clear();
        self.terminated = false;
        self.cur = self.m.fresh(); // the entry label, written by finish()
        self.break_to = 0;
        self.continue_to = 0;
    }

    /// OpFunction ... OpFunctionEnd around what was built.
    fn finish(&mut self, id: u32, ret_type: u32, fn_type: u32, params: &[(u32, u32)], entry_label: u32, is_void: bool) {
        if !self.terminated {
            put(&mut self.body, if is_void { OP_RETURN } else { OP_UNREACHABLE }, &[]);
        }
        let f = &mut self.m.funcs;
        put(f, OP_FUNCTION, &[ret_type, id, 0, fn_type]);
        for &(t, p) in params {
            put(f, OP_FUNCTION_PARAMETER, &[t, p]);
        }
        put(f, OP_LABEL, &[entry_label]);
        f.extend_from_slice(&self.vars);
        f.extend_from_slice(&self.body);
        put(f, OP_FUNCTION_END, &[]);
    }

    fn gen_function(&mut self, fid: FuncId) -> R<()> {
        let f = &self.sh.funcs[fid];
        if !f.defined {
            return bail(f.line, format!("`{}` is declared but never defined", f.name));
        }
        self.begin();
        let entry = self.cur;
        let mut params = Vec::new();
        let mut ptypes = Vec::new();
        for &v in &f.params {
            let var = &self.sh.vars[v];
            let pt = self.param_type(var);
            let pid = self.m.fresh();
            params.push((pt, pid));
            ptypes.push(pt);
            if var.dir == ParamDir::In {
                // the copy the body works on
                let id = self.local_var(&var.ty);
                self.var_id[v] = id;
                put(&mut self.body, OP_STORE, &[id, pid]);
            } else {
                self.var_id[v] = pid;
            }
        }
        for &v in &f.locals {
            self.var_id[v] = self.local_var(&self.sh.vars[v].ty);
        }
        self.cur = entry;
        self.stmt(f.body.as_ref().expect("a defined body"))?;
        // dilc: finish(f.id, ty(f.ret), m.function_type(ty(f.ret), ptypes), ...)
        let ft = {
            let r = self.ty(&f.ret);
            self.m.function_type(r, &ptypes)
        };
        let rt = self.ty(&f.ret);
        self.finish(self.fn_id[fid], rt, ft, &params, entry, f.ret.is_void());
        Ok(())
    }

    // ---- the module ----

    fn decorate(&mut self, id: u32, dec: u32, extra: &[u32]) {
        put(&mut self.m.annots, OP_DECORATE, &[&[id, dec][..], extra].concat());
    }

    fn member_decorate(&mut self, st: u32, member: u32, dec: u32, extra: &[u32]) {
        put(&mut self.m.annots, OP_MEMBER_DECORATE, &[&[st, member, dec][..], extra].concat());
    }

    fn gen_globals(&mut self) -> R<()> {
        let sh = self.sh;
        // 1. the uniform block
        let loose: Vec<VarId> = sh.globals.iter().copied().filter(|&v| sh.vars[v].storage == Storage::Uniform).collect();
        let effect = sh.globals.iter().any(|&v| matches!(sh.vars[v].storage, Storage::EffectU | Storage::EffectOpacity));
        if effect || !loose.is_empty() {
            let st = self.m.fresh();
            if effect {
                let v4 = self.ty(&ty_of(Base::Float, 4));
                let arr = self.m.fresh();
                // Sixteen floats -- u0..u7, or the shader's own -- then
                // dil_Opacity.
                let four = self.m.const_u32(4);
                put(&mut self.m.globals, OP_TYPE_ARRAY, &[arr, v4, four]);
                self.decorate(arr, DEC_ARRAY_STRIDE, &[16]);
                let fl = self.ty(&ty_of(Base::Float, 1));
                put(&mut self.m.globals, OP_TYPE_STRUCT, &[st, arr, fl]);
                self.member_decorate(st, 0, DEC_OFFSET, &[0]);
                self.member_decorate(st, 1, DEC_OFFSET, &[64]);
                self.block_size = 80;
            } else {
                let mut w = vec![st];
                let mut off = 0u32;
                for (idx, &v) in loose.iter().enumerate() {
                    let var = &sh.vars[v];
                    let t = var.ty;
                    let (al, size) = if t.mat4 {
                        (16, 64)
                    } else {
                        match t.n {
                            2 => (8, 8),
                            3 => (16, 12),
                            4 => (16, 16),
                            _ => (4, 4),
                        }
                    };
                    if t.base == Base::Bool {
                        return bail(var.line, "a `uniform` cannot be a bool");
                    }
                    off = align_up(off, al);
                    w.push(self.ty(&t));
                    self.member_decorate(st, idx as u32, DEC_OFFSET, &[off]);
                    if t.mat4 {
                        self.member_decorate(st, idx as u32, DEC_COL_MAJOR, &[]);
                        self.member_decorate(st, idx as u32, DEC_MATRIX_STRIDE, &[16]);
                    }
                    self.uniforms.push(SpirvUniform { name: var.name.clone(), offset: off, size });
                    self.var_member[v] = idx as i32;
                    off += size;
                }
                self.block_size = align_up(off, 16);
                put(&mut self.m.globals, OP_TYPE_STRUCT, &w);
            }
            self.decorate(st, DEC_BLOCK, &[]);
            self.block_var = self.m.fresh();
            let p = self.m.pointer(SC_UNIFORM, st);
            put(&mut self.m.globals, OP_VARIABLE, &[p, self.block_var, SC_UNIFORM]);
            self.decorate(self.block_var, DEC_DESCRIPTOR_SET, &[0]);
            self.decorate(self.block_var, DEC_BINDING, &[if self.stage == SpirvStage::Vertex { 2 } else { 1 }]);
        }

        // 2. everything else
        for &v in &sh.globals {
            let var = &sh.vars[v];
            match var.storage {
                Storage::Input | Storage::Output => {
                    let sc = if var.storage == Storage::Input { SC_INPUT } else { SC_OUTPUT };
                    let id = self.m.fresh();
                    self.var_id[v] = id;
                    let t = self.ty(&var.ty);
                    let p = self.m.pointer(sc, t);
                    put(&mut self.m.globals, OP_VARIABLE, &[p, id, sc]);
                    if var.position {
                        self.decorate(id, DEC_BUILT_IN, &[BUILT_IN_POSITION]);
                    } else {
                        self.decorate(id, DEC_LOCATION, &[var.location as u32]);
                    }
                    // SPIR-V requires Flat on an integer Fragment input (dilc review pass 2,
                    // 2026-10-18).
                    if var.storage == Storage::Input && self.stage == SpirvStage::Fragment && !var.position && matches!(var.ty.base, Base::Int | Base::UInt | Base::Bool) {
                        self.decorate(id, DEC_FLAT, &[]);
                    }
                    self.interface_ids.push(id);
                    put(&mut self.m.names, OP_NAME, &[&[id][..], &str_words(&var.name)].concat());
                }
                Storage::Sampler => {
                    let simg = self.m.sampled_image_type();
                    let id = self.m.fresh();
                    self.var_id[v] = id;
                    let p = self.m.pointer(SC_UNIFORM_CONSTANT, simg);
                    put(&mut self.m.globals, OP_VARIABLE, &[p, id, SC_UNIFORM_CONSTANT]);
                    self.decorate(id, DEC_DESCRIPTOR_SET, &[0]);
                    self.decorate(id, DEC_BINDING, &[var.binding as u32]);
                }
                Storage::Global => {
                    let id = self.m.fresh();
                    self.var_id[v] = id;
                    let t = self.ty(&var.ty);
                    let p = self.m.pointer(SC_PRIVATE, t);
                    put(&mut self.m.globals, OP_VARIABLE, &[p, id, SC_PRIVATE]);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The entry point: initialises the globals and the outputs, runs main().
    fn gen_entry(&mut self) -> R<()> {
        let sh = self.sh;
        self.main_id = self.m.fresh();
        self.begin();
        let entry = self.cur;
        for &v in &sh.globals {
            if sh.vars[v].storage == Storage::Output {
                self.open();
                let n = self.m.const_null(&sh.vars[v].ty);
                self.raw(OP_STORE, &[self.var_id[v], n]);
            }
        }
        for &v in &sh.globals {
            if sh.vars[v].storage == Storage::Global
                && let Some(init) = &sh.vars[v].init
            {
                let val = self.rv(init)?;
                self.open();
                self.raw(OP_STORE, &[self.var_id[v], val]);
            }
        }
        let vt = self.m.type_void();
        let main = self.fn_id[sh.main.expect("a main")];
        self.emit(OP_FUNCTION_CALL, vt, &[main]);
        let ft = self.m.function_type(vt, &[]);
        self.finish(self.main_id, vt, ft, &[], entry, true);
        Ok(())
    }

    fn run(&mut self) -> R<Words> {
        self.glsl_ext = self.m.fresh();
        put(&mut self.m.imports, OP_EXT_INST_IMPORT, &[&[self.glsl_ext][..], &str_words("GLSL.std.450")].concat());
        put(&mut self.m.caps, OP_CAPABILITY, &[CAP_SHADER]);
        put(&mut self.m.memmodel, OP_MEMORY_MODEL, &[0 /* Logical */, 1 /* GLSL450 */]);
        let sh = self.sh;
        for f in 0..sh.funcs.len() {
            self.fn_id[f] = self.m.fresh();
        }
        self.gen_globals()?;
        for (f, fd) in sh.funcs.iter().enumerate() {
            // A prototype nothing calls: nothing to write.
            if !fd.defined {
                continue;
            }
            self.gen_function(f)?;
            let name = if fd.name == "main" { "dil_shader_main" } else { fd.name.as_str() };
            put(&mut self.m.names, OP_NAME, &[&[self.fn_id[f]][..], &str_words(name)].concat());
        }
        self.gen_entry()?;

        let model = if self.stage == SpirvStage::Vertex { MODEL_VERTEX } else { MODEL_FRAGMENT };
        let ep = [&[model, self.main_id][..], &str_words("main"), &self.interface_ids].concat();
        put(&mut self.m.entries, OP_ENTRY_POINT, &ep);
        if self.stage == SpirvStage::Fragment {
            put(&mut self.m.modes, OP_EXECUTION_MODE, &[self.main_id, MODE_ORIGIN_UPPER_LEFT]);
        }
        let m = &self.m;
        let mut out = vec![0x0723_0203, 0x0001_0000, 0 /* generator: none registered */, m.bound, 0];
        for w in [&m.caps, &m.imports, &m.memmodel, &m.entries, &m.modes, &m.names, &m.annots, &m.globals, &m.funcs] {
            out.extend_from_slice(w);
        }
        Ok(out)
    }
}

fn translate(glsl: &str, builtin: bool, stage: SpirvStage, iface: Option<&EffectIface>) -> R<SpirvOut> {
    let opt = Options { builtin, iface, ..Options::default() };
    let pr = parse(glsl, &opt, stage == SpirvStage::Vertex);
    if !pr.ok {
        return Err(pr.error);
    }
    let sh = &pr.shader;
    let mut g = Gen {
        m: Module { bound: 1, ..Module::default() },
        sh,
        stage,
        implicit_lod: builtin && stage == SpirvStage::Fragment, // (a vertex stage has no implicit lookup)
        vars: Words::new(),
        body: Words::new(),
        cur: 0,
        terminated: false,
        break_to: 0,
        continue_to: 0,
        glsl_ext: 0,
        block_var: 0,
        interface_ids: Vec::new(),
        uniforms: Vec::new(),
        block_size: 0,
        main_id: 0,
        var_id: sh.vars.iter().map(|v| v.id).collect(),
        var_member: sh.vars.iter().map(|v| v.member).collect(),
        fn_id: sh.funcs.iter().map(|f| f.id).collect(),
    };
    let words = g.run()?;
    Ok(SpirvOut { words, uniforms: g.uniforms, uniform_size: g.block_size })
}

/// A ShaderEffect fragment as a SPIR-V module.
pub fn glsl_to_spirv(glsl: &str, iface: Option<&EffectIface>) -> R<SpirvOut> {
    translate(glsl, false, SpirvStage::Fragment, iface)
}

/// One of DIL's own built-in shaders. "line N: ..." has N reduced by the wrapper lines the
/// caller prepended (dilc review pass 2, 2026-10-18).
pub fn builtin_to_spirv(glsl: &str, stage: SpirvStage, line_offset: i32) -> R<SpirvOut> {
    translate(glsl, true, stage, None).map_err(|mut e| {
        if line_offset > 0 && e.starts_with("line ") {
            let digits: String = e[5..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(ln) = digits.parse::<i64>()
                && e[5 + digits.len()..].starts_with(':')
                && ln > line_offset as i64
            {
                e = format!("line {}{}", ln - line_offset as i64, &e[5 + digits.len()..]);
            }
        }
        e
    })
}
