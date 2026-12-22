//! The C++ as libclang saw it, owned: a node per cursor, with its type's spelling, where
//! it is written (the presumed place follows `#line`, so a native body's statements are
//! at their .dil lines), and what a reference names.

pub type NodeId = usize;

#[derive(Default, Debug, Clone)]
pub struct Ref {
    pub kind: i32,
    pub name: String,
    /// `app::State::dir`
    pub qual: String,
    pub usr: String,
    pub ty: String,
    pub cty: String,
    pub file: String,
    pub line: u32,
    /// a specialization's template, qualified ("" when it is none)
    pub template: String,
    pub parent_kind: i32,
    pub is_static: bool,
}

#[derive(Default, Debug, Clone)]
pub struct Node {
    pub kind: i32,
    pub name: String,
    pub ty: String,
    pub cty: String,
    /// the presumed place (after `#line`)
    pub pfile: String,
    pub pline: u32,
    pub pcol: u32,
    /// the presumed line it ends on
    pub pend: u32,
    /// the file it is written in
    pub file: String,
    pub line: u32,
    pub op: i32,
    pub toks: Vec<String>,
    pub refd: Option<Ref>,
    pub ret: String,
    pub ret_c: String,
    pub qual: String,
    pub is_def: bool,
    pub is_static: bool,
    pub is_const: bool,
    pub storage: i32,
    /// a declaration's own USR (variables, parameters, fields)
    pub usr: String,
    pub kids: Vec<NodeId>,
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub top: Vec<NodeId>,
    /// the top-level declarations kept, by place: a header several units read is kept once
    pub seen: std::collections::HashSet<(String, u32, u32, i32)>,
}

/// libclang's cursor kinds dil2rdil looks at.
pub mod k {
    pub const STRUCT: i32 = 2;
    pub const CLASS: i32 = 4;
    pub const ENUM: i32 = 5;
    pub const FIELD: i32 = 6;
    pub const ENUM_CONST: i32 = 7;
    pub const FUNCTION: i32 = 8;
    pub const VAR: i32 = 9;
    pub const PARM: i32 = 10;
    pub const TYPEDEF: i32 = 20;
    pub const METHOD: i32 = 21;
    pub const NAMESPACE: i32 = 22;
    pub const LINKAGE: i32 = 23;
    pub const CTOR: i32 = 24;
    pub const DTOR: i32 = 25;
    pub const TEMPLATE_TYPE_PARM: i32 = 27;
    pub const FUNCTION_TEMPLATE: i32 = 30;
    pub const CLASS_TEMPLATE: i32 = 31;
    pub const USING_DIRECTIVE: i32 = 34;
    pub const USING_DECL: i32 = 35;
    pub const TYPE_ALIAS: i32 = 36;
    pub const ACCESS: i32 = 39;
    pub const TYPE_REF: i32 = 43;
    pub const BASE: i32 = 44;
    pub const TEMPLATE_REF: i32 = 45;
    pub const NAMESPACE_REF: i32 = 46;
    pub const MEMBER_REF: i32 = 47;
    pub const OVERLOADED_REF: i32 = 49;
    pub const VARIABLE_REF: i32 = 50;
    pub const UNEXPOSED_EXPR: i32 = 100;
    pub const DECL_REF: i32 = 101;
    pub const MEMBER_REF_EXPR: i32 = 102;
    pub const CALL: i32 = 103;
    pub const INT_LIT: i32 = 106;
    pub const FLOAT_LIT: i32 = 107;
    pub const STRING_LIT: i32 = 109;
    pub const CHAR_LIT: i32 = 110;
    pub const PAREN: i32 = 111;
    pub const UNARY: i32 = 112;
    pub const SUBSCRIPT: i32 = 113;
    pub const BINARY: i32 = 114;
    pub const COMPOUND_ASSIGN: i32 = 115;
    pub const CONDITIONAL: i32 = 116;
    pub const C_CAST: i32 = 117;
    pub const INIT_LIST: i32 = 119;
    pub const STATIC_CAST: i32 = 124;
    pub const FUNCTIONAL_CAST: i32 = 128;
    pub const BOOL_LIT: i32 = 130;
    pub const NULLPTR: i32 = 131;
    pub const THIS: i32 = 132;
    pub const NEW: i32 = 134;
    pub const DELETE: i32 = 135;
    pub const UNARY_EXPR: i32 = 136;
    pub const LAMBDA: i32 = 144;
    pub const UNEXPOSED_STMT: i32 = 200;
    pub const COMPOUND: i32 = 202;
    pub const CASE: i32 = 203;
    pub const DEFAULT: i32 = 204;
    pub const IF: i32 = 205;
    pub const SWITCH: i32 = 206;
    pub const WHILE: i32 = 207;
    pub const DO: i32 = 208;
    pub const FOR: i32 = 209;
    pub const CONTINUE: i32 = 212;
    pub const BREAK: i32 = 213;
    pub const RETURN: i32 = 214;
    pub const FOR_RANGE: i32 = 225;
    pub const NULL_STMT: i32 = 230;
    pub const DECL_STMT: i32 = 231;
    pub const UNEXPOSED_ATTR: i32 = 400;
}

impl Tree {
    pub fn n(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn kids(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].kids
    }

    /// The node with attributes and the implicit wrappers libclang shows (an unexposed
    /// expression holding one other) stripped, as the translator wants to see it.
    pub fn bare(&self, mut id: NodeId) -> NodeId {
        loop {
            let n = &self.nodes[id];
            let real: Vec<NodeId> = n.kids.iter().copied().filter(|&c| self.nodes[c].kind != k::UNEXPOSED_ATTR).collect();
            if n.kind == k::UNEXPOSED_EXPR && real.len() == 1 && !n.name.starts_with("operator") {
                id = real[0];
                continue;
            }
            return id;
        }
    }

    /// Every node under `id` (itself included).
    pub fn walk(&self, id: NodeId, f: &mut dyn FnMut(NodeId)) {
        f(id);
        for &c in &self.nodes[id].kids {
            self.walk(c, f);
        }
    }

    /// A variable's or field's initialiser: its last kid that is an expression (not a
    /// parameter of a function type it is written with, `std::function<void(int b)>`).
    pub fn init_of(&self, id: NodeId) -> Option<NodeId> {
        self.real_kids(id).into_iter().rev().find(|&c| (100..200).contains(&self.nodes[c].kind))
    }

    /// The kids that are not attributes, type references or namespace references.
    pub fn real_kids(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .kids
            .iter()
            .copied()
            .filter(|&c| !matches!(self.nodes[c].kind, k::UNEXPOSED_ATTR | k::TYPE_REF | k::NAMESPACE_REF | k::TEMPLATE_REF))
            .collect()
    }
}
