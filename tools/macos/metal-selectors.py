"""Every message rdil's Metal layer sends, checked against what the Objective-C runtime says
the Metal classes and protocols declare (R12: crates/rdil-sys/src/metal.rs was written with
no Mac, D23, and this VM has no Metal device to run it on). A selector no Metal protocol or
class declares is a likely typo.

    python3 -I tools/macos/metal-selectors.py [crates/rdil-sys/src/metal.rs]

Each selector is looked for, as an instance or a class method, in the Metal (and
QuartzCore, Foundation) protocols and classes listed below.
"""
import ctypes
import ctypes.util
import re
import sys

objc = ctypes.CDLL(ctypes.util.find_library("objc"))
for fw in ["Metal", "QuartzCore", "Foundation", "AppKit"]:
    ctypes.CDLL(f"/System/Library/Frameworks/{fw}.framework/{fw}")


class MethodDescription(ctypes.Structure):
    _fields_ = [("name", ctypes.c_void_p), ("types", ctypes.c_char_p)]


objc.objc_getProtocol.restype = ctypes.c_void_p
objc.objc_getProtocol.argtypes = [ctypes.c_char_p]
objc.objc_getClass.restype = ctypes.c_void_p
objc.objc_getClass.argtypes = [ctypes.c_char_p]
objc.sel_registerName.restype = ctypes.c_void_p
objc.sel_registerName.argtypes = [ctypes.c_char_p]
objc.protocol_getMethodDescription.restype = MethodDescription
objc.protocol_getMethodDescription.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_bool, ctypes.c_bool]
objc.class_getInstanceMethod.restype = ctypes.c_void_p
objc.class_getInstanceMethod.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
objc.class_getClassMethod.restype = ctypes.c_void_p
objc.class_getClassMethod.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
objc.protocol_copyProtocolList.restype = ctypes.POINTER(ctypes.c_void_p)
objc.protocol_copyProtocolList.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint)]

PROTOCOLS = [
    "MTLDevice", "MTLCommandQueue", "MTLCommandBuffer", "MTLCommandEncoder", "MTLRenderCommandEncoder",
    "MTLBlitCommandEncoder", "MTLResource", "MTLTexture", "MTLBuffer", "MTLLibrary", "MTLFunction",
    "MTLRenderPipelineState", "MTLDepthStencilState", "MTLSamplerState", "CAMetalDrawable", "MTLDrawable",
    "NSObject",
]
objc.objc_msgSend.restype = ctypes.c_void_p

CLASSES = [
    "MTLRenderPassDescriptor", "MTLRenderPipelineDescriptor", "MTLTextureDescriptor", "MTLVertexDescriptor",
    "MTLDepthStencilDescriptor", "MTLStencilDescriptor", "MTLSamplerDescriptor", "MTLCompileOptions",
    "MTLRenderPassColorAttachmentDescriptor", "MTLRenderPassStencilAttachmentDescriptor",
    "MTLRenderPipelineColorAttachmentDescriptor", "MTLVertexAttributeDescriptor",
    "MTLVertexBufferLayoutDescriptor", "MTLRenderPassColorAttachmentDescriptorArray",
    "MTLRenderPipelineColorAttachmentDescriptorArray", "MTLVertexAttributeDescriptorArray",
    "MTLVertexBufferLayoutDescriptorArray", "CAMetalLayer", "NSString", "NSError", "NSArray", "NSObject",
]


def protocols_with_parents(name, seen):
    p = objc.objc_getProtocol(name.encode())
    if not p or p in seen:
        return []
    seen.add(p)
    out = [p]
    n = ctypes.c_uint(0)
    lst = objc.protocol_copyProtocolList(p, ctypes.byref(n))
    for i in range(n.value):
        q = lst[i]
        if q and q not in seen:
            seen.add(q)
            out.append(q)
    return out


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "crates/rdil-sys/src/metal.rs"
    src = open(path, encoding="utf-8").read()
    sels = sorted(set(re.findall(r'msg!\([^;]*;\s*[^,"]*?,\s*"([^"]+)"', src)) | set(re.findall(r'sel!\("([^"]+)"\)', src)))
    seen = set()
    protos = [q for p in PROTOCOLS for q in protocols_with_parents(p, seen)]
    classes = [c for c in (objc.objc_getClass(n.encode()) for n in CLASSES) if c]
    # a descriptor is a class cluster: its methods are on the private class an instance
    # really is (MTLRenderPipelineDescriptorInternal), so instances' classes too; and the
    # arrays' elements (a colour attachment, a vertex attribute)
    send = ctypes.cast(objc.objc_msgSend, ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p))
    send_i = ctypes.cast(objc.objc_msgSend, ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ulong))
    objc.object_getClass.restype = ctypes.c_void_p
    objc.object_getClass.argtypes = [ctypes.c_void_p]
    def instance(c):
        o = send(c, objc.sel_registerName(b"new"))
        return o
    for c in list(classes):
        o = instance(c)
        if not o:
            continue
        classes.append(objc.object_getClass(o))
        for prop in [b"colorAttachments", b"attributes", b"layouts", b"stencilAttachment", b"frontFaceStencil"]:
            sel = objc.sel_registerName(prop)
            if objc.class_getInstanceMethod(objc.object_getClass(o), sel):
                arr = send(o, sel)
                if arr:
                    classes.append(objc.object_getClass(arr))
                    el = send_i(arr, objc.sel_registerName(b"objectAtIndexedSubscript:"), 0) if objc.class_getInstanceMethod(objc.object_getClass(arr), objc.sel_registerName(b"objectAtIndexedSubscript:")) else None
                    if el:
                        classes.append(objc.object_getClass(el))
    missing = []
    for s in sels:
        sel = objc.sel_registerName(s.encode())
        found = any(objc.protocol_getMethodDescription(p, sel, req, inst).name for p in protos for req in (True, False) for inst in (True, False))
        found = found or any(objc.class_getInstanceMethod(c, sel) or objc.class_getClassMethod(c, sel) for c in classes)
        if not found:
            missing.append(s)
    print(f"{len(sels)} selectors, {len(protos)} protocols, {len(classes)} classes")
    for s in missing:
        print(f"  not declared: {s}")
    print("all declared" if not missing else f"{len(missing)} not declared")
    return 1 if missing else 0


sys.exit(main())
