; The bodies of `native { }` and `onClicked: native { }` are Rust (rdil); `fragment { }`
; is a ShaderEffect's GLSL.

((native_block (raw_content) @injection.content)
  (#set! injection.language "rust"))

((fragment_block (raw_content) @injection.content)
  (#set! injection.language "glsl"))
