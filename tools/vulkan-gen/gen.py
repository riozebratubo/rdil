#!/usr/bin/env python3
"""Writes crates/rdil-sys/src/vulkan/raw.rs: the Vulkan entry points rdil calls, the structs
they take and the constants rdil names, taken from Khronos' vulkan_core.h (DECISIONS.md D22;
tools/draw-parity/vk_headers.py fetches the header at a pinned tag). The file is checked in:
building rdil needs neither the header nor this script.

    python tools/vulkan-gen/gen.py            # write raw.rs
    python tools/vulkan-gen/gen.py --check    # what it would write equals what is checked in

What is emitted: every function in FUNCTIONS (DIL's dil_dl_vulkan.h lists, which --check
compares with when DIL is there), the structs and unions those reach, and every VK_*
constant some file of crates/rdil-sys/src/vulkan/ (but raw.rs) or this script's ALWAYS names.
An enum is a u32 (VkResult an i32), a dispatchable handle a pointer, any other handle a u64.
"""
import glob
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = os.path.normpath(os.path.join(HERE, "..", ".."))
REPO = os.path.normpath(os.path.join(RUST, ".."))
MOD = os.path.join(RUST, "crates", "rdil-sys", "src", "vulkan")
OUT = os.path.join(MOD, "raw.rs")
HDR_DIR = os.path.join(RUST, "tools", "draw-parity", "out", "vk-headers")

GLOBAL = ["vkCreateInstance", "vkEnumerateInstanceExtensionProperties"]
INSTANCE = ["vkDestroyInstance", "vkEnumeratePhysicalDevices", "vkGetPhysicalDeviceProperties", "vkGetPhysicalDeviceQueueFamilyProperties",
            "vkGetPhysicalDeviceMemoryProperties", "vkCreateDevice", "vkGetDeviceProcAddr", "vkEnumerateDeviceExtensionProperties",
            "vkGetPhysicalDeviceFormatProperties", "vkGetPhysicalDeviceFeatures"]
SURFACE = ["vkDestroySurfaceKHR", "vkGetPhysicalDeviceSurfaceSupportKHR", "vkGetPhysicalDeviceSurfaceCapabilitiesKHR",
           "vkGetPhysicalDeviceSurfaceFormatsKHR", "vkGetPhysicalDeviceSurfacePresentModesKHR"]
DEVICE = ["vkDestroyDevice", "vkGetDeviceQueue", "vkDeviceWaitIdle", "vkQueueWaitIdle", "vkQueueSubmit", "vkAllocateMemory", "vkFreeMemory",
          "vkMapMemory", "vkUnmapMemory", "vkCreateBuffer", "vkDestroyBuffer", "vkGetBufferMemoryRequirements", "vkBindBufferMemory",
          "vkCreateImage", "vkDestroyImage", "vkGetImageMemoryRequirements", "vkBindImageMemory", "vkCreateImageView", "vkDestroyImageView",
          "vkCreateSampler", "vkDestroySampler", "vkCreateShaderModule", "vkDestroyShaderModule", "vkCreateRenderPass", "vkDestroyRenderPass",
          "vkCreateFramebuffer", "vkDestroyFramebuffer", "vkCreateDescriptorSetLayout", "vkDestroyDescriptorSetLayout",
          "vkCreatePipelineLayout", "vkDestroyPipelineLayout", "vkCreateGraphicsPipelines", "vkDestroyPipeline", "vkCreateDescriptorPool",
          "vkDestroyDescriptorPool", "vkAllocateDescriptorSets", "vkFreeDescriptorSets", "vkUpdateDescriptorSets", "vkCreateCommandPool",
          "vkDestroyCommandPool", "vkAllocateCommandBuffers", "vkFreeCommandBuffers", "vkResetCommandBuffer", "vkBeginCommandBuffer",
          "vkEndCommandBuffer", "vkCmdBeginRenderPass", "vkCmdEndRenderPass", "vkCmdBindPipeline", "vkCmdBindDescriptorSets",
          "vkCmdBindVertexBuffers", "vkCmdBindIndexBuffer", "vkCmdSetViewport", "vkCmdSetScissor", "vkCmdDrawIndexed", "vkCmdDraw",
          "vkCmdPipelineBarrier", "vkCmdCopyBufferToImage", "vkCmdCopyImageToBuffer", "vkCmdBlitImage", "vkCmdCopyImage",
          "vkCmdClearAttachments", "vkCreateFence", "vkDestroyFence", "vkWaitForFences", "vkResetFences", "vkCreateSemaphore",
          "vkDestroySemaphore"]
SWAPCHAIN = ["vkCreateSwapchainKHR", "vkDestroySwapchainKHR", "vkGetSwapchainImagesKHR", "vkAcquireNextImageKHR", "vkQueuePresentKHR"]
GROUPS = [("GLOBAL", GLOBAL), ("INSTANCE", INSTANCE), ("SURFACE", SURFACE), ("DEVICE", DEVICE), ("SWAPCHAIN", SWAPCHAIN)]
# (vkGetPhysicalDeviceFeatures is rdil's own addition: robustBufferAccess, D22)
RDIL_ONLY = {"vkGetPhysicalDeviceFeatures"}
# structs reached only through pNext
EXTRA_STRUCTS = ["VkPresentRegionsKHR", "VkPresentRegionKHR", "VkRectLayerKHR"]
ALWAYS = ["VK_SUCCESS", "VK_TRUE", "VK_FALSE"]

PRIM = {"void": "c_void", "char": "c_char", "float": "f32", "double": "f64", "int": "i32", "int32_t": "i32", "uint32_t": "u32",
        "uint8_t": "u8", "uint16_t": "u16", "int64_t": "i64", "uint64_t": "u64", "size_t": "usize", "VkBool32": "u32", "VkFlags": "u32",
        "VkDeviceSize": "u64", "VkDeviceAddress": "u64", "VkSampleMask": "u32", "VkResult": "i32"}
DEFINES = {"VK_TRUE": ("u32", "1"), "VK_FALSE": ("u32", "0"), "VK_QUEUE_FAMILY_IGNORED": ("u32", "!0"), "VK_SUBPASS_EXTERNAL": ("u32", "!0"),
           "VK_WHOLE_SIZE": ("u64", "!0"), "VK_API_VERSION_1_0": ("u32", "1 << 22"), "VK_NULL_HANDLE": ("u64", "0")}


class Header:
    def __init__(self, text):
        self.text = text
        self.dispatchable = set(re.findall(r"^VK_DEFINE_HANDLE\((\w+)\)", text, re.M))
        self.handles = set(re.findall(r"^VK_DEFINE_NON_DISPATCHABLE_HANDLE\((\w+)\)", text, re.M))
        self.flags = set(re.findall(r"^typedef VkFlags (\w+);", text, re.M))
        self.enums = set(re.findall(r"^typedef enum (\w+) \{", text, re.M))
        self.records = {}
        for kind, name, body in re.findall(r"^typedef (struct|union) (\w+) \{\n(.*?)\n\} \2;", text, re.M | re.S):
            self.records[name] = (kind, body)
        self.sizes = {k: v for k, v in re.findall(r"^#define (VK_\w+)\s+(\d+)U?\s*$", text, re.M)}
        self.values = {}
        for name, val in re.findall(r"^\s+(VK_\w+) = ([^,\n]+),?$", text, re.M):
            self.values[name] = val.strip()
        # (VkResult's are compared with what the calls return: i32, like it)
        m = re.search(r"^typedef enum VkResult \{\n(.*?)\n\} VkResult;", text, re.M | re.S)
        self.results = set(re.findall(r"^\s+(VK_\w+) = ", m.group(1), re.M))
        self.pfn = {}
        for ret, name, args in re.findall(r"^typedef (\w+) \(VKAPI_PTR \*PFN_(\w+)\)\((.*?)\);", text, re.M):
            self.pfn[name] = (ret, args)

    def ty(self, c, used):
        """A C type (maybe with const and stars) as Rust."""
        c = c.replace("struct ", "").strip()
        stars = c.count("*")
        parts = c.replace("*", " ").split()
        consts = [i for i, p in enumerate(parts) if p == "const"]
        base = [p for p in parts if p != "const"][0]
        if base in PRIM:
            r = PRIM[base]
        elif base in self.dispatchable:
            r = "*mut c_void"
        elif base in self.handles:
            r = "u64"
        elif base in self.flags or base in self.enums:
            r = "u32"
        elif base == "VkAllocationCallbacks":
            r = "c_void"   # always null
        elif base in self.records:
            used.add(base)
            r = base
        else:
            raise SystemExit("gen.py does not know the C type %r" % c)
        # `const T*` is a pointer to const; a later star (`const char* const*`) is too
        for k in range(stars):
            r = ("*const " if (consts and k == 0) or (len(consts) > 1 and k == 1) else "*mut ") + r
        return r

    def fields(self, body, used):
        out = []
        for line in body.split("\n"):
            line = line.strip().rstrip(";")
            if not line:
                continue
            m = re.match(r"(.*?)(\w+)((?:\[\w+\])*)$", line)
            c, name, dims = m.group(1), m.group(2), re.findall(r"\[(\w+)\]", m.group(3))
            t = self.ty(c, used)
            for d in reversed(dims):
                t = "[%s; %s]" % (t, self.sizes.get(d, d))
            out.append((name if name != "type" else "r#type", t))
        return out

    def value(self, name, depth=0):
        if name in DEFINES:
            return DEFINES[name]
        v = self.values.get(name)
        if v is None:
            return None
        if v.startswith("VK_") and depth < 4:
            return self.value(v, depth + 1)
        if name in self.results:
            return ("i32", v)
        if v.endswith("ULL"):
            return ("u64", v[:-3])
        return ("i32", v) if v.startswith("-") else ("u32", v)


def c_sizes(names):
    """sizeof each struct, by MSVC for x64 (the layout every 64-bit target shares for these)."""
    import tempfile
    vswhere = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), "Microsoft Visual Studio", "Installer", "vswhere.exe")
    vs = subprocess.run([vswhere, "-latest", "-products", "*", "-property", "installationPath"], capture_output=True, text=True).stdout.strip()
    src = ["#define VK_NO_PROTOTYPES", "#include <vulkan/vulkan_core.h>", "#include <stdio.h>", "int main() {"]
    src += ['    printf("%s %%d\\n", (int)sizeof(%s));' % (n, n) for n in names]
    src += ["    return 0;", "}"]
    with tempfile.TemporaryDirectory() as tmp:
        open(os.path.join(tmp, "s.cpp"), "w").write("\n".join(src))
        open(os.path.join(tmp, "b.bat"), "w").write('@call "%s" >nul 2>nul\r\n@cl /nologo /I"%s" /Fo"%s\\s.obj" /Fe"%s\\s.exe" "%s\\s.cpp"\r\n'
                                                    % (os.path.join(vs, "VC", "Auxiliary", "Build", "vcvars64.bat"), HDR_DIR, tmp, tmp, tmp))
        r = subprocess.run(["cmd", "/c", os.path.join(tmp, "b.bat")], capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit("cl failed:\n" + r.stdout + r.stderr)
        out = subprocess.run([os.path.join(tmp, "s.exe")], capture_output=True, text=True).stdout
    return [(l.split()[0], int(l.split()[1])) for l in out.splitlines()]


def named_constants():
    names = list(ALWAYS)
    for path in sorted(glob.glob(os.path.join(MOD, "*.rs"))):
        if os.path.basename(path) != "raw.rs":
            names += re.findall(r"\bVK_[A-Z0-9_]+\b", open(path, encoding="utf-8").read())
    return sorted(set(names))


def generate():
    subprocess.run([sys.executable, os.path.join(RUST, "tools", "draw-parity", "vk_headers.py"), HDR_DIR], check=True, capture_output=True)
    h = Header(open(os.path.join(HDR_DIR, "vulkan", "vulkan_core.h"), encoding="utf-8").read())
    used = set(EXTRA_STRUCTS)
    o = ["//! Generated by tools/vulkan-gen/gen.py from Khronos' vulkan_core.h. Do not edit.",
         "//!",
         "//! The Vulkan entry points rdil calls (DIL's dil_dl_vulkan.h lists), the structs they take",
         "//! and the constants `rdil-sys::vulkan` names. Raw: `super` is the checked layer over it",
         "//! (DECISIONS.md D22). An enum is a u32 (VkResult an i32), a dispatchable handle a",
         "//! pointer, any other handle a u64.",
         "",
         "#![allow(non_camel_case_types, non_snake_case, dead_code, clippy::upper_case_acronyms, clippy::missing_safety_doc)]",
         "",
         "use core::ffi::{c_char, c_void};",
         ""]
    fns = [("vkGetInstanceProcAddr", "GLOBAL")] + [(f, g) for g, lst in GROUPS for f in lst]
    types = []
    for f, _ in fns:
        ret, args = h.pfn[f]
        rs = []
        for a in args.split(","):
            a = a.strip()
            if a == "void":
                continue
            m = re.match(r"(.*?)(\w+)((?:\[\w+\])*)$", a)
            t = h.ty(m.group(1), used)
            if m.group(3):
                t = "*const " + t   # an array argument is a pointer
            rs.append("%s: %s" % (m.group(2) if m.group(2) != "type" else "r#type", t))
        r = "" if ret == "void" else " -> " + ("Option<unsafe extern \"system\" fn()>" if ret == "PFN_vkVoidFunction" else h.ty(ret, used))
        types.append("pub type PFN_%s = unsafe extern \"system\" fn(%s)%s;" % (f, ", ".join(rs), r))
    # the structs reached, and what they reach
    done, order = set(), []
    def visit(name):
        if name in done:
            return
        done.add(name)
        inner = set()
        fl = h.fields(h.records[name][1], inner)
        for n in sorted(inner):
            visit(n)
        order.append((name, h.records[name][0], fl))
    for n in sorted(used):
        visit(n)
    for name, kind, fl in order:
        o.append("#[repr(C)]")
        o.append("#[derive(Clone, Copy)]")
        o.append("pub %s %s {" % (kind, name))
        o += ["    pub %s: %s," % f for f in fl]
        o.append("}")
        o.append("")
    o.append("/// All zero: a valid value of every struct here (numbers, null pointers, arrays of them).")
    o.append("macro_rules! zeroed {")
    o.append("    ($($name:ident),* $(,)?) => {$(")
    o.append("        impl Default for $name {")
    o.append("            fn default() -> $name {")
    o.append("                // SAFETY: plain data, for which all-zero bytes are a value.")
    o.append("                unsafe { core::mem::zeroed() }")
    o.append("            }")
    o.append("        }")
    o.append("    )*};")
    o.append("}")
    o.append("zeroed!(%s);" % ", ".join(n for n, _, _ in order))
    o.append("")
    o += types
    o.append("")
    o.append("/// The entry points, each None until its loader found it.")
    o.append("#[derive(Clone, Copy, Default)]")
    o.append("pub struct Table {")
    o += ["    pub %s: Option<PFN_%s>," % (f, f) for f, _ in fns]
    o.append("}")
    o.append("")
    for g, lst in GROUPS:
        o.append("pub const %s_FNS: &[&core::ffi::CStr] = &[%s];" % (g, ", ".join('c"%s"' % f for f in lst)))
    o.append("")
    o.append("impl Table {")
    o.append("    /// Puts `f` (what a GetProcAddr gave for `name`) in its slot. False for a name not here.")
    o.append("    pub fn set(&mut self, name: &core::ffi::CStr, f: Option<unsafe extern \"system\" fn()>) -> bool {")
    o.append("        // SAFETY: Vulkan gives every entry point as a void function; `name` says which it")
    o.append("        // is, and the slot's type is that function's own (from the header).")
    o.append("        unsafe {")
    o.append("            match name.to_bytes() {")
    for f, _ in fns:
        o.append('                b"%s" => self.%s = core::mem::transmute::<Option<unsafe extern "system" fn()>, Option<PFN_%s>>(f),' % (f, f, f))
    o.append("                _ => return false,")
    o.append("            }")
    o.append("        }")
    o.append("        true")
    o.append("    }")
    o.append("}")
    o.append("")
    missing = []
    for name in named_constants():
        v = h.value(name)
        if v is None:
            missing.append(name)
            continue
        o.append("pub const %s: %s = %s;" % (name, v[0], v[1]))
    if missing:
        raise SystemExit("not in vulkan_core.h: " + ", ".join(missing))
    o.append("")
    o.append("// sizeof, as the C compiler has it for a 64-bit target (gen.py asked it).")
    o.append('#[cfg(target_pointer_width = "64")]')
    o.append("const _: () = {")
    for n, size in c_sizes([n for n, _, _ in order]):
        o.append("    assert!(size_of::<%s>() == %d);" % (n, size))
    o.append("};")
    return "\n".join(o) + "\n", [n for n, _, _ in order]


def main():
    text, _ = generate()
    if "--check" not in sys.argv:
        os.makedirs(MOD, exist_ok=True)
        with open(OUT, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        print("wrote raw.rs (%d bytes)" % len(text))
        return
    bad = 0
    if open(OUT, encoding="utf-8").read() != text:
        bad += 1
        print("STALE: raw.rs is not what gen.py writes now")
    dl = os.path.join(REPO, "dil", "support", "linux", "dil_dl_vulkan.h")
    if os.path.exists(dl):
        theirs = set(re.findall(r"X\((vk\w+)\)", open(dl, encoding="utf-8").read()))
        ours = {f for _, lst in GROUPS for f in lst} - RDIL_ONLY
        if theirs != ours:
            bad += 1
            print("the entry points differ from dil_dl_vulkan.h's: %s" % sorted(theirs ^ ours))
    print("check: %d wrong" % bad)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
