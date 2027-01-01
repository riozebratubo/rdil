//! The names generated C++ cannot use (dilc's dil_cxx_names.h), in one place.
//!
//! dilc refuses these where a .dil names something; rdilc refuses the same names in the
//! same words (DECISIONS.md D14: diagnostics byte-identical). The Rust rdilc writes has
//! reserved words of its own, which its emitter guards separately.

/// C++'s keywords and alternative tokens, C++20 included.
pub fn is_keyword(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "bool", "break", "case", "catch", "char", "char16_t",
        "char32_t", "char8_t", "class", "co_await", "co_return", "co_yield", "compl", "concept", "const", "const_cast", "consteval",
        "constexpr", "constinit", "continue", "decltype", "default", "delete", "do", "double", "dynamic_cast", "else", "enum",
        "explicit", "export", "extern", "false", "float", "for", "friend", "goto", "if", "inline", "int", "long", "mutable",
        "namespace", "new", "noexcept", "not", "not_eq", "nullptr", "operator", "or", "or_eq", "private", "protected", "public",
        "register", "reinterpret_cast", "requires", "return", "short", "signed", "sizeof", "static", "static_assert",
        "static_cast", "struct", "switch", "template", "this", "thread_local", "throw", "true", "try", "typedef", "typeid",
        "typename", "union", "unsigned", "using", "virtual", "void", "volatile", "wchar_t", "while", "xor", "xor_eq",
    ];
    WORDS.contains(&n)
}

/// The macros of the C library's headers, which every file dilc generates includes: a
/// member or a type of one of these names is rewritten by the preprocessor before C++
/// reads it. rdilc's Rust has no preprocessor; it refuses them so that a .dil one compiler
/// takes the other takes too (dilc review 2027-01-01).
pub fn is_c_macro(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "NULL", "EOF", "errno", "assert", "stdin", "stdout", "stderr", "offsetof", "va_start", "va_arg", "va_end", "va_copy", "setjmp",
        "BUFSIZ", "FILENAME_MAX", "SEEK_SET", "SEEK_CUR", "SEEK_END", "RAND_MAX", "EXIT_SUCCESS", "EXIT_FAILURE", "CHAR_BIT",
        "CHAR_MAX", "CHAR_MIN", "INT_MAX", "INT_MIN", "UINT_MAX", "LONG_MAX", "LONG_MIN", "ULONG_MAX", "SIZE_MAX", "INT32_MAX",
        "INT32_MIN", "UINT32_MAX", "INT64_MAX", "INT64_MIN", "UINT64_MAX", "FLT_MAX", "FLT_MIN", "FLT_EPSILON", "DBL_MAX", "DBL_MIN",
        "DBL_EPSILON", "NAN", "INFINITY", "HUGE_VAL", "M_PI", "M_E",
    ];
    WORDS.contains(&n)
}

/// The types of <cstddef> and <cstdint>, which dilc's generated C++ writes without a
/// namespace: a member or a type of one of these names hides it.
pub fn is_std_typedef(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "size_t", "ptrdiff_t", "nullptr_t", "max_align_t", "int8_t", "int16_t", "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t",
        "uint64_t", "intptr_t", "uintptr_t", "intmax_t", "uintmax_t",
    ];
    WORDS.contains(&n)
}

/// What GCC and Clang define to 1 on their own under -std=gnu++NN. dilc's .dil emitter
/// guards these; a front end with no such guard refuses them (why_reserved).
pub fn is_gnu_platform_macro(n: &str) -> bool {
    matches!(n, "linux" | "unix" | "i386")
}

/// Why a front end that writes `n` into C++ as it is, with no guard, cannot: "a C++
/// keyword" and the like, to follow "it is " or "and " in its message; None when it can.
pub fn why_reserved(n: &str) -> Option<&'static str> {
    if is_keyword(n) {
        Some("a C++ keyword")
    } else if is_c_macro(n) {
        Some("a macro of the C headers")
    } else if is_std_typedef(n) {
        Some("a type the generated C++ uses")
    } else if is_gnu_platform_macro(n) {
        Some("a macro GCC and Clang define on Linux")
    } else {
        None
    }
}

/// Object-like and function-like macros <windows.h> defines over plain words: a generated
/// header that declares one guards itself with push_macro / #undef / pop_macro.
pub fn is_windows_macro(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "min", "max", "near", "far", "small", "interface", "pascal", "cdecl", "FAR", "NEAR", "IN", "OUT", "OPTIONAL", "ERROR", "DELETE",
        "CONST", "VOID", "TRUE", "FALSE", "CALLBACK", "WINAPI", "PASCAL", "CDECL", "INFINITE", "DOMAIN", "OVERFLOW", "UNDERFLOW",
        "TRANSPARENT", "OPAQUE", "RGB", "GetObject", "SendMessage", "PostMessage", "LoadImage", "CreateWindow", "DrawText",
        "GetMessage", "LoadString", "CreateFont", "MessageBox", "GetClassName", "GetUserName", "CopyFile", "DeleteFile", "MoveFile",
        "FindText", "ReplaceText", "Yield", "hyper",
    ];
    WORDS.contains(&n)
}
