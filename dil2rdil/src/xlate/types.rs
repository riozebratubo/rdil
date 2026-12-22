//! Types: C++'s (as libclang spells them, canonical) and Rust's (as rdil's sources write
//! them) brought to one model, [`T`], which the translator coerces between.

use crate::index::{Index, split_top};

#[derive(Clone, Debug, PartialEq)]
pub enum T {
    Unit,
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    Char,
    String,
    /// &str
    Str,
    Vec(Box<T>),
    BTreeMap(Box<T>, Box<T>),
    HashMap(Box<T>, Box<T>),
    BTreeSet(Box<T>),
    Boxed(Box<T>),
    Opt(Box<T>),
    /// Rc<RefCell<T>>: C++'s shared_ptr<T>
    Shared(Box<T>),
    /// `Option<ModelId<Row>>`: DIL's `dil::Model<Row>*` (D78)
    ModelPtr(Box<T>),
    /// `rdil_ui::model::AppRows<'_, Row>`: DIL's `dil::VecModel<Row>` an app keeps (D78)
    ModelRows(Box<T>),
    /// a Rust path: rdil_net::Response, crate::app::State
    Named(String),
    /// `&mut <Comp>Native<'_>`: a component's native view (the component's type name and
    /// its generated module)
    View(String, String),
    /// `<Comp>Me`: the component, reached later
    Me(String, String),
    Ref(Box<T>),
    RefMut(Box<T>),
    /// a closure: its parameters and what it gives back
    Fn(Vec<T>, Box<T>),
    Cx,
    /// an integer or float literal that takes the type it is wanted as
    IntLit,
    FloatLit,
    /// a string literal: &'static str, or a String where one is wanted
    StrLit,
    Unknown(String),
}

impl T {
    pub fn is_int(&self) -> bool {
        matches!(self, T::I8 | T::I16 | T::I32 | T::I64 | T::U8 | T::U16 | T::U32 | T::U64 | T::Usize | T::IntLit)
    }

    pub fn is_float(&self) -> bool {
        matches!(self, T::F32 | T::F64 | T::FloatLit)
    }

    pub fn is_num(&self) -> bool {
        self.is_int() || self.is_float()
    }

    pub fn is_copy(&self) -> bool {
        self.is_num() || matches!(self, T::Bool | T::Char | T::Unit | T::Me(..) | T::Str | T::StrLit | T::Ref(_) | T::ModelPtr(_))
    }

    /// Without references.
    pub fn base(&self) -> &T {
        match self {
            T::Ref(t) | T::RefMut(t) => t.base(),
            t => t,
        }
    }

    pub fn known(&self) -> bool {
        match self {
            T::Unknown(_) => false,
            T::Vec(t) | T::BTreeSet(t) | T::Boxed(t) | T::Opt(t) | T::Shared(t) | T::Ref(t) | T::RefMut(t) | T::ModelPtr(t) | T::ModelRows(t) => t.known(),
            T::BTreeMap(a, b) | T::HashMap(a, b) => a.known() && b.known(),
            T::Fn(p, r) => p.iter().all(T::known) && r.known(),
            _ => true,
        }
    }

    /// The Rust spelling.
    pub fn rust(&self) -> String {
        match self {
            T::Unit => "()".into(),
            T::Bool => "bool".into(),
            T::I8 => "i8".into(),
            T::I16 => "i16".into(),
            T::I32 | T::IntLit => "i32".into(),
            T::I64 => "i64".into(),
            T::U8 => "u8".into(),
            T::U16 => "u16".into(),
            T::U32 => "u32".into(),
            T::U64 => "u64".into(),
            T::Usize => "usize".into(),
            T::F32 => "f32".into(),
            T::F64 | T::FloatLit => "f64".into(),
            T::Char => "char".into(),
            T::String => "String".into(),
            T::Str | T::StrLit => "&str".into(),
            T::Vec(t) => format!("Vec<{}>", t.rust()),
            T::BTreeMap(k, v) => format!("std::collections::BTreeMap<{}, {}>", k.rust(), v.rust()),
            T::HashMap(k, v) => format!("std::collections::HashMap<{}, {}>", k.rust(), v.rust()),
            T::BTreeSet(t) => format!("std::collections::BTreeSet<{}>", t.rust()),
            T::Boxed(t) => format!("Box<{}>", t.rust()),
            T::Opt(t) => format!("Option<{}>", t.rust()),
            T::Shared(t) => format!("std::rc::Rc<std::cell::RefCell<{}>>", t.rust()),
            T::ModelPtr(t) => format!("Option<rdil_ui::model::ModelId<{}>>", t.rust()),
            T::ModelRows(t) => format!("rdil_ui::model::AppRows<'_, {}>", t.rust()),
            T::Named(p) => p.clone(),
            T::View(c, m) => format!("&mut crate::{m}::{c}Native<'_>"),
            T::Me(c, m) => format!("crate::{m}::{c}Me"),
            T::Ref(t) => match &**t {
                T::String => "&str".into(),
                t => format!("&{}", t.rust()),
            },
            T::RefMut(t) => format!("&mut {}", t.rust()),
            T::Fn(p, r) => {
                let ps: Vec<String> = p.iter().map(T::rust).collect();
                let r = if **r == T::Unit { String::new() } else { format!(" -> {}", r.rust()) };
                format!("Box<dyn FnMut({}){r}>", ps.join(", "))
            }
            T::Cx => "&mut rdil_ui::Cx".into(),
            T::Unknown(s) => format!("/* {s} */ ()"),
        }
    }

    /// A value of it nothing wrote: C++'s value-initialised member.
    pub fn default_value(&self) -> String {
        match self {
            T::Bool => "false".into(),
            T::String => "String::new()".into(),
            t if t.is_float() => "0.0".into(),
            t if t.is_int() => "0".into(),
            T::Fn(ps, ret) => {
                let us: Vec<&str> = ps.iter().map(|_| "_").collect();
                format!("Box::new(|{}| {})", us.join(", "), if **ret == T::Unit { "{}".to_string() } else { ret.default_value() })
            }
            _ => "Default::default()".into(),
        }
    }
}

/// C++'s template arguments of a spelled type: `std::vector<int, std::allocator<int>>` ->
/// ["int", "std::allocator<int>"].
fn args_of(s: &str) -> Vec<String> {
    let Some(open) = s.find('<') else { return Vec::new() };
    let inner = &s[open + 1..s.rfind('>').unwrap_or(s.len())];
    split_top(inner)
}

/// What the translator knows of a C++ type: its spelling (`ty`, to tell `size_t` from
/// `unsigned long long`) and its canonical spelling.
pub struct CxxTypes<'a> {
    pub index: &'a Index,
    /// C++ namespace of the app's generated classes ("ui")
    pub ui_ns: String,
    /// (C++ name in that namespace, its component/struct name, its generated module)
    pub ui_types: Vec<(String, String)>,
    /// the app's own C++ types: qualified C++ name -> Rust path
    pub app_types: Vec<(String, String)>,
}

impl CxxTypes<'_> {
    /// `ty` as written (sugared) and `canon`. A C++ reference becomes Ref/RefMut, which
    /// the caller may strip.
    pub fn of(&self, ty: &str, canon: &str) -> T {
        let c = canon.trim();
        let (c, refk) = if let Some(x) = c.strip_suffix("&&") {
            (x.trim(), 0)
        } else if let Some(x) = c.strip_suffix('&') {
            (x.trim(), if x.trim().starts_with("const ") || x.trim().ends_with(" const") { 1 } else { 2 })
        } else {
            (c, 0)
        };
        let s = ty.trim().trim_end_matches('&').trim().trim_start_matches("const ").trim();
        let base = self.value(s, c.trim_start_matches("const ").trim());
        // (an app's model is reached the same way held or referred to)
        if let T::ModelRows(_) = base {
            return base;
        }
        match refk {
            1 => T::Ref(Box::new(base)),
            2 => T::RefMut(Box::new(base)),
            _ => base,
        }
    }

    fn value(&self, sugar: &str, c: &str) -> T {
        // sugar first: the typedefs C++ apps use for sizes
        match sugar {
            "size_t" | "std::size_t" => return T::Usize,
            "int64_t" | "std::int64_t" => return T::I64,
            "uint64_t" | "std::uint64_t" => return T::U64,
            "int32_t" | "std::int32_t" => return T::I32,
            "uint32_t" | "std::uint32_t" => return T::U32,
            "uint8_t" | "std::uint8_t" => return T::U8,
            "int16_t" | "std::int16_t" => return T::I16,
            "uint16_t" | "std::uint16_t" => return T::U16,
            "int8_t" | "std::int8_t" => return T::I8,
            _ => {}
        }
        match c {
            "void" => return T::Unit,
            "bool" => return T::Bool,
            "char" | "signed char" => return T::I8,
            "unsigned char" => return T::U8,
            "short" => return T::I16,
            "unsigned short" => return T::U16,
            "int" | "long" => return T::I32,
            "unsigned int" | "unsigned long" => return T::U32,
            "long long" => return T::I64,
            "unsigned long long" => return T::U64,
            "float" => return T::F32,
            "double" | "long double" => return T::F64,
            "const char *" | "const char *const" | "char *" | "char *const" => return T::Str,
            _ => {}
        }
        // a char buffer (`char buf[64]`, filled by snprintf): a String
        if c.starts_with("char [") || c.starts_with("char[") {
            return T::String;
        }
        // DIL's models (D78)
        let unptr = c.trim_end_matches("const").trim().trim_end_matches('*').trim();
        if c.trim_end_matches("const").trim().ends_with('*') && (unptr.starts_with("dil::Model<") || unptr.starts_with("dil::VecModel<")) {
            let a = args_of(unptr);
            return T::ModelPtr(Box::new(a.first().map(|x| self.value(x, x)).unwrap_or(T::Unknown("?".into()))));
        }
        if c.starts_with("dil::VecModel<") {
            let a = args_of(c);
            return T::ModelRows(Box::new(a.first().map(|x| self.value(x, x)).unwrap_or(T::Unknown("?".into()))));
        }
        if c.starts_with("std::basic_string<char") || c == "std::string" {
            return T::String;
        }
        if c.starts_with("std::basic_string_view<char") {
            return T::Str;
        }
        let a = args_of(c);
        let arg = |i: usize| a.get(i).map(|x| self.value(x, x)).unwrap_or(T::Unknown("?".into()));
        if c.starts_with("std::vector<") {
            return T::Vec(Box::new(arg(0)));
        }
        if c.starts_with("std::map<") {
            return T::BTreeMap(Box::new(arg(0)), Box::new(arg(1)));
        }
        if c.starts_with("std::unordered_map<") {
            return T::HashMap(Box::new(arg(0)), Box::new(arg(1)));
        }
        if c.starts_with("std::set<") {
            return T::BTreeSet(Box::new(arg(0)));
        }
        if c.starts_with("std::unique_ptr<") {
            return T::Boxed(Box::new(arg(0)));
        }
        if c.starts_with("std::optional<") {
            return T::Opt(Box::new(arg(0)));
        }
        if c.starts_with("std::shared_ptr<") {
            return T::Shared(Box::new(arg(0)));
        }
        if c.starts_with("std::function<") {
            // std::function<R (A, B)>
            let inner = &c["std::function<".len()..c.rfind('>').unwrap_or(c.len())];
            if let Some(open) = inner.find('(') {
                let ret = self.value(inner[..open].trim(), inner[..open].trim());
                let ps: Vec<T> = split_top(&inner[open + 1..inner.rfind(')').unwrap_or(inner.len())]).iter().filter(|p| *p != "void").map(|p| self.of(p, p)).collect();
                return T::Fn(ps, Box::new(ret));
            }
        }
        let bare = c.trim_start_matches("struct ").trim_start_matches("class ").trim_start_matches("enum ");
        // the app's generated types (ui::Fetch, ui::Slide)
        if let Some(rest) = bare.strip_prefix(&format!("{}::", self.ui_ns))
            && let Some((name, module)) = self.ui_types.iter().find(|(n, _)| n == rest)
        {
            return T::Named(format!("crate::{module}::{name}"));
        }
        if let Some((_, p)) = self.app_types.iter().find(|(q, _)| q == bare) {
            return T::Named(p.clone());
        }
        // dil:: types: their rdil twin when rdil has one by that name
        if let Some(rest) = bare.strip_prefix("dil::")
            && let Some(p) = self.rdil_type(rest)
        {
            return T::Named(p);
        }
        T::Unknown(c.to_string())
    }

    /// `net::Response` -> `rdil_net::Response` (or wherever rdil keeps it).
    pub fn rdil_type(&self, dil_path: &str) -> Option<String> {
        let parts: Vec<&str> = dil_path.split("::").collect();
        let name = parts.last()?;
        for cand in crate::xlate::names::rdil_paths(&parts) {
            if self.index.types.contains_key(&cand) {
                return Some(cand);
            }
        }
        // a type of rdil-ui's (dil::Model etc.)
        let ui = format!("rdil_ui::{name}");
        self.index.types.contains_key(&ui).then_some(ui)
    }
}

/// A Rust type as rdil's sources write it, in the model; `Self` and generics unknown.
pub fn of_rust(ty: &str, self_ty: &str, krate: &str, index: &Index) -> T {
    let t = ty.trim();
    if let Some(r) = t.strip_prefix("&mut ") {
        if r.trim() == "Cx" || r.trim().ends_with("::Cx") {
            return T::Cx;
        }
        return T::RefMut(Box::new(of_rust(r, self_ty, krate, index)));
    }
    if let Some(r) = t.strip_prefix('&') {
        let r = r.trim_start_matches("'static ").trim_start_matches("'a ").trim();
        if r == "Cx" || r.ends_with("::Cx") {
            return T::Cx;
        }
        if r == "str" {
            return T::Str;
        }
        if r == "[u8]" {
            return T::Ref(Box::new(T::Vec(Box::new(T::U8))));
        }
        return T::Ref(Box::new(of_rust(r, self_ty, krate, index)));
    }
    match t {
        "()" | "" => return T::Unit,
        "bool" => return T::Bool,
        "i8" => return T::I8,
        "i16" => return T::I16,
        "i32" => return T::I32,
        "i64" => return T::I64,
        "u8" => return T::U8,
        "u16" => return T::U16,
        "u32" => return T::U32,
        "u64" => return T::U64,
        "usize" => return T::Usize,
        "f32" => return T::F32,
        "f64" => return T::F64,
        "char" => return T::Char,
        "String" => return T::String,
        "impl Into<String>" | "impl AsRef<str>" => return T::Str,
        _ => {}
    }
    if t.starts_with("impl FnOnce(") || t.starts_with("impl FnMut(") || t.starts_with("impl Fn(") || t.starts_with("Box<dyn Fn") {
        let open = t.find('(').unwrap_or(0);
        let close = crate::xlate::names::matching_paren(t, open);
        let ps: Vec<T> = split_top(&t[open + 1..close]).iter().map(|p| of_rust(p, self_ty, krate, index)).collect();
        let rest = &t[close + 1..];
        let ret = rest.split_once("->").map(|(_, r)| r.split('+').next().unwrap_or("").trim().trim_end_matches('>').to_string()).unwrap_or_default();
        return T::Fn(ps, Box::new(of_rust(&ret, self_ty, krate, index)));
    }
    let a = args_of(t);
    let arg = |i: usize| a.get(i).map(|x| of_rust(x, self_ty, krate, index)).unwrap_or(T::Unknown("?".into()));
    if t.starts_with("Vec<") {
        return T::Vec(Box::new(arg(0)));
    }
    if t.starts_with("Option<") {
        return T::Opt(Box::new(arg(0)));
    }
    if t.starts_with("Box<") {
        return T::Boxed(Box::new(arg(0)));
    }
    if t == "Self" {
        return T::Named(self_ty.to_string());
    }
    // a plain name: a type of this crate's, or a path
    let name = t.split('<').next().unwrap_or(t).trim();
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':') && !name.is_empty() {
        if name.contains("::") {
            let p = name.replace("crate::", &format!("{krate}::"));
            return T::Named(p);
        }
        // the same crate's: find it under the crate
        let pre = format!("{krate}::");
        let mut hits: Vec<&String> = index.types.keys().filter(|k| k.starts_with(&pre) && k.rsplit("::").next() == Some(name)).collect();
        hits.sort_by_key(|k| k.matches("::").count());
        if let Some(h) = hits.first() {
            return T::Named((*h).clone());
        }
        if name == "Cx" {
            return T::Cx;
        }
        if let Some(k) = index.types.keys().find(|k| k.starts_with("rdil_ui::") && k.rsplit("::").next() == Some(name)) {
            return T::Named(k.clone());
        }
    }
    T::Unknown(t.to_string())
}
