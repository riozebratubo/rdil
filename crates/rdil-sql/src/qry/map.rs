//! A row's columns into the app's types, and their values into binds (DIL's `qry::map`,
//! by traits where DIL's picks by SFINAE: DECISIONS D74, "A .qry's rows go into the app's
//! types by field, and by name through a trait").
//!
//! - [`FromCell`]: what a column is read into (numbers, bool, String, bytes, an enum that
//!   is [`SqlEnum`], and an Option of one, NULL leaving it None);
//! - [`ToBind`]: what a member is bound as;
//! - [`Entity`]: a struct whose fields are set and read by column name, for `map natural`
//!   and a guess. [`crate::entity!`] implements it.

use super::Bind;
use crate::{Statement, Type};

/// One column of the current row.
#[derive(Clone, Copy)]
pub struct Cell<'s> {
    st: &'s Statement,
    col: i32,
}

impl<'s> Cell<'s> {
    pub fn new(st: &'s Statement, col: i32) -> Cell<'s> {
        Cell { st, col }
    }
    pub fn null(&self) -> bool {
        self.st.is_null(self.col)
    }
    pub fn ty(&self) -> Type {
        self.st.column_type(self.col)
    }
    pub fn int64(&self) -> i64 {
        self.st.int64(self.col)
    }
    pub fn real(&self) -> f64 {
        self.st.real(self.col)
    }
    pub fn string(&self) -> String {
        self.st.string(self.col)
    }
    pub fn blob(&self) -> Vec<u8> {
        self.st.blob(self.col)
    }
}

/// An enum the database holds as its number or its name. rdilc writes it for a .qry's
/// own enums; an app's enum used in an entity implements it itself.
pub trait SqlEnum: Sized + Copy + Default {
    fn to_int(self) -> i64;
    fn from_int(v: i64) -> Self;
    fn name_of(self) -> &'static str;
    fn from_name(s: &str) -> Option<Self>;
}

/// What a column is read into.
pub trait FromCell: Sized {
    /// The value of a cell that is not NULL.
    fn from_cell(c: &Cell) -> Self;
    /// A NULL cell: the type's own default (None for an Option).
    fn from_null() -> Self;
    fn read(c: &Cell) -> Self {
        if c.null() { Self::from_null() } else { Self::from_cell(c) }
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl FromCell for $t {
            fn from_cell(c: &Cell) -> Self {
                c.int64() as $t
            }
            fn from_null() -> Self {
                0 as $t
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl FromCell for f64 {
    fn from_cell(c: &Cell) -> Self {
        c.real()
    }
    fn from_null() -> Self {
        0.0
    }
}
impl FromCell for f32 {
    fn from_cell(c: &Cell) -> Self {
        c.real() as f32
    }
    fn from_null() -> Self {
        0.0
    }
}
impl FromCell for bool {
    fn from_cell(c: &Cell) -> Self {
        c.int64() != 0
    }
    fn from_null() -> Self {
        false
    }
}
impl FromCell for String {
    fn from_cell(c: &Cell) -> Self {
        c.string()
    }
    fn from_null() -> Self {
        String::new()
    }
}
impl FromCell for Vec<u8> {
    fn from_cell(c: &Cell) -> Self {
        c.blob()
    }
    fn from_null() -> Self {
        Vec::new()
    }
}
impl<T: FromCell> FromCell for Option<T> {
    fn from_cell(c: &Cell) -> Self {
        Some(T::from_cell(c))
    }
    fn from_null() -> Self {
        None
    }
}

/// An enum column: its name when the cell is text (an unknown name: the zero value),
/// else its number.
pub fn read_enum<E: SqlEnum>(c: &Cell) -> E {
    if c.null() {
        return E::default();
    }
    if c.ty() == Type::Text {
        return E::from_name(&c.string()).unwrap_or_default();
    }
    E::from_int(c.int64())
}

/// The column into `out`: NULL gives `on_null` when there is one, else the type's
/// default.
pub fn read_into<T: FromCell>(out: &mut T, c: &Cell, on_null: Option<T>) {
    *out = match (c.null(), on_null) {
        (true, Some(v)) => v,
        _ => T::read(c),
    };
}

/// What a member is bound as.
pub trait ToBind {
    /// `as_text`: written as text where the column is (a number as its digits).
    fn to_bind(&self, as_text: bool) -> Bind;
    /// For a TEXT column: an enum as its name, a number as text.
    fn to_bind_text(&self) -> Bind {
        self.to_bind(true)
    }
    /// For a column whose enum is written as its name (and anything else as itself).
    fn to_bind_text_enum(&self) -> Bind {
        self.to_bind(false)
    }
    /// Whether it holds its default (what `omit` leaves out).
    fn is_default(&self) -> bool;
}

macro_rules! to_int {
    ($($t:ty),*) => {$(
        impl ToBind for $t {
            fn to_bind(&self, as_text: bool) -> Bind {
                if as_text { Bind::Text((*self as i64).to_string()) } else { Bind::Int(*self as i64) }
            }
            fn is_default(&self) -> bool {
                *self == 0
            }
        }
    )*};
}
to_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl ToBind for f64 {
    fn to_bind(&self, as_text: bool) -> Bind {
        if as_text { Bind::Text(super::real_text(*self)) } else { Bind::Real(*self) }
    }
    fn is_default(&self) -> bool {
        *self == 0.0
    }
}
impl ToBind for f32 {
    fn to_bind(&self, as_text: bool) -> Bind {
        (*self as f64).to_bind(as_text)
    }
    fn is_default(&self) -> bool {
        *self == 0.0
    }
}
impl ToBind for bool {
    fn to_bind(&self, _: bool) -> Bind {
        Bind::Int(*self as i64)
    }
    fn is_default(&self) -> bool {
        !*self
    }
}
impl ToBind for String {
    fn to_bind(&self, _: bool) -> Bind {
        Bind::Text(self.clone())
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}
impl ToBind for str {
    fn to_bind(&self, _: bool) -> Bind {
        Bind::Text(self.to_string())
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}
impl ToBind for Vec<u8> {
    fn to_bind(&self, _: bool) -> Bind {
        Bind::Blob(self.clone())
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}
impl<T: ToBind> ToBind for Option<T> {
    fn to_bind(&self, as_text: bool) -> Bind {
        self.as_ref().map_or(Bind::Null, |v| v.to_bind(as_text))
    }
    fn to_bind_text(&self) -> Bind {
        self.as_ref().map_or(Bind::Null, |v| v.to_bind_text())
    }
    fn to_bind_text_enum(&self) -> Bind {
        self.as_ref().map_or(Bind::Null, |v| v.to_bind_text_enum())
    }
    fn is_default(&self) -> bool {
        self.is_none()
    }
}

/// An enum's bind: its number, or its name for a TEXT column.
pub fn enum_bind<E: SqlEnum>(v: E, as_name: bool) -> Bind {
    if as_name { Bind::Text(v.name_of().to_string()) } else { Bind::Int(v.to_int()) }
}

/// Whether a member holds the `on null` value (or nothing): then it is written as NULL.
pub fn matches_null<V: PartialEq>(v: &V, lit: &V) -> bool {
    v == lit
}

/// A struct whose members are set and read by column name: what `map natural` and a
/// guess pair by. `put` answers false when the struct has no member of that name (the
/// column is left out, as DIL's DIL_QRY_PUT_MAYBE); `get` None likewise.
pub trait Entity {
    fn put(&mut self, name: &str, c: &Cell) -> bool;
    /// The member as a bind; `text_enum`: the column is TEXT, an enum goes by its name.
    fn get(&self, name: &str, text_enum: bool) -> Option<Bind>;
    /// Whether the member holds its default (for `omit`); false for a name it lacks.
    fn get_is_default(&self, name: &str) -> bool {
        let _ = name;
        false
    }
    /// A new rowid into the member of that name (false when there is none).
    fn put_int(&mut self, name: &str, v: i64) -> bool {
        let _ = (name, v);
        false
    }
}

/// Declares a struct whose fields a .qry fills by column name (implementing
/// [`Entity`]), the way an app writes its row types:
///
/// ```ignore
/// rdil_sql::entity! {
///     #[derive(Clone, Debug, Default, PartialEq)]
///     pub struct Post { pub id: i64, pub title: String, pub score: Option<f64> }
/// }
/// ```
///
/// A field's column name is its own name, compared without regard to case. Every field
/// type is one a column reads into ([`FromCell`] + [`ToBind`]).
#[macro_export]
macro_rules! entity {
    ($(#[$m:meta])* $vis:vis struct $name:ident { $($(#[$fm:meta])* $fvis:vis $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$m])* $vis struct $name { $($(#[$fm])* $fvis $field: $ty),* }
        impl $crate::qry::map::Entity for $name {
            fn put(&mut self, name: &str, c: &$crate::qry::map::Cell) -> bool {
                #[allow(unused_imports)]
                use $crate::qry::map::{ProbeFallback as _, ProbeSpec as _};
                $(if name.eq_ignore_ascii_case(stringify!($field)) {
                    return match (&&$crate::qry::map::Probe::<$ty>::new()).read_cell(c) {
                        Some(v) => {
                            self.$field = v;
                            true
                        }
                        None => false,
                    };
                })*
                let _ = c;
                false
            }
            fn get(&self, name: &str, text_enum: bool) -> Option<$crate::qry::Bind> {
                #[allow(unused_imports)]
                use $crate::qry::map::{ProbeFallback as _, ProbeSpec as _};
                $(if name.eq_ignore_ascii_case(stringify!($field)) {
                    return (&&$crate::qry::map::Probe::<$ty>::new()).bind_of(&self.$field, text_enum);
                })*
                let _ = text_enum;
                None
            }
            fn get_is_default(&self, name: &str) -> bool {
                #[allow(unused_imports)]
                use $crate::qry::map::{ProbeFallback as _, ProbeSpec as _};
                $(if name.eq_ignore_ascii_case(stringify!($field)) {
                    return (&&$crate::qry::map::Probe::<$ty>::new()).default_of(&self.$field);
                })*
                false
            }
            fn put_int(&mut self, name: &str, v: i64) -> bool {
                $(if name.eq_ignore_ascii_case(stringify!($field)) {
                    $crate::qry::map::put_int_into(&mut self.$field, v);
                    return true;
                })*
                let _ = v;
                false
            }
        }
    };
}

/// What entity! asks of a field's type, answered by the type when it is a column type
/// (ProbeSpec, through one more reference) and by nothing otherwise (ProbeFallback): a
/// field that is not a column is left out, as DIL's SFINAE leaves a member out.
pub struct Probe<T>(std::marker::PhantomData<T>);

impl<T> Probe<T> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Probe(std::marker::PhantomData)
    }
}

pub trait ProbeSpec<T> {
    fn read_cell(&self, c: &Cell) -> Option<T>;
    fn bind_of(&self, v: &T, text_enum: bool) -> Option<Bind>;
    fn default_of(&self, v: &T) -> bool;
}

impl<T: FromCell + ToBind> ProbeSpec<T> for &Probe<T> {
    fn read_cell(&self, c: &Cell) -> Option<T> {
        Some(T::read(c))
    }
    fn bind_of(&self, v: &T, text_enum: bool) -> Option<Bind> {
        Some(if text_enum { v.to_bind_text_enum() } else { v.to_bind(false) })
    }
    fn default_of(&self, v: &T) -> bool {
        v.is_default()
    }
}

pub trait ProbeFallback<T> {
    fn read_cell(&self, c: &Cell) -> Option<T>;
    fn bind_of(&self, v: &T, text_enum: bool) -> Option<Bind>;
    fn default_of(&self, v: &T) -> bool;
}

impl<T> ProbeFallback<T> for Probe<T> {
    fn read_cell(&self, _: &Cell) -> Option<T> {
        None
    }
    fn bind_of(&self, _: &T, _: bool) -> Option<Bind> {
        None
    }
    fn default_of(&self, _: &T) -> bool {
        false
    }
}

/// What a `map` line's `on null` literal (typed by the .qry: an i64, an f64, a str, a bool
/// or an enum) is to a member of the app's type: the member's value, and whether a member
/// holds it (a write then binds NULL).
pub trait NullLit<L>: Sized {
    fn from_lit(l: L) -> Self;
    fn matches(&self, l: L) -> bool;
}

macro_rules! null_int {
    ($($t:ty),*) => {$(
        impl NullLit<i64> for $t {
            fn from_lit(l: i64) -> Self {
                l as $t
            }
            fn matches(&self, l: i64) -> bool {
                *self as i64 == l
            }
        }
    )*};
}
null_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl NullLit<f64> for f64 {
    fn from_lit(l: f64) -> Self {
        l
    }
    fn matches(&self, l: f64) -> bool {
        *self == l
    }
}
impl NullLit<i64> for f64 {
    fn from_lit(l: i64) -> Self {
        l as f64
    }
    fn matches(&self, l: i64) -> bool {
        *self == l as f64
    }
}
impl NullLit<f64> for f32 {
    fn from_lit(l: f64) -> Self {
        l as f32
    }
    fn matches(&self, l: f64) -> bool {
        *self as f64 == l
    }
}
impl NullLit<bool> for bool {
    fn from_lit(l: bool) -> Self {
        l
    }
    fn matches(&self, l: bool) -> bool {
        *self == l
    }
}
impl NullLit<&str> for String {
    fn from_lit(l: &str) -> Self {
        l.to_string()
    }
    fn matches(&self, l: &str) -> bool {
        self == l
    }
}
impl<E: SqlEnum + PartialEq> NullLit<E> for E {
    fn from_lit(l: E) -> Self {
        l
    }
    fn matches(&self, l: E) -> bool {
        *self == l
    }
}
impl<L, T: NullLit<L>> NullLit<L> for Option<T> {
    fn from_lit(l: L) -> Self {
        Some(T::from_lit(l))
    }
    /// An unset member holds nothing, which is NULL too.
    fn matches(&self, l: L) -> bool {
        self.as_ref().is_none_or(|v| v.matches(l))
    }
}

/// The column into `out`, a NULL giving the `on null` literal.
pub fn read_or<T: FromCell + NullLit<L>, L>(out: &mut T, c: &Cell, on_null: L) {
    *out = if c.null() { T::from_lit(on_null) } else { T::read(c) };
}

/// A column read as whatever type the caller wants (a `via` codec's from_db argument).
pub fn read_as<T: FromCell>(c: &Cell) -> T {
    T::read(c)
}

/// ...with a NULL giving the literal.
pub fn read_as_or<T: FromCell + NullLit<L>, L>(c: &Cell, on_null: L) -> T {
    if c.null() { T::from_lit(on_null) } else { T::read(c) }
}

/// Whether a member is set: an Option is when it holds a value, anything else always.
pub trait IsSet {
    fn is_set(&self) -> bool;
}
impl<T> IsSet for Option<T> {
    fn is_set(&self) -> bool {
        self.is_some()
    }
}
macro_rules! always_set {
    ($($t:ty),*) => {$(
        impl IsSet for $t {
            fn is_set(&self) -> bool {
                true
            }
        }
    )*};
}
always_set!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize, f32, f64, bool, String, Vec<u8>);

/// The new rowid into the member the database gave a key to.
pub trait SetInt {
    fn set_int(&mut self, v: i64);
}
macro_rules! set_int {
    ($($t:ty),*) => {$(
        impl SetInt for $t {
            fn set_int(&mut self, v: i64) {
                *self = v as $t;
            }
        }
    )*};
}
set_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize, f32, f64);
impl SetInt for String {
    fn set_int(&mut self, v: i64) {
        *self = v.to_string();
    }
}
impl<T: SetInt + Default> SetInt for Option<T> {
    fn set_int(&mut self, v: i64) {
        let mut x = T::default();
        x.set_int(v);
        *self = Some(x);
    }
}

/// A rowid into a field when the field is a number (or holds one); other types are left as
/// they are. (What entity!'s put_int calls: it is written for every field.)
pub fn put_int_into<T: 'static>(f: &mut T, v: i64) {
    let any = f as &mut dyn std::any::Any;
    macro_rules! try_as {
        ($($t:ty),*) => {$(
            if let Some(x) = any.downcast_mut::<$t>() {
                *x = v as $t;
                return;
            }
            if let Some(x) = any.downcast_mut::<Option<$t>>() {
                *x = Some(v as $t);
                return;
            }
        )*};
    }
    try_as!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize, f32, f64);
}

/// An app's enum the database holds by number or by name (DIL: an enum class, read by its
/// integer or through a `from_name` beside it): declares it, with SqlEnum, FromCell,
/// ToBind and Default (the first variant). Each variant needs its number.
///
/// ```ignore
/// rdil_sql::sql_enum! { pub enum Rank { Low = 0, Mid = 5, High = 9 } }
/// ```
#[macro_export]
macro_rules! sql_enum {
    ($(#[$m:meta])* $vis:vis enum $name:ident { $first:ident = $fv:literal $(, $var:ident = $v:literal)* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        $vis enum $name { $first = $fv $(, $var = $v)* }
        impl Default for $name {
            fn default() -> Self {
                $name::$first
            }
        }
        impl $crate::qry::map::SqlEnum for $name {
            fn to_int(self) -> i64 {
                self as i64
            }
            fn from_int(v: i64) -> Self {
                if v == $fv { return $name::$first; }
                $(if v == $v { return $name::$var; })*
                Self::default()
            }
            fn name_of(self) -> &'static str {
                match self {
                    $name::$first => stringify!($first),
                    $($name::$var => stringify!($var),)*
                }
            }
            fn from_name(s: &str) -> Option<Self> {
                if s == stringify!($first) { return Some($name::$first); }
                $(if s == stringify!($var) { return Some($name::$var); })*
                None
            }
        }
        impl $crate::qry::map::FromCell for $name {
            fn from_cell(c: &$crate::qry::map::Cell) -> Self {
                $crate::qry::map::read_enum(c)
            }
            fn from_null() -> Self {
                Self::default()
            }
        }
        impl $crate::qry::map::ToBind for $name {
            fn to_bind(&self, as_text: bool) -> $crate::qry::Bind {
                $crate::qry::map::enum_bind(*self, as_text)
            }
            fn to_bind_text_enum(&self) -> $crate::qry::Bind {
                $crate::qry::map::enum_bind(*self, true)
            }
            fn is_default(&self) -> bool {
                *self == Self::default()
            }
        }
    };
}
