//! A struct to JSON and back, by its fields' names (DIL's `dil::json::write` and `read`,
//! dil_json_struct.h), with nothing written per struct.
//!
//! ```text
//! struct Contact { name: string, phone: string, tags: list<string>, kind: Kind }   // in a .dil
//!
//! let text = json_struct::write(&contact).dump();   // {"name":"Ada","phone":"555","tags":["a"],"kind":"Friend"}
//!
//! let mut back = Contact::default();
//! if let Ok(j) = rdil_json::parse(&text) {
//!     let all_fit = json_struct::read(&j, &mut back);
//! }
//! let mut all: Vec<Contact> = Vec::new();            // a list of them is an array
//! json_struct::read(j.get("contacts"), &mut all);
//! ```
//!
//! In place of a `j.get("name").to_string_or("")` and an `o.set("name", ...)` per field,
//! in two functions that must be kept in step with the struct.
//!
//! What is written:
//!
//! | type | as |
//! |---|---|
//! | int, real, bool, string | a number, true/false, a string |
//! | an enum of a .dil | its value's name (`"Friend"`) |
//! | color | `"#aarrggbb"` |
//! | `list<T>` | an array |
//! | `map<string, T>` | an object |
//! | a struct | an object, a member for each field, in the struct's order |
//!
//! Reading is lenient about what is missing and strict about what is wrong: a member that
//! is not there (or is null) leaves its field as it is -- so read into a `default()` for
//! the defaults, or into a loaded value to lay new ones over it -- and a member of the
//! wrong kind (a string where a number goes, an unknown enum name) leaves its field too,
//! and `read` answers false once everything else has been read. A list is replaced, not
//! added to. Members the struct has no field for are ignored.
//!
//! rdilc writes the [`JsonValue`] of every struct and enum a .dil declares whose fields
//! are all of the kinds above (one with a `point`, a `font` or an `image` in it has none).
//! A struct of the app's own Rust joins with [`json_fields!`](crate::json_fields):
//!
//! ```text
//! #[derive(Default)]
//! struct Server { host: String, port: i32 }
//! rdil_ui::json_fields!(Server { host, port });
//! ```
//!
//! The cost: one small function pair for each struct, which the linker drops for a struct
//! nobody reads or writes this way.

use crate::values::Color;
use rdil_json::Value as Json;
use std::collections::BTreeMap;

/// A value that JSON has a place for.
pub trait JsonValue {
    fn json_write(&self) -> Json;
    /// False when `j` is not the kind of value this is read from, or something inside it
    /// was not: what did fit has been read all the same, and the rest is as it was.
    fn json_read(&mut self, j: &Json) -> bool;
}

/// `v` as a JSON value.
pub fn write<T: JsonValue + ?Sized>(v: &T) -> Json {
    v.json_write()
}

/// `out` from the JSON value `j`: see [`JsonValue::json_read`].
pub fn read<T: JsonValue + ?Sized>(j: &Json, out: &mut T) -> bool {
    out.json_read(j)
}

/// One field of a struct being read (what rdilc's and `json_fields!`'s `json_read` call):
/// a member that is missing or null leaves the field; one that does not fit clears `ok`.
pub fn read_field<T: JsonValue>(j: &Json, name: &str, field: &mut T, ok: &mut bool) {
    let member = j.get(name);
    if !member.is_null() && !field.json_read(member) {
        *ok = false;
    }
}

macro_rules! whole_number {
    ($($t:ty),*) => {$(
        impl JsonValue for $t {
            fn json_write(&self) -> Json {
                Json::from(*self)
            }
            fn json_read(&mut self, j: &Json) -> bool {
                if !j.is_number() {
                    return false;
                }
                // (a number too big for the field stops at the field's end)
                let v = j.to_int(0);
                *self = <$t>::try_from(v).unwrap_or(if v < 0 { <$t>::MIN } else { <$t>::MAX });
                true
            }
        }
    )*};
}
whole_number!(i32, i64, u32, u64, usize);

impl JsonValue for f64 {
    fn json_write(&self) -> Json {
        Json::Double(*self)
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_number() {
            return false;
        }
        *self = j.to_double(0.0);
        true
    }
}

impl JsonValue for f32 {
    fn json_write(&self) -> Json {
        Json::Double(f64::from(*self))
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_number() {
            return false;
        }
        *self = j.to_double(0.0) as f32;
        true
    }
}

impl JsonValue for bool {
    fn json_write(&self) -> Json {
        Json::Bool(*self)
    }
    fn json_read(&mut self, j: &Json) -> bool {
        // (1 for true is a thing that happens)
        if !j.is_bool() && !j.is_number() {
            return false;
        }
        *self = j.to_bool(false);
        true
    }
}

impl JsonValue for String {
    fn json_write(&self) -> Json {
        Json::String(self.clone())
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_string() {
            return false;
        }
        self.clear();
        self.push_str(j.str());
        true
    }
}

impl JsonValue for Color {
    /// Packed 0xAABBGGRR; written as a .dil writes one, alpha first.
    fn json_write(&self) -> Json {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(9);
        s.push('#');
        for b in [(self.v >> 24) as u8, self.v as u8, (self.v >> 8) as u8, (self.v >> 16) as u8] {
            s.push(HEX[usize::from(b >> 4)] as char);
            s.push(HEX[usize::from(b & 15)] as char);
        }
        Json::String(s)
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_string() {
            return false;
        }
        match crate::canvas::color_from_string(j.str(), crate::canvas::HexOrder::ArgbFirst) {
            Some(c) => {
                *self = c;
                true
            }
            None => false,
        }
    }
}

impl<T: JsonValue + Default> JsonValue for Vec<T> {
    fn json_write(&self) -> Json {
        Json::Array(self.iter().map(JsonValue::json_write).collect())
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_array() {
            return false;
        }
        let mut ok = true;
        self.clear();
        self.reserve(j.size());
        for e in j.elements() {
            let mut item = T::default();
            ok &= item.json_read(e);
            self.push(item);
        }
        ok
    }
}

impl<T: JsonValue + Default> JsonValue for BTreeMap<String, T> {
    fn json_write(&self) -> Json {
        Json::Object(self.iter().map(|(k, v)| (k.clone(), v.json_write())).collect())
    }
    fn json_read(&mut self, j: &Json) -> bool {
        if !j.is_object() {
            return false;
        }
        let mut ok = true;
        self.clear();
        for (k, v) in j.members() {
            let mut item = T::default();
            ok &= item.json_read(v);
            self.insert(k.clone(), item);
        }
        ok
    }
}

/// [`JsonValue`] for a struct of the app's own, by the fields named: each is written
/// under its own name, and must itself be a `JsonValue`.
///
/// ```text
/// rdil_ui::json_fields!(Server { host, port });
/// rdil_ui::json_fields!(Server { host, port as "tcpPort" });   // another name in the JSON
/// ```
#[macro_export]
macro_rules! json_fields {
    ($t:ty { $($f:ident $(as $name:literal)?),* $(,)? }) => {
        impl $crate::json_struct::JsonValue for $t {
            fn json_write(&self) -> $crate::generated::json::Value {
                let mut o = $crate::generated::json::object();
                $( o.set($crate::json_fields!(@name $f $($name)?), $crate::json_struct::JsonValue::json_write(&self.$f)); )*
                o
            }
            fn json_read(&mut self, j: &$crate::generated::json::Value) -> bool {
                if !j.is_object() {
                    return false;
                }
                let mut ok = true;
                $( $crate::json_struct::read_field(j, $crate::json_fields!(@name $f $($name)?), &mut self.$f, &mut ok); )*
                ok
            }
        }
    };
    (@name $f:ident) => { stringify!($f) };
    (@name $f:ident $name:literal) => { $name };
}
