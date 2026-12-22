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
