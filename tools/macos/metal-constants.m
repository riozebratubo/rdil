// The Metal numbers crates/rdil-sys/src/metal.rs writes by hand, printed from the SDK's own
// headers (R12): tools/macos/metal-constants.sh compiles this and compares the two.
#import <Metal/Metal.h>
#include <stdio.h>

#define P(rust, value) printf("%s %lld\n", rust, (long long)(value))

int main(void)
{
    P("MTL_TEXTURE_TYPE_2D", MTLTextureType2D);
    P("MTL_STORAGE_MODE_PRIVATE", MTLStorageModePrivate);
    P("MTL_RESOURCE_SHARED_WRITE_COMBINED", MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined);
    P("MTL_RESOURCE_SHARED", MTLResourceStorageModeShared);
    P("MTL_PIXEL_FORMAT_R8_UNORM", MTLPixelFormatR8Unorm);
    P("MTL_PIXEL_FORMAT_RGBA8_UNORM", MTLPixelFormatRGBA8Unorm);
    P("MTL_PIXEL_FORMAT_BGRA8_UNORM", MTLPixelFormatBGRA8Unorm);
    P("MTL_PIXEL_FORMAT_STENCIL8", MTLPixelFormatStencil8);
    P("MTL_TEXTURE_USAGE_SHADER_READ", MTLTextureUsageShaderRead);
    P("MTL_TEXTURE_USAGE_RENDER_TARGET", MTLTextureUsageRenderTarget);
    P("MTL_TEXTURE_SWIZZLE_RED", MTLTextureSwizzleRed);
    P("MTL_LANGUAGE_VERSION_2_1", MTLLanguageVersion2_1);
    P("MTL_VERTEX_FORMAT_UCHAR4_NORMALIZED", MTLVertexFormatUChar4Normalized);
    P("MTL_VERTEX_FORMAT_FLOAT2", MTLVertexFormatFloat2);
    P("MTL_VERTEX_STEP_FUNCTION_PER_VERTEX", MTLVertexStepFunctionPerVertex);
    P("MTL_LOAD_ACTION_LOAD", MTLLoadActionLoad);
    P("MTL_LOAD_ACTION_CLEAR", MTLLoadActionClear);
    P("MTL_STORE_ACTION_DONT_CARE", MTLStoreActionDontCare);
    P("MTL_STORE_ACTION_STORE", MTLStoreActionStore);
    P("MTL_PRIMITIVE_TYPE_TRIANGLE", MTLPrimitiveTypeTriangle);
    P("MTL_INDEX_TYPE_UINT32", MTLIndexTypeUInt32);
    P("MTL_COMMAND_BUFFER_STATUS_COMPLETED", MTLCommandBufferStatusCompleted);
    P("MTL_COMMAND_BUFFER_STATUS_ERROR", MTLCommandBufferStatusError);
    P("MTL_COMMAND_BUFFER_ERROR_ACCESS_REVOKED", MTLCommandBufferErrorAccessRevoked);
    P("MTL_COMMAND_BUFFER_ERROR_DEVICE_REMOVED", MTLCommandBufferErrorDeviceRemoved);
    P("MTL_GPU_FAMILY_APPLE1", MTLGPUFamilyApple1);
    P("MTL_GPU_FAMILY_MAC2", MTLGPUFamilyMac2);
    P("MTL_COMPARE_ALWAYS", MTLCompareFunctionAlways);
    return 0;
}
