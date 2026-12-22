//! A resolved .req, as Rust (dilc's dil_req_emit.cpp, the generated-code half).
//!
//! One module of text per .req: a struct per block with typed setters, a `Result` shaped
//! by the `result` clause (it derefs to the runtime's `Outcome`, as DIL's Result derives
//! from it), `send` / `send_blocking` / `build`, and the descriptor as static data. A
//! struct the .req asks for (`type "Name"`) goes in a module named after the file, so two
//! .req files may both declare a Person. A native type (`type native "app::Person"`) is
//! the app's own Rust type at `crate::app::Person`, its members set as fields.

use super::ast::*;
use std::fmt::Write as _;

/// What the emitter needs besides the file.
#[derive(Clone, Debug, Default)]
pub struct ReqEmitOptions {
    /// "api.req", for comments
    pub source_name: String,
    /// the module a file's own structs go in (req_file_ns)
    pub file_ns: String,
}

fn lit(s: &str) -> String {
    format!("{s:?}")
}

fn type_enum(t: ReqType) -> &'static str {
    match t {
        ReqType::String => "FieldType::String",
        ReqType::Int => "FieldType::Int",
        ReqType::Real => "FieldType::Real",
        ReqType::Bool => "FieldType::Bool",
        ReqType::StringList => "FieldType::StringList",
        ReqType::File => "FieldType::File",
    }
}

fn place_enum(p: ReqPlace) -> &'static str {
    match p {
        ReqPlace::Header => "Place::Header",
        ReqPlace::Query => "Place::Query",
        ReqPlace::Post => "Place::Post",
        ReqPlace::Interp => "Place::Interp",
    }
}

fn param_type(t: ReqType) -> &'static str {
    match t {
        ReqType::String | ReqType::File => "impl Into<String>",
        ReqType::Int => "i64",
        ReqType::Real => "f64",
        ReqType::Bool => "bool",
        ReqType::StringList => "Vec<String>",
    }
}

fn body_enum(b: i32) -> &'static str {
    match ReqBody::from_i32(b) {
        ReqBody::Form => "BodyKind::Form",
        ReqBody::Json => "BodyKind::Json",
        ReqBody::Multipart => "BodyKind::Multipart",
        ReqBody::Raw => "BodyKind::Raw",
        ReqBody::File => "BodyKind::File",
    }
}

fn method_enum(m: i32) -> &'static str {
    match m {
        method::HEAD => "Method::Head",
        method::POST => "Method::Post",
        method::PUT => "Method::Put",
        method::PATCH => "Method::Patch",
        method::DELETE => "Method::Delete",
        _ => "Method::Get",
    }
}

fn result_enum(r: ReqResult) -> &'static str {
    match r {
        ReqResult::None => "ResultKind::None",
        ReqResult::Text => "ResultKind::Text",
        ReqResult::Bytes => "ResultKind::Bytes",
        ReqResult::Json => "ResultKind::Json",
        ReqResult::JsonObject => "ResultKind::JsonObject",
        ReqResult::JsonArray => "ResultKind::JsonArray",
        ReqResult::JsonModel => "ResultKind::JsonModel",
        ReqResult::File => "ResultKind::File",
    }
}

fn required(f: &ReqField) -> bool {
    !f.has_default && !f.omit
}

fn maps_json(r: ReqResult) -> bool {
    matches!(r, ReqResult::Json | ReqResult::JsonObject | ReqResult::JsonArray | ReqResult::JsonModel)
}

fn is_array(r: ReqResult) -> bool {
    matches!(r, ReqResult::JsonArray | ReqResult::JsonModel)
}

fn sorted_fields(b: &ReqBlock) -> Vec<&ReqField> {
    let mut v: Vec<&ReqField> = b.fields.iter().collect();
    v.sort_by(|a, c| a.wire.cmp(&c.wire));
    v
}

fn member_rust(k: ReqMemberKind) -> &'static str {
    match k {
        ReqMemberKind::String => "String",
        ReqMemberKind::Int => "i64",
        ReqMemberKind::Real => "f64",
        ReqMemberKind::Bool => "bool",
        ReqMemberKind::StringList => "Vec<String>",
        _ => "",
    }
}

fn default_expr(m: &ReqMember) -> String {
    match m.kind {
        ReqMemberKind::String => format!("{}.to_string()", lit(&m.def)),
        ReqMemberKind::Int => format!("{}i64", m.def.trim()),
        ReqMemberKind::Real => {
            let d = m.def.trim();
            if d.contains(['.', 'e', 'E']) || d.contains("inf") || d.contains("nan") { format!("{d}f64") } else { format!("{d}.0f64") }
        }
        ReqMemberKind::Bool => m.def.trim().to_string(),
        ReqMemberKind::StringList => format!("vec![{}]", m.def_list.iter().map(|s| format!("{}.to_string()", lit(s))).collect::<Vec<_>>().join(", ")),
        _ => "Default::default()".to_string(),
    }
}

struct Owned<'a> {
    name: String,
    line: i32,
    members: &'a [ReqMember],
}

struct Emitter<'a> {
    f: &'a ReqFile,
    opt: &'a ReqEmitOptions,
    owned: Vec<Owned<'a>>,
    fns: usize,
    map_fn: std::collections::HashMap<String, String>,
}

impl<'a> Emitter<'a> {
    fn type_of(&self, native: bool, cxx: &str) -> String {
        if native {
            format!("crate::{}", cxx.trim_start_matches("::"))
        } else {
            format!("{}::{cxx}", self.opt.file_ns)
        }
    }

    fn where_of(cxx: &str, m: &ReqMember) -> String {
        format!("{cxx}.{} at {}", m.name, if m.path.is_empty() { "the answer" } else { &m.path })
    }

    fn collect_owned(&mut self, members: &'a [ReqMember], native: bool, cxx: &str, line: i32) {
        for m in members {
            if matches!(m.kind, ReqMemberKind::Object | ReqMemberKind::ObjectList) {
                self.collect_owned(&m.members, m.native, &m.cxx, m.loc.line);
            }
        }
        if native || cxx.is_empty() || self.owned.iter().any(|o| o.name == cxx) {
            return;
        }
        self.owned.push(Owned { name: cxx.to_string(), line, members });
    }

    fn owned_structs(&mut self, o: &mut String) {
        for b in &self.f.blocks {
            if maps_json(b.result) {
                self.collect_owned(&b.res.members, b.res.native, &b.res.cxx, b.result_loc.line);
            }
        }
        if self.owned.is_empty() {
            return;
        }
        let _ = writeln!(o, "\n/// The structs rdilc writes: what a `type \"Name\"` in a result asked for.\n#[allow(non_snake_case, dead_code, clippy::all)]\npub mod {} {{", self.opt.file_ns);
        for t in &self.owned {
            let _ = writeln!(o, "\n    // {}:{}\n    #[derive(Clone, Debug, PartialEq)]\n    pub struct {} {{", self.opt.source_name, t.line, t.name);
            for m in t.members {
                let ty = match m.kind {
                    ReqMemberKind::Object => format!("super::{}", self.type_of(m.native, &m.cxx)),
                    ReqMemberKind::ObjectList => format!("Vec<super::{}>", self.type_of(m.native, &m.cxx)),
                    k => member_rust(k).to_string(),
                };
                let _ = writeln!(o, "        pub {}: {ty},", m.name);
            }
            let _ = writeln!(o, "    }}\n\n    impl Default for {} {{\n        fn default() -> Self {{\n            {} {{", t.name, t.name);
            for m in t.members {
                let v = if m.has_default { default_expr(m) } else { "Default::default()".to_string() };
                let _ = writeln!(o, "                {}: {v},", m.name);
            }
            let _ = writeln!(o, "            }}\n        }}\n    }}");
        }
        let _ = writeln!(o, "}}");
    }

    fn map_member(&self, o: &mut String, cxx: &str, m: &ReqMember, nested: &str) {
        let w = lit(&Self::where_of(cxx, m));
        let _ = writeln!(o, "\n    // {}:{} -- member {} {:?}\n    match jmap::at(n_, {}) {{\n        Some(v_) => {{", self.opt.source_name, m.loc.line, req_member_kind_name(m.kind), m.name, lit(&m.path));
        let name = &m.name;
        match m.kind {
            ReqMemberKind::String | ReqMemberKind::Int | ReqMemberKind::Real | ReqMemberKind::Bool => {
                let reader = match m.kind {
                    ReqMemberKind::String => "as_string",
                    ReqMemberKind::Int => "as_int",
                    ReqMemberKind::Real => "as_real",
                    _ => "as_bool",
                };
                // (an app's own type may keep an int narrower than the request's: DIL's C++
                // converts it on assignment, so does this)
                let conv = if matches!(m.kind, ReqMemberKind::Int | ReqMemberKind::Real) { " as _" } else { "" };
                let _ = writeln!(o, "            let Some(x_) = jmap::{reader}(v_, {w}, ctx_) else {{ return false }};\n            o_.{name} = x_{conv};");
            }
            ReqMemberKind::StringList => {
                let _ = writeln!(o, "            let Some(x_) = jmap::as_string_list(v_, {w}, ctx_) else {{ return false }};\n            o_.{name} = x_;");
            }
            ReqMemberKind::Object => {
                let _ = writeln!(o, "            if !jmap::expect_object(v_, {w}, ctx_) {{\n                return false;\n            }}\n            let mut x_: {} = Default::default();\n            if !{nested}(v_, &mut x_, ctx_) {{\n                return false;\n            }}\n            o_.{name} = x_;", self.type_of(m.native, &m.cxx));
            }
            ReqMemberKind::ObjectList => {
                let t = self.type_of(m.native, &m.cxx);
                let _ = writeln!(o, "            if !jmap::expect_array(v_, {w}, ctx_) {{\n                return false;\n            }}\n            let mut x_: Vec<{t}> = Vec::with_capacity(v_.size());\n            for e_ in v_.elements() {{\n                let mut one_: {t} = Default::default();\n                if !{nested}(e_, &mut one_, ctx_) {{\n                    return false;\n                }}\n                x_.push(one_);\n            }}\n            o_.{name} = x_;");
            }
        }
        let _ = write!(o, "        }}\n        None => ");
        if m.has_default {
            let _ = writeln!(o, "o_.{name} = {},", default_expr(m));
        } else if !m.omit {
            let _ = writeln!(o, "{{\n            jmap::missing(ctx_, {w});\n            return false;\n        }}");
        } else {
            let _ = writeln!(o, "{{}}");
        }
        let _ = writeln!(o, "    }}");
    }

    fn map_fn(&mut self, o: &mut String, b: &ReqBlock, native: bool, cxx: &str, members: &[ReqMember], line: i32) -> String {
        let mut nested = vec![String::new(); members.len()];
        for (i, m) in members.iter().enumerate() {
            if matches!(m.kind, ReqMemberKind::Object | ReqMemberKind::ObjectList) {
                nested[i] = self.map_fn(o, b, m.native, &m.cxx, &m.members, m.loc.line);
            }
        }
        let name = format!("map_{}_{}", b.name, self.fns);
        self.fns += 1;
        let ty = self.type_of(native, cxx);
        let _ = writeln!(o, "\n// {}:{line} -- {cxx}, from the answer.\n#[allow(unused_variables)]\nfn {name}(n_: &rdil_net::json::Value, o_: &mut {ty}, ctx_: &mut jmap::Ctx) -> bool {{", self.opt.source_name);
        for (i, m) in members.iter().enumerate() {
            self.map_member(o, cxx, m, &nested[i]);
        }
        let _ = writeln!(o, "    true\n}}");
        name
    }

    fn payload_of(&self, b: &ReqBlock) -> String {
        match b.result {
            ReqResult::JsonObject => self.type_of(b.res.native, &b.res.cxx),
            ReqResult::JsonArray | ReqResult::JsonModel => format!("Vec<{}>", self.type_of(b.res.native, &b.res.cxx)),
            _ => "rdil_net::json::Value".to_string(),
        }
    }

    fn result_where(b: &ReqBlock) -> String {
        let mut w = if is_array(b.result) { format!("the rows of {}", b.name) } else { format!("the result of {}", b.name) };
        if b.res.has_path && !b.res.path.is_empty() {
            w.push_str(&format!(" at {}", b.res.path));
        }
        w
    }

    fn block(&mut self, o: &mut String, b: &ReqBlock) {
        let fields = sorted_fields(b);
        let s = &b.settings;
        let name = &b.name;
        let _ = writeln!(o, "\n//-----------------------------------------------------------------------------\n// {name} -- {}:{}, registered as {:?}\n//-----------------------------------------------------------------------------", self.opt.source_name, b.loc.line, b.id);

        // the tables
        for f in &fields {
            if f.ty == ReqType::StringList && !f.def_list.is_empty() {
                let _ = writeln!(o, "static K{name}_{}_DEFAULT: &[&str] = &[{}];", f.setter, f.def_list.iter().map(|d| lit(d)).collect::<Vec<_>>().join(", "));
            }
        }
        let _ = writeln!(o, "static K{name}_FIELDS: &[FieldDesc] = &[");
        for f in &fields {
            let def = if f.ty == ReqType::StringList || !f.has_default { "None".to_string() } else { format!("Some({})", lit(&f.def)) };
            let def_list = if f.ty == ReqType::StringList && !f.def_list.is_empty() { format!("Some(K{name}_{}_DEFAULT)", f.setter) } else { "None".to_string() };
            let _ = writeln!(o, "    FieldDesc {{ name: {}, def: {def}, def_list: {def_list}, ty: {}, place: {}, required: {}, omit: {}, ctype: {}, raw: {} }}, // {}:{}, set_{}()", lit(&f.wire), type_enum(f.ty), place_enum(f.place), required(f), f.omit, lit(&f.ctype), f.raw, self.opt.source_name, f.loc.line, f.setter);
        }
        let _ = writeln!(o, "];");
        let m = if b.verb.set { b.verb.v } else { method::GET };
        let redirects = if s.redirects.set { s.redirects.v } else { 10 };
        let follow = redirects > 0;
        let auth = if s.auth.set { s.auth.v } else { 0 };
        let auth = match auth {
            2 => "AuthKind::Bearer",
            1 => "AuthKind::Basic",
            3 => "AuthKind::Digest",
            4 => "AuthKind::Any",
            _ => "AuthKind::None",
        };
        let str_of = |x: &ReqOpt<String>| lit(if x.set { &x.v } else { "" });
        let _ = writeln!(o, "static K{name}_DESC: RequestDesc = RequestDesc {{\n    id: {},\n    name: {},\n    file: {},\n    line: {},\n    method: {},\n    base: {},\n    url: {},\n    fields: K{name}_FIELDS,\n    connect_timeout_ms: {},\n    read_timeout_ms: {},\n    first_byte_timeout_ms: {},\n    stall_timeout_ms: {},\n    retry_attempts: {},\n    max_redirects: {},\n    follow_redirects: {follow},\n    use_cookies: {},\n    discard_body: {},\n    proxy: {},\n    agent: {},\n    auth: {auth},\n    auth_a: {},\n    auth_b: {},\n    tls_pins: &[{}],\n    tls_ca_pem: {},\n    tls_cleartext: {},\n    body: {},\n    body_text: {},\n    body_type: {},\n    result: {},\n    file_dir: {},\n    file_name: {},\n}};",
            lit(&b.id), lit(name), lit(&self.opt.source_name), b.loc.line, method_enum(m), str_of(&b.base), str_of(&b.url),
            if s.connect_ms.set { s.connect_ms.v } else { 15000 }, if s.read_ms.set { s.read_ms.v } else { 30000 }, if s.first_byte_ms.set { s.first_byte_ms.v } else { 0 }, if s.stall_ms.set { s.stall_ms.v } else { 0 }, if s.retry.set { s.retry.v } else { 0 }, if follow { redirects } else { 0 },
            if s.cookies.set { s.cookies.v } else { true }, b.discard.set && b.discard.v, str_of(&s.proxy), str_of(&s.agent), str_of(&s.auth_a), str_of(&s.auth_b),
            s.pins.iter().map(|p| lit(p)).collect::<Vec<_>>().join(", "), lit(if s.ca_pem.set { &s.ca_pem.v } else { "" }), s.cleartext.set && s.cleartext.v,
            body_enum(if b.body.set { b.body.v } else { 0 }), str_of(&b.body_text), str_of(&b.body_type), result_enum(b.result),
            lit(if b.result == ReqResult::File { &b.res.file_dir } else { "" }), lit(if b.result == ReqResult::File { &b.res.file_name } else { "" }));

        // the mapping
        let mut fnm = String::new();
        if maps_json(b.result) && b.url.set && b.result != ReqResult::Json {
            fnm = self.map_fn(o, b, b.res.native, &b.res.cxx, &b.res.members, b.result_loc.line);
        }
        self.map_fn.insert(name.clone(), fnm.clone());

        // the Result
        let _ = writeln!(o, "\n/// What {name} comes back with: the facts (it derefs to the Outcome) and its payload.\n#[derive(Clone, Debug, Default)]\npub struct {name}Result {{\n    pub outcome: Outcome,");
        match b.result {
            ReqResult::Text => {
                let _ = writeln!(o, "    pub text: String,");
            }
            ReqResult::Bytes => {
                let _ = writeln!(o, "    pub bytes: Vec<u8>,");
            }
            ReqResult::Json => {
                let _ = writeln!(o, "    pub json: rdil_net::json::Value,");
            }
            ReqResult::JsonObject => {
                let _ = writeln!(o, "    pub value: {},", self.type_of(b.res.native, &b.res.cxx));
            }
            ReqResult::JsonArray => {
                let _ = writeln!(o, "    pub rows: Vec<{}>,", self.type_of(b.res.native, &b.res.cxx));
            }
            ReqResult::JsonModel => {
                let _ = writeln!(o, "    pub row_count: i32,");
            }
            ReqResult::File => {
                let _ = writeln!(o, "    pub path: String,\n    pub filename: String,");
            }
            ReqResult::None => {}
        }
        let _ = writeln!(o, "}}\n\nimpl std::ops::Deref for {name}Result {{\n    type Target = Outcome;\n    fn deref(&self) -> &Outcome {{\n        &self.outcome\n    }}\n}}\n\nimpl std::ops::DerefMut for {name}Result {{\n    fn deref_mut(&mut self) -> &mut Outcome {{\n        &mut self.outcome\n    }}\n}}");

        // the class
        let _ = writeln!(o, "\n/// {name}, as {} declares it.\n#[derive(Clone, Debug)]\npub struct {name} {{\n    bag: Bag,\n}}\n\nimpl Default for {name} {{\n    fn default() -> Self {{\n        Self::new()\n    }}\n}}\n\n#[allow(non_snake_case, dead_code, unused_variables, clippy::all)]\nimpl {name} {{\n    pub fn new() -> {name} {{\n        {name} {{ bag: Bag::new(&K{name}_DESC) }}\n    }}\n\n    /// What the .req said, as static data.\n    pub fn descriptor() -> &'static RequestDesc {{\n        &K{name}_DESC\n    }}\n\n    /// The values set so far.\n    pub fn values(&self) -> &Bag {{\n        &self.bag\n    }}", self.opt.source_name);
        for (i, f) in fields.iter().enumerate() {
            let put = match f.ty {
                ReqType::StringList => format!("self.bag.put_list({i}, v)"),
                ReqType::String | ReqType::File => format!("self.bag.put({i}, v.into())"),
                ReqType::Int => format!("self.bag.put({i}, helpers::text_of_int(v))"),
                ReqType::Real => format!("self.bag.put({i}, helpers::text_of_real(v))"),
                ReqType::Bool => format!("self.bag.put({i}, helpers::text_of_bool(v))"),
            };
            let note = if required(f) { ", required" } else if f.omit { ", left out when unset" } else { "" };
            let _ = writeln!(o, "\n    /// {} {} {:?}{note}\n    pub fn set_{}(&mut self, v: {}) -> &mut {name} {{\n        {put};\n        self\n    }}", req_place_name(f.place), req_type_name(f.ty), f.wire, f.setter, param_type(f.ty));
        }
        if !b.url.set {
            let _ = writeln!(o, "}}");
            return;
        }
        let _ = writeln!(o, "\n    /// What it would send.\n    pub fn build(&self) -> Result<rdil_net::Request, (Failure, String)> {{\n        rdil_net::req::build(&K{name}_DESC, &self.bag)\n    }}");
        let drop = b.discard.set && b.discard.v;
        match b.result {
            r if maps_json(r) => {
                let pay = self.payload_of(b);
                let w = lit(&Self::result_where(b));
                let read = match b.result {
                    ReqResult::Json => "st_.value = jmap::parse(&res_.body, &mut st_.ctx);".to_string(),
                    ReqResult::JsonObject => format!("let doc_ = jmap::parse(&res_.body, &mut st_.ctx);\n                if st_.ctx.ok() && jmap::expect_object(&doc_, {w}, &mut st_.ctx) {{\n                    {fnm}(&doc_, &mut st_.value, &mut st_.ctx);\n                }}"),
                    _ => {
                        let t = self.type_of(b.res.native, &b.res.cxx);
                        format!("let doc_ = jmap::parse(&res_.body, &mut st_.ctx);\n                if st_.ctx.ok() {{\n                    match jmap::at(&doc_, {}) {{\n                        None => jmap::absent(&mut st_.ctx, {w}),\n                        Some(a_) => {{\n                            if jmap::expect_array(a_, {w}, &mut st_.ctx) {{\n                                for e_ in a_.elements() {{\n                                    let mut one_: {t} = Default::default();\n                                    if !{fnm}(e_, &mut one_, &mut st_.ctx) {{\n                                        st_.value.clear();\n                                        break;\n                                    }}\n                                    st_.value.push(one_);\n                                }}\n                            }}\n                        }}\n                    }}\n                }}", lit(&b.res.path))
                    }
                };
                let drop_line = if drop { "\n            res_.body = Vec::new();" } else { "" };
                let take = |get: &str| -> String {
                    match b.result {
                        ReqResult::Json => format!("r.json = std::mem::take(&mut {get}value);"),
                        ReqResult::JsonObject => format!("r.value = std::mem::take(&mut {get}value);"),
                        ReqResult::JsonArray => format!("r.rows = std::mem::take(&mut {get}value);"),
                        ReqResult::JsonModel => {
                            let model = b.res.model.trim();
                            let call = model.strip_suffix("()").map_or(format!("crate::{model}"), |m| format!("crate::{m}(cx)"));
                            let fill = if b.res.key.is_empty() { format!("{{\n                    use rdil_net::req::ReqModel as _;\n                    let mut m_ = {call};\n                    m_.assign(rows_);\n                }}") } else { format!("{{\n                    let mut m_ = {call};\n                    rdil_net::req::merge_model(&mut *m_, rows_, |row_| row_.{}.clone());\n                }}", b.res.key) };
                            format!("// {}:{} -- into model {:?}: here, on the frame thread.\n            if r.success {{\n                let rows_ = std::mem::take(&mut {get}value);\n                r.row_count = rows_.len() as i32;\n                {fill}\n            }}", self.opt.source_name, b.res.model_loc.line, b.res.model)
                        }
                        _ => String::new(),
                    }
                };
                let _ = writeln!(o, "\n    fn read_(res_: &mut rdil_net::Response, st_: &mut jmap::Mapped<{pay}>) {{\n        if res_.ok() {{\n                {read}\n        }}{drop_line}\n    }}");
                let _ = writeln!(o, "\n    /// Async, on the pool; the handler runs on the frame thread, exactly once.\n    pub fn send(&self, cx: &mut Cx, on_done: impl FnOnce(&mut Cx, &{name}Result) + 'static, on_progress: Option<rdil_net::ProgressHandler>) -> Handle {{\n        let st_: Arc<Mutex<jmap::Mapped<{pay}>>> = Default::default();\n        let w_ = st_.clone();\n        rdil_net::req::send(cx, &K{name}_DESC, &self.bag, move |cx, o_| {{\n            let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n            let mut g_ = st_.lock().unwrap_or_else(|p| p.into_inner());\n            jmap::apply(&mut r.outcome, &g_.ctx);\n            {}\n            drop(g_);\n            on_done(cx, &r);\n        }}, Some(Arc::new(move |res_: &mut rdil_net::Response| Self::read_(res_, &mut w_.lock().unwrap_or_else(|p| p.into_inner())))), on_progress)\n    }}", take("g_."));
                if b.result != ReqResult::JsonModel {
                    let _ = writeln!(o, "\n    /// Blocking, on the calling thread.\n    pub fn send_blocking(&self) -> {name}Result {{\n        let st_: Arc<Mutex<jmap::Mapped<{pay}>>> = Default::default();\n        let w_ = st_.clone();\n        let o_ = rdil_net::req::send_blocking(&K{name}_DESC, &self.bag, Some(Arc::new(move |res_: &mut rdil_net::Response| Self::read_(res_, &mut w_.lock().unwrap_or_else(|p| p.into_inner())))));\n        let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n        let mut g_ = st_.lock().unwrap_or_else(|p| p.into_inner());\n        jmap::apply(&mut r.outcome, &g_.ctx);\n        {}\n        drop(g_);\n        r\n    }}", take("g_."));
                }
                if b.result == ReqResult::JsonObject {
                    let t = self.type_of(b.res.native, &b.res.cxx);
                    let _ = writeln!(o, "\n    /// The same, filling an object the app already holds (on the frame thread).\n    pub fn send_into(&self, cx: &mut Cx, obj: std::rc::Rc<std::cell::RefCell<{t}>>, on_done: impl FnOnce(&mut Cx, &{name}Result) + 'static, on_progress: Option<rdil_net::ProgressHandler>) -> Handle {{\n        let st_: Arc<Mutex<jmap::Mapped<rdil_net::json::Value>>> = Default::default();\n        let w_ = st_.clone();\n        rdil_net::req::send(cx, &K{name}_DESC, &self.bag, move |cx, o_| {{\n            let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n            let g_ = st_.lock().unwrap_or_else(|p| p.into_inner());\n            jmap::apply(&mut r.outcome, &g_.ctx);\n            if r.success {{\n                let mut c_ = jmap::Ctx::default();\n                if jmap::expect_object(&g_.value, {w}, &mut c_) {{\n                    {fnm}(&g_.value, &mut obj.borrow_mut(), &mut c_);\n                }}\n                jmap::apply(&mut r.outcome, &c_);\n            }}\n            drop(g_);\n            on_done(cx, &r);\n        }}, Some(Arc::new(move |res_: &mut rdil_net::Response| {{\n            let mut g_ = w_.lock().unwrap_or_else(|p| p.into_inner());\n            if res_.ok() {{\n                g_.value = jmap::parse(&res_.body, &mut g_.ctx);\n            }}{drop_line}\n        }})), on_progress)\n    }}");
                }
            }
            ReqResult::File => {
                let _ = writeln!(o, "\n    /// Async; the bytes go straight to the file as they arrive.\n    pub fn send(&self, cx: &mut Cx, on_done: impl FnOnce(&mut Cx, &{name}Result) + 'static, on_progress: Option<rdil_net::ProgressHandler>) -> Handle {{\n        let st_: Arc<Mutex<helpers::Fetched>> = Default::default();\n        let w_ = st_.clone();\n        rdil_net::req::send(cx, &K{name}_DESC, &self.bag, move |cx, o_| {{\n            let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n            let f_ = std::mem::take(&mut *st_.lock().unwrap_or_else(|p| p.into_inner()));\n            helpers::apply_file(&mut r.outcome, &f_);\n            r.path = f_.path;\n            r.filename = f_.filename;\n            on_done(cx, &r);\n        }}, Some(Arc::new(move |res_: &mut rdil_net::Response| *w_.lock().unwrap_or_else(|p| p.into_inner()) = helpers::take_file(res_))), on_progress)\n    }}\n\n    /// Blocking, on the calling thread.\n    pub fn send_blocking(&self) -> {name}Result {{\n        let st_: Arc<Mutex<helpers::Fetched>> = Default::default();\n        let w_ = st_.clone();\n        let o_ = rdil_net::req::send_blocking(&K{name}_DESC, &self.bag, Some(Arc::new(move |res_: &mut rdil_net::Response| *w_.lock().unwrap_or_else(|p| p.into_inner()) = helpers::take_file(res_))));\n        let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n        let f_ = std::mem::take(&mut *st_.lock().unwrap_or_else(|p| p.into_inner()));\n        helpers::apply_file(&mut r.outcome, &f_);\n        r.path = f_.path;\n        r.filename = f_.filename;\n        r\n    }}");
            }
            _ => {
                let payload = match b.result {
                    ReqResult::Text => format!("r.text = String::from_utf8_lossy(&helpers::take_body(&mut r.outcome, {drop})).into_owned();"),
                    ReqResult::Bytes => format!("r.bytes = helpers::take_body(&mut r.outcome, {drop});"),
                    _ if drop => "r.outcome.body.clear();".to_string(),
                    _ => String::new(),
                };
                let _ = writeln!(o, "\n    /// Async, on the pool; the handler runs on the frame thread, exactly once.\n    pub fn send(&self, cx: &mut Cx, on_done: impl FnOnce(&mut Cx, &{name}Result) + 'static, on_progress: Option<rdil_net::ProgressHandler>) -> Handle {{\n        rdil_net::req::send(cx, &K{name}_DESC, &self.bag, move |cx, o_| {{\n            let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n            {payload}\n            on_done(cx, &r);\n        }}, None, on_progress)\n    }}\n\n    /// Blocking, on the calling thread.\n    pub fn send_blocking(&self) -> {name}Result {{\n        let o_ = rdil_net::req::send_blocking(&K{name}_DESC, &self.bag, None);\n        let mut r = {name}Result {{ outcome: o_, ..Default::default() }};\n        {payload}\n        r\n    }}");
            }
        }
        let _ = writeln!(o, "}}");
    }

    fn run(mut self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "// Generated by rdilc from {} -- do not edit.\n//\n// One struct per request block, with the descriptor it was compiled to.\n\n#[allow(unused_imports)]\nuse rdil_net::req::{{helpers, map as jmap, AuthKind, Bag, BodyKind, FieldDesc, FieldType, Failure, Outcome, Place, RequestDesc, ResultKind}};\n#[allow(unused_imports)]\nuse rdil_net::{{Handle, Method}};\n#[allow(unused_imports)]\nuse rdil_ui::Cx;\n#[allow(unused_imports)]\nuse std::sync::{{Arc, Mutex}};", self.opt.source_name);
        for nb in &self.f.natives {
            let _ = writeln!(o, "\n// {}:{}\n{}", self.opt.source_name, nb.line, nb.text);
        }
        self.owned_structs(&mut o);
        for b in &self.f.blocks.clone() {
            self.block(&mut o, b);
        }
        let _ = writeln!(o, "\n/// Every block of {}, for the registry (make_request by id).\npub fn dil_register_requests() {{\n    rdil_net::req::register_requests(&[{}]);\n}}", self.opt.source_name, self.f.blocks.iter().map(|b| format!("&K{}_DESC", b.name)).collect::<Vec<_>>().join(", "));
        o
    }
}

/// The Rust a resolved .req compiles to.
pub fn req_emit_rust(f: &ReqFile, opt: &ReqEmitOptions) -> String {
    Emitter { f, opt, owned: Vec::new(), fns: 0, map_fn: Default::default() }.run()
}
