//! dilc's second front end: the AST of a .req file (dil_req_ast.h), and the names its
//! enums print as (dil_req_parser.cpp 22..110).
//!
//! A .req declares requests the way a .dil declares a screen -- a block per request, saying
//! what it carries, where it goes, what settings it runs under and what shape the answer is.
//! The AST is flat: a block is a list of declarations and a bag of settings, with no
//! expressions and no nesting beyond a result's members. The lexer is shared with .dil.

use crate::ast::NativeBlock;
use crate::diag::Loc;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqType {
    #[default]
    String,
    Int,
    Real,
    Bool,
    /// list<string>
    StringList,
    /// a path on the device, sent as a multipart file part
    File,
}

pub fn req_type_name(t: ReqType) -> &'static str {
    match t {
        ReqType::String => "string",
        ReqType::Int => "int",
        ReqType::Real => "real",
        ReqType::Bool => "bool",
        ReqType::StringList => "list<string>",
        ReqType::File => "file",
    }
}

/// Where a field ends up. `param` with no place, and every field only a {Name} reads, is
/// Interp: nowhere on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqPlace {
    #[default]
    Header,
    /// param get
    Query,
    /// param post
    Post,
    /// param, with no place
    Interp,
}

pub fn req_place_name(p: ReqPlace) -> &'static str {
    match p {
        ReqPlace::Header => "header",
        ReqPlace::Query => "param get",
        ReqPlace::Post => "param post",
        ReqPlace::Interp => "param",
    }
}

/// dil::net::Method, as the int a block holds.
pub mod method {
    pub const GET: i32 = 0;
    pub const HEAD: i32 = 1;
    pub const POST: i32 = 2;
    pub const PUT: i32 = 3;
    pub const PATCH: i32 = 4;
    pub const DELETE: i32 = 5;
}

/// "GET", "POST", ... for a dil::net::Method held as an int.
pub fn req_method_name(m: i32) -> &'static str {
    match m {
        method::HEAD => "HEAD",
        method::POST => "POST",
        method::PUT => "PUT",
        method::PATCH => "PATCH",
        method::DELETE => "DELETE",
        _ => "GET",
    }
}

#[derive(Clone, Debug, Default)]
pub struct ReqField {
    pub loc: Loc,
    /// the name on the wire, as the .req wrote it
    pub wire: String,
    /// `as key`: the setter's name, when one was asked for
    pub as_: String,
    pub ty: ReqType,
    pub place: ReqPlace,
    pub has_default: bool,
    /// `: null`
    pub omit: bool,
    /// the default, as text
    pub def: String,
    /// a list<string>'s default
    pub def_list: Vec<String>,
    /// a File field's `type "image/png"`; guessed when empty
    pub ctype: String,
    /// `param raw string`: interpolated without escaping
    pub raw: bool,
    // Filled in by sema.
    /// the mangled name, without the "set_"
    pub setter: String,
    /// the block it was reused from; empty when it is the block's own
    pub from: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqUseKind {
    /// everything the named block declares
    #[default]
    Request,
    /// only its headers
    Headers,
    /// only its params
    Params,
}

#[derive(Clone, Debug, Default)]
pub struct ReqUse {
    pub loc: Loc,
    pub kind: ReqUseKind,
    pub name: String,
}

/// A setting a block can carry and `use` can share. Each remembers whether it was said, so
/// resolution can tell a declared value from a default.
#[derive(Clone, Debug, Default)]
pub struct ReqOpt<T> {
    pub set: bool,
    pub v: T,
    pub loc: Loc,
}

impl<T: Clone> ReqOpt<T> {
    pub fn put(&mut self, x: T, l: Loc) {
        self.set = true;
        self.v = x;
        self.loc = l;
    }
    /// What resolution does: take the other one only if this block did not say.
    pub fn inherit(&mut self, other: &ReqOpt<T>) {
        if !self.set && other.set {
            *self = other.clone();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqAuth {
    #[default]
    None,
    Basic,
    Bearer,
    /// HTTP Digest, answered when the server asks
    Digest,
    /// Digest if the server offers it, else Basic
    Any,
}

#[derive(Clone, Debug, Default)]
pub struct ReqSettings {
    pub connect_ms: ReqOpt<i32>,
    pub read_ms: ReqOpt<i32>,
    /// `timeout first-byte`
    pub first_byte_ms: ReqOpt<i32>,
    /// `timeout stall`
    pub stall_ms: ReqOpt<i32>,
    pub retry: ReqOpt<i32>,
    /// 0 means do not follow
    pub redirects: ReqOpt<i32>,
    pub cookies: ReqOpt<bool>,
    pub proxy: ReqOpt<String>,
    pub agent: ReqOpt<String>,
    /// ReqAuth as an int
    pub auth: ReqOpt<i32>,
    /// the user, or the bearer token
    pub auth_a: ReqOpt<String>,
    /// the password
    pub auth_b: ReqOpt<String>,
    /// `tls pin` may be said more than once
    pub pins: Vec<String>,
    pub pins_set: bool,
    pub pins_loc: Loc,
    /// the PEM itself, read from the file the .req named
    pub ca_pem: ReqOpt<String>,
    /// ...and the path it was read from, for --dump-req
    pub ca_from: ReqOpt<String>,
    pub cleartext: ReqOpt<bool>,
}

impl ReqSettings {
    pub fn inherit(&mut self, o: &ReqSettings) {
        self.connect_ms.inherit(&o.connect_ms);
        self.read_ms.inherit(&o.read_ms);
        self.first_byte_ms.inherit(&o.first_byte_ms);
        self.stall_ms.inherit(&o.stall_ms);
        self.retry.inherit(&o.retry);
        self.redirects.inherit(&o.redirects);
        self.cookies.inherit(&o.cookies);
        self.proxy.inherit(&o.proxy);
        self.agent.inherit(&o.agent);
        self.auth.inherit(&o.auth);
        self.auth_a.inherit(&o.auth_a);
        self.auth_b.inherit(&o.auth_b);
        self.ca_pem.inherit(&o.ca_pem);
        self.ca_from.inherit(&o.ca_from);
        self.cleartext.inherit(&o.cleartext);
        if !self.pins_set && o.pins_set {
            self.pins = o.pins.clone();
            self.pins_set = true;
            self.pins_loc = o.pins_loc;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqResult {
    /// no result clause
    #[default]
    None,
    /// result string
    Text,
    /// result bytearray
    Bytes,
    /// result json object, with no block: a dil::json::Value
    Json,
    /// result json object { ... }
    JsonObject,
    /// result json array path "..." { ... }
    JsonArray,
    /// ...the same, `into model`
    JsonModel,
    /// result file "<dir>" "<name>": straight to disk
    File,
}

/// What a block's body is made of, for a verb that carries one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqBody {
    #[default]
    Form,
    Json,
    Multipart,
    Raw,
    File,
}

impl ReqBody {
    pub fn from_i32(v: i32) -> ReqBody {
        match v {
            1 => ReqBody::Json,
            2 => ReqBody::Multipart,
            3 => ReqBody::Raw,
            4 => ReqBody::File,
            _ => ReqBody::Form,
        }
    }
}

pub fn req_body_name(b: ReqBody) -> &'static str {
    match b {
        ReqBody::Form => "form",
        ReqBody::Json => "json",
        ReqBody::Multipart => "multipart",
        ReqBody::Raw => "raw",
        ReqBody::File => "file",
    }
}

/// What a mapped member is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReqMemberKind {
    #[default]
    String,
    Int,
    Real,
    Bool,
    /// list<string>
    StringList,
    /// object<T> { ... }
    Object,
    /// list<T> { ... }
    ObjectList,
}

pub fn req_member_kind_name(k: ReqMemberKind) -> &'static str {
    match k {
        ReqMemberKind::String => "string",
        ReqMemberKind::Int => "int",
        ReqMemberKind::Real => "real",
        ReqMemberKind::Bool => "bool",
        ReqMemberKind::StringList => "list<string>",
        ReqMemberKind::Object => "object",
        ReqMemberKind::ObjectList => "list",
    }
}

/// One line of a mapped result: `member int "age" path "/person/age": 10`.
#[derive(Clone, Debug, Default)]
pub struct ReqMember {
    pub loc: Loc,
    /// the C++ member, and the default path
    pub name: String,
    pub kind: ReqMemberKind,
    /// a JSON Pointer, relative to the node above
    pub path: String,
    pub has_path: bool,
    pub has_default: bool,
    /// `: null`
    pub omit: bool,
    pub def: String,
    pub def_list: Vec<String>,
    // Object / ObjectList: what the nested block declares.
    /// `list<X>` / `object<X>`, "" when bare
    pub param: String,
    /// `type native "app::Tag"`
    pub native: bool,
    /// "app::Tag", or a generated struct's name
    pub cxx: String,
    pub members: Vec<ReqMember>,
    // Filled in by the emitter.
    pub func: String,
    pub where_: String,
}

/// The `result` clause, whole.
#[derive(Clone, Debug, Default)]
pub struct ReqResultSpec {
    /// An array's own path; empty means the document itself is the array.
    pub path: String,
    pub has_path: bool,
    /// `into model "app::contacts()"`, and the member `key "id"` merges by.
    pub model: String,
    pub model_loc: Loc,
    pub key: String,
    pub key_loc: Loc,
    pub native: bool,
    pub has_type: bool,
    pub cxx: String,
    pub type_loc: Loc,
    pub members: Vec<ReqMember>,
    /// `result file "<dir>" "<name>"`
    pub file_dir: String,
    pub file_name: String,
    /// the mapping function the emitter wrote for it
    pub func: String,
}

#[derive(Clone, Debug, Default)]
pub struct ReqBlock {
    pub loc: Loc,
    /// the block's name, which is also the C++ class
    pub name: String,
    pub id: String,
    pub id_loc: Loc,
    pub has_id: bool,
    pub uses: Vec<ReqUse>,
    pub fields: Vec<ReqField>,
    pub settings: ReqSettings,
    /// joinable, inherited through `use`
    pub base: ReqOpt<String>,
    /// the request's own
    pub url: ReqOpt<String>,
    /// a dil::net::Method, as an int
    pub verb: ReqOpt<i32>,
    /// `discard body`
    pub discard: ReqOpt<bool>,
    /// ReqBody as an int; Form unless the block said
    pub body: ReqOpt<i32>,
    /// `body raw "..."` / `body file "..."`
    pub body_text: ReqOpt<String>,
    /// ...and its `type "..."`
    pub body_type: ReqOpt<String>,
    pub result: ReqResult,
    pub has_result: bool,
    pub result_loc: Loc,
    pub res: ReqResultSpec,
    // Filled in by sema.
    /// `use` has been applied; guards the cycle check
    pub resolved: bool,
    pub resolving: bool,
    /// how deep this block's longest chain of `use` runs
    pub chain: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ReqFile {
    /// the `native { }` bodies, pasted into the generated header
    pub native: String,
    /// the same, one by one, for #line
    pub natives: Vec<NativeBlock>,
    pub blocks: Vec<ReqBlock>,
}

/// req_analyze()'s options.
#[derive(Clone, Debug, Default)]
pub struct ReqSemaOptions {
    /// the directory the .req sits in, for `tls ca "..."`
    pub dir: String,
    /// ReqEmitOptions::file_ns: a block may not take its name
    pub file_ns: String,
}

// ---- the catalog: what a .dil is told about the requests its app declares ----

#[derive(Clone, Debug, Default)]
pub struct ReqCatalogEntry {
    /// the file, and the block's index in it
    pub file: Rc<ReqFile>,
    pub block: usize,
    /// "api.req.h", as the generated screen includes it
    pub header: String,
    /// the namespace its classes went into, "req" by default
    pub ns: String,
    /// "app/api.req", for a message
    pub source: String,
}

impl ReqCatalogEntry {
    pub fn block(&self) -> &ReqBlock {
        &self.file.blocks[self.block]
    }
}

#[derive(Clone, Debug, Default)]
pub struct ReqCatalog {
    pub entries: Vec<ReqCatalogEntry>,
}

impl ReqCatalog {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.block().id == id)
    }
    /// Every id, for "did you mean".
    pub fn ids(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.block().id.clone()).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// What a .dil can read out of a result.
#[derive(Clone, Debug, Default)]
pub struct ReqResultRead {
    /// what the .dil writes after `result.`
    pub name: String,
    pub ty: ReqType,
    /// the expression, relative to the Result: "value", "text", ...
    pub cxx: String,
    /// read through DIL_REQ_GET off `value`
    pub member: bool,
}
